//! SA4030 — ineffective attempt at generating random number.
//!
//! Port of `honnef.co/go/tools/staticcheck/sa4030`.

use std::sync::OnceLock;

use guff_analysis::passes::inspect;
use guff_analysis::{match_pos, AnalysisResult, Analyzer, RunError, RunFn, Pass};

use guff::ast::Expr;
use guff::node_mask;
use guff::walk::NodeRef;
use guff_analysis::code::{call_name_object, is_integer_literal, type_func_name};
use guff_types::arena::ObjectData;

use crate::render::render_expr;

/// The `(Symbol name@(Or …))` list of upstream's pattern, as
/// `types.Func.FullName` writes them; the message quotes the one that matched.
const RAND_FUNCS: &[&str] = &[
    "math/rand.Int31n",
    "math/rand.Int63n",
    "math/rand.Intn",
    "(*math/rand.Rand).Int31n",
    "(*math/rand.Rand).Int63n",
    "(*math/rand.Rand).Intn",
    "math/rand/v2.Int32N",
    "math/rand/v2.Int64N",
    "math/rand/v2.IntN",
    "math/rand/v2.N",
    "math/rand/v2.Uint32N",
    "math/rand/v2.Uint64N",
    "math/rand/v2.UintN",
    "(*math/rand/v2.Rand).Int32N",
    "(*math/rand/v2.Rand).Int64N",
    "(*math/rand/v2.Rand).IntN",
    "(*math/rand/v2.Rand).Uint32N",
    "(*math/rand/v2.Rand).Uint64N",
    "(*math/rand/v2.Rand).UintN",
];

fn rand_func(pass: &Pass<'_>, fun: &Expr) -> Option<&'static str> {
    let obj = call_name_object(pass, fun)?;
    let a = pass.pkg().type_artifacts.as_ref()?;
    if !matches!(a.objects.get(obj), ObjectData::Func(_)) {
        return None;
    }
    let name = type_func_name(&a.types, &a.objects, &a.packages, obj);
    RAND_FUNCS.iter().copied().find(|&f| f == name)
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "SA4030 requires inspect analyzer".to_string())?
        .clone();
    let mut pending = Vec::new();
    inspect.preorder_typed(node_mask!(CallExpr), pass.files(), |node| {
        let NodeRef::CallExpr(call) = node else {
            return;
        };
        if call.args.len() != 1 || !is_integer_literal(pass, &call.args[0], 1) {
            return;
        }
        let Some(name) = rand_func(pass, &call.fun) else {
            return;
        };
        let rendered = render_expr(pass, &Expr::CallExpr(call.clone()));
        pending.push((
            match_pos(node),
            format!(
                "{name}(n) generates a random value 0 <= x < n; that is, the generated values don't include n; {rendered} therefore always returns 0"
            ),
        ));
    });
    for (pos, msg) in pending {
        pass.reportf(pos, msg);
    }
    Ok(None)
}

fn sa4030_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA4030",
        doc: "ineffective attempt at generating random number",
        url: "https://staticcheck.dev/docs/checks/#SA4030",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa4030_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa4030_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
