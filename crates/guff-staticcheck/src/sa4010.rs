//! SA4010 — result of append will never be observed.
//!
//! Port of `honnef.co/go/tools/staticcheck/sa4010`, asked of honnef's view of
//! the IR ([`guff_ssa::irview`]).

use std::collections::HashSet;
use std::sync::OnceLock;

use guff_analysis::passes::buildir;
use guff_analysis::{referrers, AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_ssa::function::Function;
use guff_ssa::ids::InstrId;
use guff_ssa::instr::{Call, InstrData};
use guff_ssa::irview::{survives, IrView};
use guff_ssa::program::Program;
use guff_ssa::value::Value;

fn is_append(prog: &Program, func: &Function, iid: InstrId) -> bool {
    let InstrData::Call(Call { call, .. }) = func.instrs.get(iid) else {
        return false;
    };
    if call.method.is_some() {
        return false;
    }
    match call.value {
        Value::Builtin(b) => prog.builtins.get(b).name == "append",
        _ => false,
    }
}

/// One function, as honnef's IR has it.
struct Graph<'a> {
    prog: &'a Program,
    func: &'a Function,
    view: &'a IrView,
}

impl Graph<'_> {
    /// Whether anything but φs and further appends observes the append
    /// (upstream `walkRefs`).
    fn is_used(&self, append: InstrId) -> bool {
        let mut visited = HashSet::new();
        let mut stack = vec![append];
        while let Some(iid) = stack.pop() {
            if !visited.insert(iid) {
                continue;
            }
            for &rid in referrers(self.func, Value::Instr(iid)) {
                match self.func.instrs.get(rid) {
                    InstrData::DebugRef(d) if !d.blank_store => {}
                    InstrData::Phi(_) => stack.push(rid),
                    _ if is_append(self.prog, self.func, rid)
                        && !self.is_appended_element(rid, Value::Instr(iid)) =>
                    {
                        stack.push(rid)
                    }
                    _ => return true,
                }
            }
        }
        false
    }

    /// Whether `v` is one of the elements `append` adds (`append(s, v)`).
    /// go/ir stores those into the array it builds for the variadic parameter,
    /// so there the append is no referrer of `v`, and the store is a use.
    fn is_appended_element(&self, append: InstrId, v: Value) -> bool {
        let InstrData::Call(Call { call, .. }) = self.func.instrs.get(append) else {
            return false;
        };
        !call.ellipsis && call.args.iter().skip(1).any(|&a| a == v)
    }

    /// Whether the slice appended to can only come from this function
    /// (upstream `validateArgument`). `seen` collects the values on the way.
    fn validate_argument(&self, v: Value, seen: &mut HashSet<Value>) -> bool {
        let v = self.view.resolve(v);
        if !seen.insert(v) {
            return true;
        }
        match v {
            Value::Const(_) => true,
            Value::Instr(iid) => match self.func.instrs.get(iid) {
                InstrData::Phi(p) => {
                    p.edges.iter().flatten().all(|&e| self.validate_argument(e, seen))
                }
                InstrData::Slice(s) => self.validate_argument(s.x, seen),
                InstrData::MakeSlice(_) | InstrData::Alloc(_) => true,
                InstrData::Call(Call { call, .. }) if is_append(self.prog, self.func, iid) => {
                    call.args.first().is_some_and(|&a| self.validate_argument(a, seen))
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// Whether nothing that could retain the slice refers to `v` (upstream
    /// `validateReferrers`).
    fn validate_referrers(&self, v: Value, seen: &mut HashSet<InstrId>) -> bool {
        // Constants have no referrers upstream; guff keeps a list for them.
        if matches!(v, Value::Const(_)) {
            return true;
        }
        for &rid in referrers(self.func, v) {
            match self.func.instrs.get(rid) {
                InstrData::DebugRef(d) if !d.blank_store => continue,
                // The store of an appended element; the append may be in `seen`.
                _ if is_append(self.prog, self.func, rid) && self.is_appended_element(rid, v) => {
                    return false
                }
                _ if !seen.insert(rid) => continue,
                InstrData::Phi(_)
                | InstrData::Slice(_)
                | InstrData::MakeSlice(_)
                | InstrData::Alloc(_) => {}
                _ => return false,
            }
            if !self.validate_referrers(Value::Instr(rid), seen) {
                return false;
            }
        }
        true
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let ir = pass
        .result_of::<buildir::BuildIrResult>(buildir::analyzer())
        .ok_or_else(|| "SA4010 requires buildir analyzer".to_string())?;
    let mut pending: Vec<u32> = Vec::new();
    for &fid in ir.src_funcs_with_methods() {
        let orig = ir.prog.functions.get(fid);
        for (_, block) in orig.live_blocks() {
            for &iid in &block.instrs {
                if !is_append(&ir.prog, orig, iid) {
                    continue;
                }
                let v = Value::Instr(iid);
                if referrers(orig, v)
                    .iter()
                    .any(|&r| survives(orig, r) && !is_append(&ir.prog, orig, r))
                {
                    continue; // observed in any view
                }
                let view = ir.view(fid);
                let graph = Graph {
                    prog: &ir.prog,
                    func: view.func(orig),
                    view: &view,
                };
                if graph.is_used(iid) {
                    continue;
                }
                let InstrData::Call(Call { call, .. }) = graph.func.instrs.get(iid) else {
                    continue;
                };
                let mut seen = HashSet::new();
                if !call.args.first().is_some_and(|&a| graph.validate_argument(a, &mut seen)) {
                    continue;
                }
                let mut seen_refs: HashSet<InstrId> = seen
                    .iter()
                    .filter_map(|v| match v {
                        Value::Instr(i) => Some(*i),
                        _ => None,
                    })
                    .collect();
                seen_refs.insert(iid);
                if seen.iter().all(|&v| graph.validate_referrers(v, &mut seen_refs)) {
                    pending.push(orig.pos(iid).0 as u32);
                }
            }
        }
    }
    // Remap only if we have findings: `call_node_starts` walks the AST.
    let call_starts = (!pending.is_empty())
        .then(|| guff_analysis::call_node_starts(pass))
        .unwrap_or_default();
    for pos in pending {
        pass.reportf(
            call_starts.get(&pos).copied().unwrap_or(pos),
            "this result of append is never used, except maybe in other appends",
        );
    }
    Ok(None)
}

fn sa4010_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA4010",
        doc: "the result of append will never be observed anywhere",
        url: "https://staticcheck.dev/docs/checks/#SA4010",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![buildir::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa4010_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa4010_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
