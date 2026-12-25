//! `honnef.co/go/tools/analysis/code.MayHaveSideEffects`, with a nil purity
//! result.
//!
//! Seven checks call it that way upstream — QF1002, QF1003, QF1005, S1001,
//! S1009, SA4014 and SA5002 — and each of them had grown its own copy here,
//! some cruder than others. All were missing the same thing: the
//! `*ast.UnaryExpr` arm recurses into the operand **and then** answers
//! `expr.Op == token.ARROW || expr.Op == token.AND`, so taking an address and
//! receiving from a channel are side effects in themselves. SA4014's copy was
//! `matches!(expr, Expr::CallExpr(_))`, which does not even see a call nested
//! inside a comparison.
//!
//! SA4018 and S1011 pass a real `purity.Result`, under which a call to a
//! function proven pure — or to `len` / `cap` — is *not* a side effect:
//! [`Purity`].
//!
//! Upstream panics on an expression kind it does not handle, so it has no
//! "everything else is pure" default; the `_ => false` below stands for its
//! `Ident` / `BasicLit` / `FuncLit` / type-expression arms, which all return
//! false.

use guff::ast::Expr;
use guff::token::Token;
use guff_analysis::code::used_object;
use guff_analysis::passes::{buildir, facts::purity};
use guff_analysis::Pass;
use guff_types::arena::ObjectData;

/// `purity.Result`, and what it takes to resolve a call's callee.
pub(crate) struct Purity<'p, 'a> {
    pass: &'p Pass<'a>,
    ir: &'p buildir::BuildIrResult,
    pure: &'p purity::PurityResult,
}

impl<'p, 'a> Purity<'p, 'a> {
    /// `None` unless the analyzer requires both `buildir` and `purity`.
    pub(crate) fn of(pass: &'p Pass<'a>) -> Option<Self> {
        Some(Self {
            pass,
            ir: pass.result_of(buildir::analyzer())?,
            pure: pass.result_of(purity::analyzer())?,
        })
    }

    /// Whether evaluating `expr` may have a side effect.
    pub(crate) fn may_have_side_effects(&self, expr: &Expr) -> bool {
        side_effects(expr, &|fun| {
            // `typeutil.Callee`: a function value or a conversion has none.
            let Some(obj) = used_object(self.pass, fun) else {
                return false;
            };
            let Some(artifacts) = self.pass.pkg().type_artifacts.as_ref() else {
                return false;
            };
            match artifacts.objects.get(obj) {
                ObjectData::Func(_) => self.pure.is_pure(&self.ir.prog, obj),
                ObjectData::Builtin(b) => matches!(b.name(), "len" | "cap"),
                _ => false,
            }
        })
    }
}

/// Whether evaluating `expr` may have a side effect, any call being one.
pub(crate) fn may_have_side_effects(expr: &Expr) -> bool {
    side_effects(expr, &|_| false)
}

fn side_effects(expr: &Expr, pure: &dyn Fn(&Expr) -> bool) -> bool {
    let may_have_side_effects = |e: &Expr| side_effects(e, pure);
    match expr {
        Expr::BadExpr(_) => true,
        Expr::CallExpr(c) => !pure(&c.fun) || c.args.iter().any(may_have_side_effects),
        Expr::UnaryExpr(u) => {
            may_have_side_effects(&u.x) || u.op == Token::ARROW || u.op == Token::AND
        }
        Expr::BinaryExpr(b) => may_have_side_effects(&b.x) || may_have_side_effects(&b.y),
        Expr::IndexExpr(i) => may_have_side_effects(&i.x) || may_have_side_effects(&i.index),
        Expr::IndexListExpr(i) => {
            may_have_side_effects(&i.x) || i.indices.iter().any(may_have_side_effects)
        }
        Expr::SelectorExpr(s) => may_have_side_effects(&s.x),
        Expr::StarExpr(s) => may_have_side_effects(&s.x),
        Expr::ParenExpr(p) => may_have_side_effects(&p.x),
        Expr::TypeAssertExpr(t) => may_have_side_effects(&t.x),
        Expr::KeyValueExpr(kv) => may_have_side_effects(&kv.key) || may_have_side_effects(&kv.value),
        Expr::CompositeLit(c) => {
            c.ty.as_deref().is_some_and(may_have_side_effects)
                || c.elts.iter().any(may_have_side_effects)
        }
        Expr::Ellipsis(e) => e.elt.as_deref().is_some_and(may_have_side_effects),
        Expr::SliceExpr(s) => {
            may_have_side_effects(&s.x)
                || s.low.as_ref().is_some_and(|e| may_have_side_effects(e))
                || s.high.as_ref().is_some_and(|e| may_have_side_effects(e))
                || s.max.as_ref().is_some_and(|e| may_have_side_effects(e))
        }
        _ => false,
    }
}
