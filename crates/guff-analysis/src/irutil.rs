//! Pieces of `honnef.co/go/tools/go/ir/irutil` that guff-ssa cannot answer
//! from its own instructions.

use std::collections::HashSet;

use guff::ast::{BlockStmt, Expr, Ident, Stmt};
use guff::token::Token;
use guff::walk::{preorder_prune, NodeRef};

use crate::pass::Pass;

/// `Type.Pos()` (the `func` keyword) of every function declaration and
/// literal whose own body assigns to `_`.
///
/// honnef's IR keeps `_ = x` as a `BlankStore`, an instruction that neither
/// `irutil.IsStub` (the purity fact, so SA4017) nor `irutil.IsTrivial`
/// (SA4023) allows — upstream's own testdata relies on it (`_ = x // not a
/// trivial function`). go/ssa, and so guff-ssa, emit nothing for a store to
/// the blank identifier, so the body is read instead. A guff-ssa function is
/// matched to its entry by `Function::syntax_pos` (the `func` keyword, also
/// for a generic instance) or, for a literal, `Function::decl_pos`.
///
/// Nested literals are functions of their own and are judged separately.
/// honnef drops unreachable blocks, and an `_ =` in one with them: statements
/// that follow a `return`, a `goto`/`break`/`continue`/`fallthrough` or a
/// `panic(…)` call in the same list are skipped, up to the next label.
///
/// `_, _ = f()` is also a `BlankStore` upstream, but the `Extract` before it
/// already does work in both IRs.
pub fn blank_store_funcs(pass: &Pass<'_>) -> HashSet<u32> {
    let mut out = HashSet::new();
    for file in pass.files() {
        preorder_prune(NodeRef::File(file), |n| {
            let (ty, body) = match n {
                NodeRef::FuncDecl(fd) => match &fd.body {
                    Some(body) => (&fd.ty, body),
                    None => return false,
                },
                NodeRef::FuncLit(fl) => (&fl.ty, &fl.body),
                _ => return true,
            };
            if stores_to_blank(body) {
                out.insert(ty.pos().0 as u32);
            }
            true
        });
    }
    out
}

fn stores_to_blank(body: &BlockStmt) -> bool {
    let is_blank = |e: &Expr| matches!(e, Expr::Ident(Ident { name, .. }) if name == "_");
    // `[start, end)` of statements no control flow reaches. A parent list is
    // visited before the statements in it, so a range is known before any
    // store inside it is looked at.
    let mut dead: Vec<(u32, u32)> = Vec::new();
    let is_dead = |dead: &[(u32, u32)], pos: u32| dead.iter().any(|&(s, e)| s <= pos && pos < e);
    let mut found = false;
    preorder_prune(NodeRef::BlockStmt(body), |n| {
        if found {
            return false;
        }
        match n {
            NodeRef::FuncLit(_) => false,
            NodeRef::BlockStmt(b) => {
                dead_ranges(&b.list, &mut dead);
                true
            }
            NodeRef::CaseClause(c) => {
                dead_ranges(&c.body, &mut dead);
                true
            }
            NodeRef::CommClause(c) => {
                dead_ranges(&c.body, &mut dead);
                true
            }
            NodeRef::AssignStmt(a) => {
                found |= !a.rhs.is_empty()
                    && a.lhs.iter().any(is_blank)
                    && !is_dead(&dead, a.tok_pos.0 as u32);
                true
            }
            // A local `const _ = …` stores nothing.
            NodeRef::GenDecl(g) => g.tok == Some(Token::VAR),
            // `var _, _ = f()` (n:1) stores only the named results; `var _ =
            // x` (1:1) is a `BlankStore`.
            NodeRef::ValueSpec(v) => {
                found |= v.names.len() == v.values.len()
                    && v.names.iter().any(|n| n.name == "_")
                    && !is_dead(&dead, v.names[0].pos().0 as u32);
                true
            }
            _ => true,
        }
    });
    found
}

/// Push the source ranges of the statements in `list` that follow an
/// unconditional jump, each run ending at the next labeled statement (a
/// `goto` may land there).
fn dead_ranges(list: &[Stmt], out: &mut Vec<(u32, u32)>) {
    let mut start: Option<u32> = None;
    for (i, stmt) in list.iter().enumerate() {
        if matches!(stmt, Stmt::LabeledStmt(_)) {
            if let Some(s) = start.take() {
                out.push((s, list[i - 1].end().0 as u32));
            }
        } else if start.is_none() && i > 0 && jumps_away(&list[i - 1]) {
            start = Some(stmt.pos().0 as u32);
        }
    }
    if let (Some(s), Some(last)) = (start, list.last()) {
        out.push((s, last.end().0 as u32));
    }
}

fn jumps_away(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::ReturnStmt(_) | Stmt::BranchStmt(_) => true,
        // `{ return }` ends the enclosing list as well; so does `L: return`.
        Stmt::BlockStmt(b) => b.list.last().is_some_and(jumps_away),
        Stmt::LabeledStmt(l) => jumps_away(&l.stmt),
        Stmt::ExprStmt(e) => matches!(
            &e.x,
            Expr::CallExpr(c) if matches!(&*c.fun, Expr::Ident(Ident { name, .. }) if name == "panic")
        ),
        _ => false,
    }
}
