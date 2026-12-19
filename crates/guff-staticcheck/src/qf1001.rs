//! QF1001 — apply De Morgan's law.
//!
//! Port of `honnef.co/go/tools/quickfix/qf1001`.
//!
use std::collections::HashSet;
use std::sync::OnceLock;

use guff::ast::{BinaryExpr, Expr, Ident, ParenExpr, UnaryExpr};
use guff::node_mask;
use guff::token::Token;
use guff::walk::{NodeMask, NodeRef, expr_ref, preorder};
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};
use guff_types::alias::unalias_readonly;
use guff_types::predicates::is_float;

use crate::render::render_node;

fn unparen(expr: &Expr) -> &Expr {
    match expr {
        Expr::ParenExpr(p) => unparen(&p.x),
        _ => expr,
    }
}

fn has_floats(pass: &Pass<'_>, expr: &Expr) -> bool {
    let Some(info) = pass.types_info() else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let mut found = false;
    preorder(expr_ref(expr), |node| {
        if found {
            return false;
        }
        // Check typed expression nodes via their AST id when available.
        let id = match node {
            NodeRef::Ident(e) => e.id(),
            NodeRef::BasicLit(e) => e.id,
            NodeRef::ParenExpr(e) => e.id,
            NodeRef::SelectorExpr(e) => e.id,
            NodeRef::IndexExpr(e) => e.id,
            NodeRef::CallExpr(e) => e.id,
            NodeRef::StarExpr(e) => e.id,
            NodeRef::UnaryExpr(e) => e.id,
            NodeRef::BinaryExpr(e) => e.id,
            NodeRef::SliceExpr(e) => e.id,
            NodeRef::TypeAssertExpr(e) => e.id,
            NodeRef::CompositeLit(e) => e.id,
            NodeRef::IndexListExpr(e) => e.id,
            NodeRef::KeyValueExpr(e) => e.id,
            _ => return true,
        };
        if let Some(tav) = info.types.get(&id) {
            let typ = unalias_readonly(&artifacts.types, tav.typ);
            if is_float(&artifacts.types, typ) {
                found = true;
                return false;
            }
        }
        true
    });
    found
}

/// `astutil.NegateDeMorgan`: the negation as a new tree whose leaves are the
/// original nodes, positions and all. Synthetic nodes carry no position, as
/// upstream's `&ast.BinaryExpr{}` / `&ast.UnaryExpr{}` do, so go/printer lays
/// them out from the leaves.
fn negate_de_morgan(expr: &Expr, recursive: bool) -> Expr {
    match expr {
        Expr::BinaryExpr(b) => {
            let (op, x, y) = match b.op {
                Token::EQL => (Token::NEQ, (*b.x).clone(), (*b.y).clone()),
                Token::LSS => (Token::GEQ, (*b.x).clone(), (*b.y).clone()),
                Token::GTR => (Token::LEQ, (*b.x).clone(), (*b.y).clone()),
                Token::NEQ => (Token::EQL, (*b.x).clone(), (*b.y).clone()),
                Token::LEQ => (Token::GTR, (*b.x).clone(), (*b.y).clone()),
                Token::GEQ => (Token::LSS, (*b.x).clone(), (*b.y).clone()),
                Token::LAND => (
                    Token::LOR,
                    negate_de_morgan(&b.x, recursive),
                    negate_de_morgan(&b.y, recursive),
                ),
                Token::LOR => (
                    Token::LAND,
                    negate_de_morgan(&b.x, recursive),
                    negate_de_morgan(&b.y, recursive),
                ),
                // Upstream leaves `out` zero-valued here; a boolean binary
                // expression under `!` has no other operator.
                _ => return not(expr.clone()),
            };
            Expr::BinaryExpr(BinaryExpr {
                x: Box::new(x),
                op_pos: Default::default(),
                op,
                y: Box::new(y),
                id: 0,
            })
        }
        Expr::ParenExpr(p) => {
            if recursive {
                paren(negate_de_morgan(&p.x, recursive))
            } else {
                not(expr.clone())
            }
        }
        Expr::UnaryExpr(u) if u.op == Token::NOT => (*u.x).clone(),
        _ => not(expr.clone()),
    }
}

fn not(x: Expr) -> Expr {
    Expr::UnaryExpr(UnaryExpr {
        op_pos: Default::default(),
        op: Token::NOT,
        x: Box::new(x),
        id: 0,
    })
}

fn paren(x: Expr) -> Expr {
    Expr::ParenExpr(ParenExpr {
        lparen: Default::default(),
        x: Box::new(x),
        rparen: Default::default(),
        id: 0,
    })
}

/// `astutil.CopyExpr` fails on a `*ast.FuncLit` or `*ast.FuncType` anywhere it
/// descends — everywhere but inside struct and interface types, which it
/// copies shallowly — and the check then reports nothing at all.
fn copyable(expr: &Expr) -> bool {
    let mut ok = true;
    preorder(expr_ref(expr), |node| {
        if !ok {
            return false;
        }
        match node {
            NodeRef::FuncLit(_) | NodeRef::FuncType(_) => {
                ok = false;
                false
            }
            NodeRef::StructType(_) | NodeRef::InterfaceType(_) => false,
            _ => true,
        }
    });
    ok
}

/// Every expression directly below `e`, in the places `astutil.Apply` visits.
///
/// Struct and interface types are not entered: their field types are not
/// rewritten here. Upstream strips parentheses there too, and — because
/// `CopyExpr` copies those types and an IndexListExpr's `Indices` shallowly —
/// does so in the original tree, so even its unsimplified renders lose them.
/// That side effect is not reproduced.
fn for_each_child_mut(e: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
    match e {
        Expr::CompositeLit(c) => {
            if let Some(t) = c.ty.as_deref_mut() {
                f(t);
            }
            c.elts.iter_mut().for_each(|x| f(x));
        }
        Expr::ParenExpr(p) => f(&mut p.x),
        Expr::SelectorExpr(s) => f(&mut s.x),
        Expr::IndexExpr(i) => {
            f(&mut i.x);
            f(&mut i.index);
        }
        Expr::IndexListExpr(i) => {
            f(&mut i.x);
            i.indices.iter_mut().for_each(|x| f(x));
        }
        Expr::SliceExpr(s) => {
            f(&mut s.x);
            for x in [&mut s.low, &mut s.high, &mut s.max].into_iter().flatten() {
                f(x);
            }
        }
        Expr::TypeAssertExpr(t) => {
            f(&mut t.x);
            if let Some(ty) = t.ty.as_deref_mut() {
                f(ty);
            }
        }
        Expr::CallExpr(c) => {
            f(&mut c.fun);
            c.args.iter_mut().for_each(|x| f(x));
        }
        Expr::StarExpr(s) => f(&mut s.x),
        Expr::UnaryExpr(u) => f(&mut u.x),
        Expr::BinaryExpr(b) => {
            f(&mut b.x);
            f(&mut b.y);
        }
        Expr::KeyValueExpr(kv) => {
            f(&mut kv.key);
            f(&mut kv.value);
        }
        Expr::ArrayType(a) => {
            if let Some(l) = a.len.as_deref_mut() {
                f(l);
            }
            f(&mut a.elt);
        }
        Expr::MapType(m) => {
            f(&mut m.key);
            f(&mut m.value);
        }
        Expr::ChanType(c) => f(&mut c.value),
        Expr::Ellipsis(el) => {
            if let Some(x) = el.elt.as_deref_mut() {
                f(x);
            }
        }
        Expr::BadExpr(_)
        | Expr::Ident(_)
        | Expr::BasicLit(_)
        | Expr::FuncLit(_)
        | Expr::StructType(_)
        | Expr::FuncType(_)
        | Expr::InterfaceType(_) => {}
    }
}

fn placeholder() -> Expr {
    Expr::Ident(Ident::new_ident("_"))
}

/// One `astutil.Apply` pass of `SimplifyParentheses`'s `post`: bottom-up, drop
/// every `ParenExpr`, and turn `x op (y op z)` into `(x op y) op z` — for any
/// operator, associative or not, as upstream does. Returns whether anything
/// changed.
fn simplify_pass(e: &mut Expr) -> bool {
    let mut changed = false;
    for_each_child_mut(e, &mut |c| changed |= simplify_pass(c));
    if let Expr::ParenExpr(p) = e {
        let x = std::mem::replace(&mut *p.x, placeholder());
        *e = x;
        changed = true;
    }
    let rotate = matches!(e, Expr::BinaryExpr(b) if matches!(&*b.y, Expr::BinaryExpr(r) if r.op == b.op));
    if rotate {
        let Expr::BinaryExpr(mut root) = std::mem::replace(e, placeholder()) else {
            unreachable!()
        };
        let Expr::BinaryExpr(mut pivot) = std::mem::replace(&mut *root.y, placeholder()) else {
            unreachable!()
        };
        root.y = std::mem::replace(&mut pivot.x, Box::new(placeholder()));
        pivot.x = Box::new(Expr::BinaryExpr(root));
        *e = Expr::BinaryExpr(pivot);
        changed = true;
    }
    changed
}

/// `astutil.SimplifyParentheses`. go/printer puts back the parentheses the
/// operator precedences need.
fn simplify_parentheses(mut e: Expr) -> Expr {
    while simplify_pass(&mut e) {}
    e
}

/// The `!` expressions whose parent is a binary expression or the condition /
/// tag of an `if`, `for` or `switch` — `c.Parent().Node()` in upstream, so a
/// `!` under a `ParenExpr` or a call does not count.
fn wrapped_nots(inspect: &inspect::InspectResult, pass: &Pass<'_>) -> HashSet<i64> {
    let mut out = HashSet::new();
    let mut add = |e: &Expr| {
        if let Expr::UnaryExpr(u) = e {
            if u.op == Token::NOT {
                out.insert(u.op_pos.0);
            }
        }
    };
    const WANTED: NodeMask = node_mask!(BinaryExpr, ForStmt, IfStmt, SwitchStmt);
    inspect.preorder_typed(WANTED, pass.files(), |node| match node {
        NodeRef::IfStmt(i) => add(&i.cond),
        NodeRef::ForStmt(f) => {
            if let Some(c) = &f.cond {
                add(c);
            }
        }
        NodeRef::SwitchStmt(s) => {
            if let Some(t) = &s.tag {
                add(t);
            }
        }
        NodeRef::BinaryExpr(b) => {
            add(&b.x);
            add(&b.y);
        }
        _ => {}
    });
    out
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "QF1001 requires inspect analyzer".to_string())?
        .clone();

    let wrapped = wrapped_nots(&inspect, pass);
    let mut pending: Vec<(u32, u32, Vec<(String, String)>)> = Vec::new();
    inspect.preorder_typed(node_mask!(UnaryExpr), pass.files(), |node| {
        let NodeRef::UnaryExpr(u) = node else {
            return;
        };
        if u.op != Token::NOT {
            return;
        }
        // Match `!BinaryExpr` or `!(BinaryExpr)` (unparen).
        let inner = unparen(&u.x);
        let Expr::BinaryExpr(_) = inner else {
            return;
        };
        if has_floats(pass, inner) {
            return;
        }
        if !copyable(inner) {
            return;
        }
        let n = negate_de_morgan(inner, false);
        let nr = negate_de_morgan(inner, true);
        let ns = simplify_parentheses(n.clone());
        let nrs = simplify_parentheses(nr.clone());
        // Always parenthesise under a binary expression or an if/for/switch
        // header; go/printer strips the redundant ones when the file is
        // formatted.
        let wrap = wrapped.contains(&u.op_pos.0);
        let render = |e: Expr| render_node(pass, &if wrap { paren(e) } else { e });
        let (Some(bn), Some(bnr), Some(bns), Some(bnrs)) =
            (render(n), render(nr), render(ns), render(nrs))
        else {
            return;
        };
        // Upstream's fix list, literally: the plain form always, the
        // simplified one when simplifying changes the text, and the recursive
        // pair only when recursion changes it — compared against `bn` /
        // `bnr`, not against every fix already kept, and in this order.
        let mut fixes = vec![("Apply De Morgan's law".to_string(), bn.clone())];
        if bn != bns {
            fixes.push(("Apply De Morgan's law & simplify".to_string(), bns));
        }
        if bn != bnr {
            let simplify = bnr != bnrs;
            fixes.push(("Apply De Morgan's law recursively".to_string(), bnr));
            if simplify {
                fixes.push(("Apply De Morgan's law recursively & simplify".to_string(), bnrs));
            }
        }
        pending.push((
            u.op_pos.0 as u32,
            // UnaryExpr ends at the end of its operand.
            u.x.end().0 as u32,
            fixes,
        ));
    });

    for (pos, end, fixes) in pending {
        let fixes = fixes
            .into_iter()
            .map(|(message, new_text)| SuggestedFix {
                message,
                text_edits: vec![TextEdit { pos, end, new_text, empty_non_nil: false }],
            })
            .collect();
        pass.report(Diagnostic {
            pos,
            end,
            message: "could apply De Morgan's law".into(),
            suggested_fixes: fixes,
            ..Diagnostic::default()
        });
    }
    Ok(None)
}

fn qf1001_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "QF1001",
        doc: "apply De Morgan's law",
        url: "https://staticcheck.dev/docs/checks/#QF1001",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(qf1001_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn qf1001_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
