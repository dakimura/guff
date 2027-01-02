//! SA4006 — assigned value never read before overwrite.
//!
//! Port of `honnef.co/go/tools/staticcheck/sa4006`.
//!
//! Whether a value is used is asked of the SSA alone, as upstream does. guff
//! builds go/ssa's form, honnef's IR differs from it where this check looks;
//! [`guff_ssa::irview`] has the differences.

use std::cell::OnceCell;
use std::collections::HashSet;
use std::sync::OnceLock;

use guff::ast::{Expr, Ident};
use guff::node_mask;
use guff::token::Token;
use guff::walk::NodeRef;
use guff_analysis::code::{example_func_spans, in_example_func};
use guff_analysis::passes::{buildir, inspect};
use guff_analysis::{referrers, AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_ssa::ids::FuncId;
use guff_ssa::instr::{Extract, InstrData};
use guff_ssa::irview::plainly_used;
use guff_ssa::value::Value;

/// Upstream reports the assignment *node*, whose `Pos()` is the start of its
/// first left-hand expression — not the `=` / `:=` token. The two differ
/// whenever the reported variable is not the first: `if _, ok := i.(int)` is
/// reported on the `_`. Verified against golangci-lint 2.12.2.
fn assign_pos(assign: &guff::ast::AssignStmt) -> u32 {
    assign
        .lhs
        .first()
        .map(|e| e.pos().0 as u32)
        .unwrap_or(assign.tok_pos.0 as u32)
}

/// Upstream's `hasUse`, asked of honnef's view of the IR.
struct Uses<'a> {
    ir: &'a buildir::BuildIrResult,
    inspect: &'a inspect::InspectResult,
    files: &'a [guff::ast::File],
    /// The value of every `switch` tag: "used" whatever refers to it.
    switch_tags: OnceCell<HashSet<(FuncId, Value)>>,
}

impl Uses<'_> {
    fn has_use(&self, fid: FuncId, v: Value) -> bool {
        let prog = &self.ir.prog;
        let view = self.ir.view(fid);
        let func = view.func(prog.functions.get(fid));
        let mut reached = HashSet::new();
        let mut stack = vec![v];
        while let Some(v) = stack.pop() {
            // `Referrers()` is nil: "TODO investigate why refs can be nil".
            match v {
                Value::Const(_) | Value::Global(_) | Value::Builtin(_) => return true,
                Value::Function(f) if prog.functions.get(f).parent.is_none() => return true,
                _ => {}
            }
            if !reached.insert(v) {
                continue;
            }
            for &rid in referrers(func, v) {
                match func.instrs.get(rid) {
                    InstrData::Phi(_) => stack.push(Value::Instr(rid)),
                    // honnef keeps these out of the referrers.
                    InstrData::DebugRef(d) if !d.blank_store => {}
                    _ => return true,
                }
            }
        }
        // Few values get here, so the package walk is left to the end.
        let tags = self.switch_tags.get_or_init(|| {
            let mut tags = HashSet::new();
            self.inspect.preorder_typed(node_mask!(SwitchStmt), self.files, |n| {
                if let NodeRef::SwitchStmt(s) = n {
                    tags.extend(s.tag.as_ref().and_then(|t| self.ir.view_value(t)));
                }
            });
            tags
        });
        reached.iter().any(|&v| tags.contains(&(fid, v)))
    }
}

/// `lhs.(*ast.Ident)`, blank excluded. `(x) = …` is not an identifier.
fn named_ident(lhs: &Expr) -> Option<&Ident> {
    match lhs {
        Expr::Ident(id) if id.name != "_" => Some(id),
        _ => None,
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "SA4006 requires inspect analyzer".to_string())?
        .clone();

    let Some(ir) = pass.result_of::<buildir::BuildIrResult>(buildir::analyzer()) else {
        return Ok(None);
    };
    let uses = Uses { ir: &ir, inspect: &inspect, files: pass.files(), switch_tags: OnceCell::new() };

    // `irutil.IsExample` is the first thing upstream's loop over SrcFuncs asks,
    // before it even looks at `fn.Source()`, so every assignment inside a
    // runnable example is skipped whole.
    let examples = example_func_spans(pass);
    let mut pending = Vec::new();
    let mut report = |pos: u32, id: &Ident| {
        pending.push((pos, format!("this value of {} is never used", id.name)));
    };
    // `None` if upstream has no value for the expression.
    let unused = |e: &Expr| -> Option<bool> {
        let ev = ir.expr_values_with_methods().get(e)?;
        if plainly_used(ir.prog.functions.get(ev.func), ev.value) {
            return Some(false);
        }
        let (fid, v) = ir.view_value(e)?;
        // A constant is no candidate: "a zero-valued constant, for example in
        // 'foo := []string(nil)'".
        Some(!matches!(v, Value::Const(_)) && !uses.has_use(fid, v))
    };
    inspect.preorder_typed(node_mask!(AssignStmt, IncDecStmt), pass.files(), |node| match node {
        NodeRef::IncDecStmt(inc) => {
            let pos = inc.x.pos().0 as u32;
            if in_example_func(&examples, pos) {
                return;
            }
            // Upstream formats `inc.X` with `%s`, which is the name for an
            // identifier and Go's struct notation (`&{x f}`) for anything
            // else. DEFERRED: the non-identifier spellings.
            let Some(id) = named_ident(&inc.x) else {
                return;
            };
            if unused(&inc.x) == Some(true) {
                report(pos, id);
            }
        }
        NodeRef::AssignStmt(assign) => {
            let pos = assign_pos(assign);
            if in_example_func(&examples, pos) {
                return;
            }
            if assign.lhs.len() > 1 && assign.rhs.len() == 1 {
                // A call with multiple results, or a comma-ok assignment.
                // A tuple is never lifted, so the view has the same one.
                let Some(tuple) = ir.expr_values_with_methods().get(&assign.rhs[0]) else {
                    return;
                };
                let func = ir.prog.functions.get(tuple.func);
                for &rid in referrers(func, tuple.value) {
                    let InstrData::Extract(Extract { index, .. }) = func.instrs.get(rid) else {
                        continue;
                    };
                    if let Some(id) = named_ident(&assign.lhs[*index]) {
                        let v = Value::Instr(rid);
                        if !plainly_used(func, v) && !uses.has_use(tuple.func, v) {
                            report(pos, id);
                        }
                    }
                }
                return;
            }
            let compound = !matches!(assign.tok, Some(Token::ASSIGN | Token::DEFINE));
            for (lhs, rhs) in assign.lhs.iter().zip(assign.rhs.iter()) {
                let Some(id) = named_ident(lhs) else {
                    continue;
                };
                // A constant expression has no value of its own; `n += 1` is
                // then judged by the sum it stores.
                let rhs = unused(rhs).or_else(|| compound.then(|| unused(lhs)).flatten());
                if rhs == Some(true) {
                    report(pos, id);
                }
            }
        }
        _ => {}
    });
    for (pos, msg) in pending {
        // Upstream skips only goyacc output (`code.Generator(pass, node.Pos())
        // == generated.Goyacc`), not generated code in general.
        if guff_analysis::code::generator_at(pass, pos)
            == Some(guff_analysis::passes::facts::generated::Generator::Goyacc)
        {
            continue;
        }
        pass.reportf(pos, msg);
    }
    Ok(None)
}

fn sa4006_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA4006",
        doc: "a value assigned to a variable is never read before being overwritten",
        url: "https://staticcheck.dev/docs/checks/#SA4006",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer(), buildir::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa4006_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa4006_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
