//! `shift` — check for shifts that exceed the width of the integer.
//!
//! Port of `golang.org/x/tools/go/analysis/passes/shift` (shift.go, dead.go).

use std::sync::OnceLock;

use guff::ast::{AssignStmt, BinaryExpr, Expr, IfStmt, Stmt, SwitchStmt};
use guff::node_mask;
use guff::walk::NodeRef;
use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, RunError, RunFn, Pass};
use guff_constant::{bool_val, int64_val, to_int, uint64_val, Kind, Value};
use guff_types::arena::TypeArena;

use crate::expreq::{token_is_shift, token_is_shift_assign};
use crate::govet_util::format_expr;

/// `pass.TypesInfo.Types[expr].Value`.
fn const_value<'a>(pass: &'a Pass<'_>, expr: &Expr) -> Option<&'a Value> {
    pass.types_info()?.types.get(&expr.id())?.val.as_ref()
}

/// The smallest width in bits over the type set of `expr`'s type, and whether
/// the set holds more than one width. `None` when the set is unrestricted.
///
/// `scratch` is a copy of the package's type arena, made for the first operand
/// whose type is a type parameter: computing a type set needs a mutable one.
fn min_bit_width(
    pass: &Pass<'_>,
    expr: &Expr,
    scratch: &mut Option<TypeArena>,
) -> Option<(i64, bool)> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let (objects, packages) = (&artifacts.objects, &artifacts.packages);
    let t = pass.types_info()?.types.get(&expr.id())?.typ;
    let sizes = pass.types_sizes();
    if !guff_types::predicates::is_type_param(&artifacts.types, t) {
        return Some((8 * sizes.sizeof(&artifacts.types, objects, packages, t), false));
    }
    let types = scratch.get_or_insert_with(|| artifacts.types.clone());
    let terms = guff_types::typeset::typeparams_type_set_of(types, objects, packages, t)?;
    let widths: Vec<i64> = terms
        .iter()
        .map(|&(_, term)| 8 * sizes.sizeof(types, objects, packages, term))
        .collect();
    let min = *widths.iter().min()?;
    Some((min, widths.iter().any(|&w| w != min)))
}

/// Upstream's `checkLongShift`.
fn check_long_shift(
    pass: &Pass<'_>,
    x: &Expr,
    y: &Expr,
    scratch: &mut Option<TypeArena>,
    pending: &mut Vec<(u32, String)>,
) {
    if const_value(pass, x).is_some() {
        // Shifts of constants are used for 32/64 bit detection tricks.
        return;
    }
    let Some(v) = const_value(pass, y) else {
        return;
    };
    // `x << 8.0` is a legal shift whose count is recorded as a float.
    let (amt, exact) = int64_val(&to_int(v.clone()));
    // No integer type is narrower than 8 bits, so smaller counts always fit.
    if !exact || amt < 8 {
        return;
    }
    let Some((bits, varies)) = min_bit_width(pass, x, scratch) else {
        return;
    };
    if amt >= bits {
        // Upstream: `astutil.Format(pass.Fset, x)`. The old fallback here
        // was the literal string "x", so every operand that was not a bare
        // identifier — `s.f`, `a[0]`, `(i)` — reported the letter x.
        let name = format_expr(pass, x);
        let qualifier = if varies { "may be " } else { "" };
        pending.push((
            // Both node kinds start where their left operand does.
            x.pos().0 as u32,
            format!("{name} ({qualifier}{bits} bits) too small for shift of {amt}"),
        ));
    }
}

/// Upstream's `updateDead`: records the source ranges of the branches of `n`
/// that a constant condition makes unreachable.
///
/// Upstream marks every node below a dead branch; a node lies below one exactly
/// when its position is inside the branch's range.
fn update_dead(pass: &Pass<'_>, n: NodeRef<'_>, dead: &mut Vec<(u32, u32)>) {
    let mut set_dead = |pos: guff::Pos, end: guff::Pos| dead.push((pos.0 as u32, end.0 as u32));
    match n {
        NodeRef::IfStmt(IfStmt { cond, body, else_, .. }) => {
            let Some(v) = const_value(pass, cond).filter(|v| v.kind() == Kind::Bool) else {
                return;
            };
            if !bool_val(v) {
                set_dead(body.pos(), body.end());
            } else if let Some(e) = else_ {
                set_dead(e.pos(), e.end());
            }
        }
        NodeRef::SwitchStmt(SwitchStmt { tag, body, .. }) => {
            // Without a tag, a clause is dead when all its expressions are
            // constant false; with a constant integer tag, when all of them
            // are integer constants other than the tag.
            let tag_n = match tag {
                None => None,
                Some(tag) => {
                    let Some(v) = const_value(pass, tag).filter(|v| v.kind() == Kind::Int) else {
                        return;
                    };
                    let (n, exact) = uint64_val(v);
                    if !exact {
                        return;
                    }
                    Some(n)
                }
            };
            let never_matches = |expr: &Expr| {
                let Some(v) = const_value(pass, expr) else {
                    return false;
                };
                match tag_n {
                    None => v.kind() == Kind::Bool && !bool_val(v),
                    Some(tag_n) => {
                        v.kind() == Kind::Int && {
                            let (n, exact) = uint64_val(v);
                            exact && n != tag_n
                        }
                    }
                }
            };
            for s in &body.list {
                let Stmt::CaseClause(cc) = s else { continue };
                // An empty list is the default clause.
                if !cc.list.is_empty() && cc.list.iter().all(never_matches) {
                    set_dead(s.pos(), s.end());
                }
            }
        }
        _ => {}
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "shift requires inspect analyzer".to_string())?
        .clone();

    let mut pending = Vec::new();
    let mut scratch = None;
    inspect.preorder_typed(node_mask!(AssignStmt, BinaryExpr), pass.files(), |n| {
        match n {
            NodeRef::BinaryExpr(BinaryExpr { op, x, y, .. }) if token_is_shift(*op) => {
                check_long_shift(pass, x, y, &mut scratch, &mut pending);
            }
            NodeRef::AssignStmt(AssignStmt { tok, lhs, rhs, .. })
                if lhs.len() == 1 && rhs.len() == 1 && token_is_shift_assign(*tok) =>
            {
                check_long_shift(pass, &lhs[0], &rhs[0], &mut scratch, &mut pending);
            }
            _ => {}
        }
    });
    if pending.is_empty() {
        return Ok(None);
    }

    // Upstream computes the dead nodes first; only the few packages with a
    // candidate need them.
    let mut dead = Vec::new();
    inspect.preorder_typed(node_mask!(IfStmt, SwitchStmt), pass.files(), |n| {
        update_dead(pass, n, &mut dead);
    });
    for (pos, message) in pending {
        if !dead.iter().any(|&(lo, hi)| lo <= pos && pos < hi) {
            pass.reportf(pos, message);
        }
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "shift",
        doc: "check for shifts that equal or exceed the width of the integer",
        url: "https://pkg.go.dev/golang.org/x/tools/go/analysis/passes/shift",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}
