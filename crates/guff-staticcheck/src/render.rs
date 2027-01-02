//! `report.Render`: Go expressions and statements as go/printer writes them.
//!
//! There used to be a hand-written printer here too, for messages. It put
//! blanks around every binary operator, answered `<expr>` for the kinds it did
//! not know, and dropped the parentheses a synthetic tree needs — so messages
//! read `can be simplified to !<expr>`, two function literals compared equal
//! (SA2001, SA4014, SA4018), and QF1006's fix turned `b || c && d` into a
//! condition that is not its negation. Everything goes through
//! `format::node` now; do not add a second one.

use std::borrow::Cow;

use guff::ast::{Expr, Stmt};
use guff::format;
use guff::parser::{parse_expr_from, PARSE_COMMENTS};
use guff::position::FileSet;
use guff::printer::PrintNode;
use guff::walk::{expr_ref, preorder, NodeRef};
use guff_analysis::comments::source_between;
use guff_analysis::Pass;
use guff_types::TypeId;

use crate::astutil::for_each_child_mut;

/// Render `typ` the way upstream does in messages: qualified by import path,
/// except for types declared in the package under analysis, which appear bare.
///
/// This is `types.TypeString(typ, types.RelativeTo(pass.Pkg))`. Passing a nil
/// qualifier instead prints `example.com/pkg.T` where upstream prints `T`.
pub fn type_string_rel(pass: &Pass<'_>, typ: TypeId) -> Option<String> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let this = pass.pkg().types;
    let qf = |pkg: guff_types::PackageId, parena: &guff_types::arena::PackageArena| -> String {
        if Some(pkg) == this {
            String::new()
        } else {
            parena.get(pkg).path().to_string()
        }
    };
    Some(guff_types::typestring::type_string(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        typ,
        Some(&qf),
    ))
}

/// `report.Render`: `format.Node(&buf, pass.Fset, x)`.
pub fn render_node(pass: &Pass<'_>, expr: &Expr) -> Option<String> {
    let expr = with_comments(pass, expr);
    let mut buf = Vec::new();
    format::node(&mut buf, pass.fset(), PrintNode::Expr(&expr)).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// [`render_node`] where a string is needed whatever happens. The printer
/// writes to a `Vec` and does not fail; upstream panics if it does.
pub fn render_expr(pass: &Pass<'_>, expr: &Expr) -> String {
    render_node(pass, expr).unwrap_or_default()
}

/// `report.RenderArgs`: each argument printed on its own.
pub fn render_args(pass: &Pass<'_>, args: &[Expr]) -> String {
    let args: Vec<String> = args.iter().map(|a| render_expr(pass, a)).collect();
    args.join(", ")
}

/// [`render_node`] for a statement.
///
/// `edit.ReplaceWithNode` takes an `ast.Node`, and a few checks replace one
/// statement with another — S1036 collapses an `if`/`else` to the assignment in
/// its then-branch — so the same go/printer path has to accept a `Stmt`.
pub fn render_stmt(pass: &Pass<'_>, stmt: &Stmt) -> Option<String> {
    let mut buf = Vec::new();
    let print = |stmt: &Stmt, buf: &mut Vec<u8>| {
        format::node(buf, pass.fset(), PrintNode::Stmt(stmt)).ok()
    };
    match stmt {
        Stmt::AssignStmt(a) if a.lhs.iter().chain(&a.rhs).any(can_hold_comments) => {
            let mut a = a.clone();
            for e in a.lhs.iter_mut().chain(&mut a.rhs) {
                attach_comments(pass, e);
            }
            print(&Stmt::AssignStmt(a), &mut buf)?;
        }
        _ => print(stmt, &mut buf)?,
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// Whether `expr` contains a node that go/parser hangs comments on: a struct
/// field, an interface element, or a declaration in a function literal.
fn can_hold_comments(expr: &Expr) -> bool {
    let mut found = false;
    preorder(expr_ref(expr), |n| {
        found |= matches!(
            n,
            NodeRef::StructType(_) | NodeRef::InterfaceType(_) | NodeRef::FuncLit(_)
        );
        !found
    });
    found
}

/// `expr` with the comments its fields and declarations carry upstream.
///
/// go/printer writes a node's own comments — a field's doc and its trailing
/// comment — even when it prints the node alone, and the analysis AST is
/// parsed without them. Free-standing comments are not printed either way.
fn with_comments<'e>(pass: &Pass<'_>, expr: &'e Expr) -> Cow<'e, Expr> {
    if !can_hold_comments(expr) {
        return Cow::Borrowed(expr);
    }
    let mut expr = expr.clone();
    attach_comments(pass, &mut expr);
    Cow::Owned(expr)
}

fn attach_comments(pass: &Pass<'_>, expr: &mut Expr) {
    if matches!(
        expr,
        Expr::StructType(_) | Expr::InterfaceType(_) | Expr::FuncLit(_) | Expr::FuncType(_)
    ) {
        if let Some(twin) = reparse_with_comments(pass, expr) {
            *expr = twin;
        }
        return;
    }
    for_each_child_mut(expr, &mut |c| attach_comments(pass, c));
}

/// The node parsed again from its own source, with comments, at the positions
/// it has in the pass's `FileSet`. `None` when its source has no comment.
///
/// Only the node is parsed, not the file: the cost is the finding's, however
/// many findings a file has.
fn reparse_with_comments(pass: &Pass<'_>, expr: &Expr) -> Option<Expr> {
    let (pos, end) = (expr.pos(), expr.end());
    let src = source_between(pass, pos, end)?;
    if memchr::memmem::find(&src, b"//").is_none() && memchr::memmem::find(&src, b"/*").is_none() {
        return None;
    }
    let fset = FileSet::new();
    if pos.0 < 2 {
        return None;
    }
    // A pad that ends right before `pos`, so the source is added at `pos` and
    // the new nodes need no rebasing.
    fset.add_file("", 1, pos.0 - 2);
    let twin = parse_expr_from(&fset, "", &src, PARSE_COMMENTS).ok()?;
    let same = std::mem::discriminant(&twin) == std::mem::discriminant(expr);
    (same && twin.pos() == pos && twin.end() == end).then_some(twin)
}
