//! S1009 — omit redundant nil check on slices, maps, and channels.
//!
//! Port of `honnef.co/go/tools/simple/s1009`.
//!
//! **Parentheses.** Upstream states this check as a `pattern` query, and
//! `pattern.match` strips `*ast.ParenExpr` at every recursion (before binding),
//! so `f((x))` matches wherever `f(x)` does. This port descends by hand, so
//! every descent has to `unparen` — `compat/fuzz.py`'s `paren` mutation found
//! nine S-checks going quiet on a parenthesized subexpression at once
//! (COMPAT-HARDENING §4, 2026-08-13).

use std::sync::OnceLock;

use guff::ast::Expr;
use guff::token::Token;
use guff_analysis::code::{is_integer_literal, is_nil, object_of, unparen};
use guff_analysis::passes::inspect;
use guff_analysis::{match_pos, matches, AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_constant::{int64_val, Kind};
use guff_pattern::{must_parse, Matcher, Pattern};
use guff_types::arena::{ObjectData, TypeData};

use crate::astutil::all_terms;
use crate::sideeffects::may_have_side_effects;

static PAT: OnceLock<Pattern> = OnceLock::new();

fn pat() -> &'static Pattern {
    PAT.get_or_init(|| {
        must_parse(
            r#"(BinaryExpr
                (BinaryExpr x lhsOp@(Or "==" "!=") nilly)
                outerOp@(Or "&&" "||")
                (BinaryExpr (CallExpr (Builtin "len") [x]) rhsOp k))"#,
        )
    })
}

/// `isConstZero`: upstream answers **two** questions — is `k` a constant at
/// all, and is it zero. A literal is always a constant; whether it is zero
/// decides only which comparison operators keep the finding
/// (`x == nil || len(x) < N` fires for N != 0, `… len(x) == N` only for N == 0).
///
/// `None` here means "not a constant", and the literal arm used to fall through
/// to it for every literal that was not `0` — so `if (prop == nil) ||
/// (len(prop) < 3)` was dropped before the operator table was ever consulted.
/// beats' `metricbeat/module/jolokia/jmx/config.go:210` is that line, and every
/// non-zero bound in the suite went with it.
fn is_const_zero(pass: &Pass<'_>, expr: &Expr) -> Option<bool> {
    let expr = unparen(expr);
    if matches!(expr, Expr::BasicLit(_)) {
        return Some(is_integer_literal(pass, expr, 0));
    }
    let Expr::Ident(ident) = expr else {
        return None;
    };
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let ObjectData::Const(c) = artifacts.objects.get(object_of(pass, ident)?) else {
        return None;
    };
    // `const zero = 0.0` is a constant whose value is not the *integer* zero.
    let val = c.val();
    Some(val.kind() == Kind::Int && int64_val(val) == (0, true))
}

/// `typeutil.All` over the type of `expr`, naming the kind of the last term.
fn nil_type(pass: &Pass<'_>, expr: &Expr) -> Option<&'static str> {
    let typ = pass.types_info()?.types.get(&expr.id())?.typ;
    let mut name = None;
    all_terms(pass, typ, |term| {
        name = match term {
            TypeData::Slice(_) => Some("nil slices"),
            TypeData::Map(_) => Some("nil maps"),
            TypeData::Chan(_) => Some("nil channels"),
            _ => None,
        };
        name.is_some()
    })
    .then_some(name)?
}

fn check(pass: &Pass<'_>, m: &Matcher<'_>) -> Option<String> {
    let expr = |name| m.state.get(name)?.as_expr();
    let token = |name| m.state.get(name)?.as_token();
    let x = expr("x")?;
    if may_have_side_effects(x) {
        return None;
    }
    let eq_nil = token("outerOp")? == Token::LOR;
    if token("lhsOp")? != (if eq_nil { Token::EQL } else { Token::NEQ }) {
        return None;
    }
    if !is_nil(pass, expr("nilly")?) {
        return None;
    }
    let is_zero = is_const_zero(pass, expr("k")?)?;
    let redundant = match (eq_nil, token("rhsOp")?) {
        (true, Token::EQL) => is_zero,
        (true, Token::LEQ) => true,
        (true, Token::LSS) => !is_zero,
        (false, Token::EQL | Token::GEQ) => !is_zero,
        (false, Token::NEQ) => is_zero,
        (false, Token::GTR) => true,
        _ => false,
    };
    if !redundant {
        return None;
    }
    let nil_type = nil_type(pass, x)?;
    Some(format!("should omit nil check; len() for {nil_type} is defined as zero"))
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "S1009 requires inspect analyzer".to_string())?
        .clone();

    let mut pending: Vec<(u32, String)> = Vec::new();
    matches(pass, &inspect, pat(), |node, m| {
        if let Some(message) = check(pass, &m) {
            pending.push((match_pos(node), message));
        }
        true
    });
    for (pos, message) in pending {
        pass.report_unless_generated(pos, message);
    }
    Ok(None)
}

fn s1009_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "S1009",
        doc: "omit redundant nil check on slices, maps, and channels",
        url: "https://staticcheck.dev/docs/checks/#S1009",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

/// S1009 analyzer singleton.
pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(s1009_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn s1009_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
