//! SA4029 — ineffective attempt at sorting slice
//!
//! Port of `honnef.co/go/tools/staticcheck/sa4029`.

use std::sync::OnceLock;

use guff_pattern::{must_parse, Pattern};
use guff_analysis::passes::{inspect, typeindex};
use guff_analysis::{any_symbol_visible, match_pos, matches, AnalysisResult, Analyzer, RunError, RunFn, Pass, Diagnostic, SuggestedFix, TextEdit};


use guff::walk::NodeRef;

use guff_types::arena::TypeData;
use guff_types::typestring::type_string;
use crate::render::{render_expr, render_node};

static PAT: OnceLock<Pattern> = OnceLock::new();

fn slice_sort_type(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        "sort.Float64Slice" => Some(("sort.Float64Slice", "Float64s")),
        "sort.IntSlice" => Some(("sort.IntSlice", "Ints")),
        "sort.StringSlice" => Some(("sort.StringSlice", "Strings")),
        _ => None,
    }
}

fn pat() -> &'static Pattern {
    PAT.get_or_init(|| must_parse(r#"(AssignStmt target@(Ident _) "=" (CallExpr typ@(Symbol (Or "sort.Float64Slice" "sort.IntSlice" "sort.StringSlice")) [target]))"#))
}

/// An `AssignStmt` spans its first left-hand expression to its last right-hand
/// one; it has no `pos()`/`end()` of its own.
fn assign_pos(a: &guff::ast::AssignStmt) -> u32 {
    a.lhs.first().map(|e| e.pos().0).unwrap_or(0) as u32
}

fn assign_end(a: &guff::ast::AssignStmt) -> u32 {
    a.rhs.last().map(|e| e.end().0).unwrap_or(0) as u32
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "SA4029 requires inspect analyzer".to_string())?
        .clone();
    if !any_symbol_visible(pass, &["sort.Float64Slice", "sort.IntSlice", "sort.StringSlice"]) {
        // Reached only through another package's alias.
        return Ok(None);
    }
    let mut pending: Vec<(u32, String, Option<SuggestedFix>)> = Vec::new();
    matches(pass, &inspect, pat(), |node, m| {
        let NodeRef::AssignStmt(assign) = node else { return true };
        let Some(target) = m.state.get("target").and_then(|v| v.as_ident()) else { return true };
        let info = pass.types_info().unwrap();
        let artifacts = pass.pkg().type_artifacts.as_ref().unwrap();
        let Some(tav) = info.types.get(&target.id) else { return true };
        if !matches!(artifacts.types.get(guff_types::unalias_readonly(&artifacts.types, tav.typ)), TypeData::Slice(_)) {
            return true;
        }
        let typ = m
            .state
            .get("typ")
            .and_then(|v| v.as_object())
            .and_then(|o| o.typ(&artifacts.objects))
            .map(|t| {
                let t = guff_types::unalias_readonly(&artifacts.types, t);
                type_string(&artifacts.types, &artifacts.objects, &artifacts.packages, t, None)
            })
            .unwrap_or_default();
        let Some((typ, alt)) = slice_sort_type(&typ) else { return true };
        let rhs = render_expr(pass, &assign.rhs[0]);
        // `edit.ReplaceWithNode(fset, node, sort.<Alt>(target))`: the whole
        // assignment becomes the call, so `x = sort.StringSlice(x)` turns into
        // `sort.Strings(x)` — the assignment itself goes with it.
        let fix = render_node(pass, &guff::ast::Expr::Ident(target.clone())).map(|t| SuggestedFix {
            message: format!("Replace with call to sort.{alt}"),
            text_edits: vec![TextEdit {
                pos: assign_pos(assign),
                end: assign_end(assign),
                new_text: format!("sort.{alt}({t})"),
                empty_non_nil: false,
            }],
        });
        pending.push((
            match_pos(node),
            format!("{typ} is a type, not a function, and {rhs} doesn't sort your values; consider using sort.{alt} instead"),
            fix,
        ));
        true
    });
    // Upstream is the pattern and nothing else — see the note in sa4022 about
    // the duplicate hand-rolled walk this used to carry (reported again at
    // `tok_pos`, hidden by `issues.uniq-by-line`).
    for (pos, message, fix) in pending {
        let Some(fix) = fix else {
            pass.reportf(pos, message);
            continue;
        };
        pass.report(Diagnostic {
            pos,
            message,
            suggested_fixes: vec![fix],
            ..Diagnostic::default()
        });
    }
    Ok(None)
}


fn sa4029_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA4029",
        doc: "ineffective attempt at sorting slice",
        url: "https://staticcheck.dev/docs/checks/#SA4029",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer(), typeindex::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa4029_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa4029_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
