//! SA4014 — duplicate conditions in if/else if chain
//!
//! Port of `honnef.co/go/tools/staticcheck/sa4014`.

use std::sync::OnceLock;

use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, RunError, RunFn, Pass};


use std::collections::{HashMap, HashSet};

use guff::ast::{Expr, IfStmt, Stmt};
use guff::node_mask;
use guff::walk::NodeRef;

use crate::render::render_expr;

use crate::sideeffects::may_have_side_effects;

/// The conditions of the chain starting at `if_`, or `None` when one of its
/// ifs has an init statement or a side effect. Every if reached is marked,
/// the one that stops the walk included: upstream does not start a new chain
/// from an if it has already seen.
fn collect_conds<'a>(
    if_: &'a IfStmt,
    conds: &mut Vec<&'a Expr>,
    seen: &mut HashSet<*const IfStmt>,
) -> Option<()> {
    seen.insert(if_);
    if if_.init.is_some() || may_have_side_effects(&if_.cond) { return None; }
    conds.push(&if_.cond);
    match if_.else_.as_deref() {
        Some(Stmt::IfStmt(elif)) => collect_conds(elif, conds, seen),
        _ => Some(()),
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "SA4014 requires inspect analyzer".to_string())?
        .clone();
    let mut seen: HashSet<*const IfStmt> = HashSet::new();
    let mut pending: Vec<(u32, String)> = Vec::new();
    inspect.preorder_typed(node_mask!(IfStmt), pass.files(), |node| {
        let NodeRef::IfStmt(if_) = node else { return };
        if seen.contains(&std::ptr::from_ref(if_)) { return; }
        if if_.else_.is_none() { return; }
        let mut conds = Vec::new();
        if collect_conds(if_, &mut conds, &mut seen).is_none() { return; }
        if conds.len() < 2 { return; }
        let mut counts: HashMap<String, usize> = HashMap::new();
        for cond in conds {
            let s = render_expr(pass, cond);
            let c = counts.entry(s).or_insert(0);
            *c += 1;
            if *c == 2 {
                // Use Pos, not node id — FileSet maps offsets, and ids are only
                // for types.Info keys (misusing id landed diagnostics in deps).
                pending.push((cond.pos().0 as u32, "this condition occurs multiple times in this if/else if chain".into()));
            }
        }
    });
    for (pos, msg) in pending { pass.reportf(pos, msg); }
    Ok(None)
}


fn sa4014_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA4014",
        doc: "duplicate conditions in if/else if chain",
        url: "https://staticcheck.dev/docs/checks/#SA4014",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa4014_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa4014_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
