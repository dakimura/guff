//! SA9008 — else branch of a type assertion reads the wrong value.
//!
//! Port of `honnef.co/go/tools/staticcheck/sa9008` (v0.8.2).
//!
//! The pattern is
//! `(IfStmt (AssignStmt [obj ok] ":=" (TypeAssertExpr obj _)) ok _ elseBranch)`:
//! the asserted expression is the identifier being shadowed, so only
//! `if x, ok := x.(T)` qualifies. A read of `x` in the else branch counts while
//! its value is still the assertion's: not after `x = y`, and not once `x` is
//! in memory because its address was taken.

use std::sync::OnceLock;

use guff::ast::{AssignStmt, Expr, IfStmt, Stmt, TypeAssertExpr};
use guff::node_mask;
use guff::token::Token;
use guff::walk::{preorder, stmt_ref, NodeRef};
use guff_analysis::callcheck::flatten_ir_value;
use guff_analysis::code::{object_of, unparen};
use guff_analysis::passes::buildir::{self, BuildIrResult};
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RelatedInformation, RunError, RunFn,
};

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "SA9008 requires inspect analyzer".to_string())?
        .clone();
    let ir = pass
        .result_of::<BuildIrResult>(buildir::analyzer())
        .ok_or_else(|| "SA9008 requires buildir analyzer".to_string())?;

    let mut pending = Vec::new();
    inspect.preorder_typed(node_mask!(IfStmt), pass.files(), |n| {
        if let NodeRef::IfStmt(ifs) = n {
            check_if(pass, ir, ifs, &mut pending);
        }
    });
    for d in pending {
        pass.report(d);
    }
    Ok(None)
}

fn check_if(
    pass: &Pass<'_>,
    ir: &BuildIrResult,
    ifs: &IfStmt,
    pending: &mut Vec<Diagnostic>,
) -> Option<()> {
    let Stmt::AssignStmt(AssignStmt { lhs, rhs, tok, .. }) = ifs.init.as_deref()? else {
        return None;
    };
    // The pattern spells the operator.
    if *tok != Some(Token::DEFINE) {
        return None;
    }
    let ([Expr::Ident(obj), Expr::Ident(ok)], [rhs]) = (lhs.as_slice(), rhs.as_slice()) else {
        return None;
    };
    let Expr::TypeAssertExpr(TypeAssertExpr { x, .. }) = unparen(rhs) else {
        return None;
    };
    // The second `obj` and `ok` of the pattern are compared by name: it is the
    // *shadowed* `x` that is asserted.
    let Expr::Ident(shadowed) = unparen(x) else {
        return None;
    };
    if shadowed.name != obj.name || !matches!(unparen(&ifs.cond), Expr::Ident(c) if c.name == ok.name)
    {
        return None;
    }
    let else_ = ifs.else_.as_deref()?;

    let (fid, shadowee, is_addr) = ir.view_ident(obj.id)?;
    if is_addr || !ir.is_enclosing_func(fid) {
        return None;
    }
    let shadow = object_of(pass, obj)?;
    let view = ir.view(fid);
    let func = view.func(ir.prog.functions.get(fid));
    preorder(stmt_ref(else_), |n| {
        let NodeRef::Ident(id) = n else {
            return true;
        };
        if object_of(pass, id) != Some(shadow) {
            return true;
        }
        // `irfn.ValueForExpr`: a read in a closure belongs to another function.
        let same = ir.view_ident(id.id).is_some_and(|(f, v, is_addr)| {
            f == fid
                && !is_addr
                && flatten_ir_value(func, v).map(|v| view.resolve(v)) == Some(shadowee)
        });
        if same {
            let related = |pos: guff::Pos, message: &str| RelatedInformation {
                pos: pos.0 as u32,
                end: 0,
                message: message.into(),
            };
            pending.push(Diagnostic {
                pos: id.name_pos.0 as u32,
                message: format!(
                    "{} refers to the result of a failed type assertion and is a zero value, not the value that was being type-asserted",
                    id.name
                ),
                related: vec![
                    related(obj.name_pos, "this is the variable being read"),
                    related(x.pos(), "this is the variable being shadowed"),
                ],
                ..Diagnostic::default()
            });
        }
        true
    });
    Some(())
}

fn sa9008_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA9008",
        doc: "else branch of a type assertion is probably not reading the right value",
        url: "https://staticcheck.dev/docs/checks/#SA9008",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer(), buildir::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa9008_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa9008_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
