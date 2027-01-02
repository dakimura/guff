//! `pattern.matchAST`: what a recalled binding asks of its second occurrence.
//!
//! Field by field, skipping positions, objects and comments — a call's `...` is
//! a position, so `f(a...)` matches `f(a)` — and looking through the wrappers
//! [`MatchValue::strip`] removes, on either side at every level.
//!
//! Two fields without a tag never match: upstream compares the nil
//! `*ast.BasicLit`s as `ast.Node`s, which are not nil interfaces, and finds no
//! case for them. So `func(x int) {}` does not match itself, and neither does
//! any expression containing it.

use guff::ast::{BasicLit, Expr, Field, FieldList, FuncType, Ident, Spec, Stmt};
use guff::walk::NodeRef;

use crate::r#match::MatchValue;

/// Whether `b` is a second occurrence of the expression `a`.
pub fn match_ast(a: &Expr, b: &Expr) -> bool {
    match_values(MatchValue::Expr(a), MatchValue::Expr(b))
}

/// `match` with an AST value on either side.
pub(crate) fn match_values(a: MatchValue<'_>, b: MatchValue<'_>) -> bool {
    use MatchValue as V;
    match (a.strip(), b.strip()) {
        (V::Nil, V::Nil) => true,
        (V::Exprs(a), V::Exprs(b)) => exprs(a, b),
        (V::Stmts(a), V::Stmts(b)) => stmts(a, b),
        // A list of one stands for its element. `strip` has turned an
        // expression statement into an expression, which is no statement.
        (V::Exprs([a]), b @ (V::Expr(_) | V::Node(_))) => match_values(V::Expr(a), b),
        (a @ (V::Expr(_) | V::Node(_)), V::Exprs([b])) => match_values(a, V::Expr(b)),
        (V::Stmts([a]), b @ V::Stmt(_)) => match_values(V::Stmt(a), b),
        (a @ V::Stmt(_), V::Stmts([b])) => match_values(a, V::Stmt(b)),
        // Tokens and strings are not nodes, and only nodes and lists are
        // compared here.
        (a, b) => match (a.as_node(), b.as_node()) {
            (Some(a), Some(b)) => nodes(a, b),
            _ => false,
        },
    }
}

fn exprs(a: &[Expr], b: &[Expr]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| match_ast(a, b))
}

fn stmts(a: &[Stmt], b: &[Stmt]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| stmt(a, b))
}

fn stmt(a: &Stmt, b: &Stmt) -> bool {
    match_values(MatchValue::Stmt(a), MatchValue::Stmt(b))
}

fn both<T>(a: Option<T>, b: Option<T>, eq: impl Fn(T, T) -> bool) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => eq(a, b),
        _ => false,
    }
}

fn opt(a: &Option<Box<Expr>>, b: &Option<Box<Expr>>) -> bool {
    both(a.as_deref(), b.as_deref(), match_ast)
}

fn opt_stmt(a: &Option<Box<Stmt>>, b: &Option<Box<Stmt>>) -> bool {
    both(a.as_deref(), b.as_deref(), stmt)
}

fn names(a: &[Ident], b: &[Ident]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.name == b.name)
}

fn literal(a: &BasicLit, b: &BasicLit) -> bool {
    a.kind == b.kind && a.value == b.value
}

fn fields(a: &FieldList, b: &FieldList) -> bool {
    a.list.len() == b.list.len() && a.list.iter().zip(&b.list).all(|(a, b)| field(a, b))
}

fn field(a: &Field, b: &Field) -> bool {
    names(&a.names, &b.names)
        && both(a.ty.as_ref(), b.ty.as_ref(), match_ast)
        // Not `both`: two absent tags differ.
        && matches!((&a.tag, &b.tag), (Some(a), Some(b)) if literal(a, b))
}

fn func_type(a: &FuncType, b: &FuncType) -> bool {
    both(a.type_params.as_ref(), b.type_params.as_ref(), fields)
        && both(a.params.as_ref(), b.params.as_ref(), fields)
        && both(a.results.as_ref(), b.results.as_ref(), fields)
}

fn spec(a: &Spec, b: &Spec) -> bool {
    match (a, b) {
        (Spec::ImportSpec(a), Spec::ImportSpec(b)) => {
            both(a.name.as_ref(), b.name.as_ref(), |a, b| a.name == b.name)
                && literal(&a.path, &b.path)
        }
        (Spec::ValueSpec(a), Spec::ValueSpec(b)) => {
            names(&a.names, &b.names)
                && both(a.ty.as_ref(), b.ty.as_ref(), match_ast)
                && exprs(&a.values, &b.values)
        }
        (Spec::TypeSpec(a), Spec::TypeSpec(b)) => {
            a.name.name == b.name.name
                && both(a.type_params.as_ref(), b.type_params.as_ref(), fields)
                && match_ast(&a.ty, &b.ty)
        }
        _ => false,
    }
}

fn nodes(a: NodeRef<'_>, b: NodeRef<'_>) -> bool {
    use NodeRef as N;
    let eq = match_ast;
    match (a, b) {
        (N::Ident(a), N::Ident(b)) => a.name == b.name,
        (N::BasicLit(a), N::BasicLit(b)) => literal(a, b),
        (N::Ellipsis(a), N::Ellipsis(b)) => opt(&a.elt, &b.elt),
        (N::FuncLit(a), N::FuncLit(b)) => {
            func_type(&a.ty, &b.ty) && stmts(&a.body.list, &b.body.list)
        }
        (N::CompositeLit(a), N::CompositeLit(b)) => {
            opt(&a.ty, &b.ty) && exprs(&a.elts, &b.elts) && a.incomplete == b.incomplete
        }
        (N::SelectorExpr(a), N::SelectorExpr(b)) => eq(&a.x, &b.x) && a.sel.name == b.sel.name,
        (N::IndexExpr(a), N::IndexExpr(b)) => eq(&a.x, &b.x) && eq(&a.index, &b.index),
        (N::IndexListExpr(a), N::IndexListExpr(b)) => {
            eq(&a.x, &b.x) && exprs(&a.indices, &b.indices)
        }
        (N::SliceExpr(a), N::SliceExpr(b)) => {
            eq(&a.x, &b.x)
                && opt(&a.low, &b.low)
                && opt(&a.high, &b.high)
                && opt(&a.max, &b.max)
                && a.slice3 == b.slice3
        }
        (N::TypeAssertExpr(a), N::TypeAssertExpr(b)) => eq(&a.x, &b.x) && opt(&a.ty, &b.ty),
        (N::CallExpr(a), N::CallExpr(b)) => eq(&a.fun, &b.fun) && exprs(&a.args, &b.args),
        (N::StarExpr(a), N::StarExpr(b)) => eq(&a.x, &b.x),
        (N::UnaryExpr(a), N::UnaryExpr(b)) => a.op == b.op && eq(&a.x, &b.x),
        (N::BinaryExpr(a), N::BinaryExpr(b)) => {
            eq(&a.x, &b.x) && a.op == b.op && eq(&a.y, &b.y)
        }
        (N::KeyValueExpr(a), N::KeyValueExpr(b)) => eq(&a.key, &b.key) && eq(&a.value, &b.value),
        (N::ArrayType(a), N::ArrayType(b)) => opt(&a.len, &b.len) && eq(&a.elt, &b.elt),
        (N::StructType(a), N::StructType(b)) => {
            fields(&a.fields, &b.fields) && a.incomplete == b.incomplete
        }
        (N::FuncType(a), N::FuncType(b)) => func_type(a, b),
        (N::InterfaceType(a), N::InterfaceType(b)) => {
            fields(&a.methods, &b.methods) && a.incomplete == b.incomplete
        }
        (N::MapType(a), N::MapType(b)) => eq(&a.key, &b.key) && eq(&a.value, &b.value),
        (N::ChanType(a), N::ChanType(b)) => a.dir == b.dir && eq(&a.value, &b.value),

        (N::EmptyStmt(a), N::EmptyStmt(b)) => a.implicit == b.implicit,
        (N::SendStmt(a), N::SendStmt(b)) => eq(&a.chan_, &b.chan_) && eq(&a.value, &b.value),
        (N::IncDecStmt(a), N::IncDecStmt(b)) => eq(&a.x, &b.x) && a.tok == b.tok,
        (N::AssignStmt(a), N::AssignStmt(b)) => {
            exprs(&a.lhs, &b.lhs) && a.tok == b.tok && exprs(&a.rhs, &b.rhs)
        }
        (N::GoStmt(a), N::GoStmt(b)) => nodes(N::CallExpr(&a.call), N::CallExpr(&b.call)),
        (N::DeferStmt(a), N::DeferStmt(b)) => nodes(N::CallExpr(&a.call), N::CallExpr(&b.call)),
        (N::ReturnStmt(a), N::ReturnStmt(b)) => exprs(&a.results, &b.results),
        (N::BranchStmt(a), N::BranchStmt(b)) => {
            a.tok == b.tok && both(a.label.as_ref(), b.label.as_ref(), |a, b| a.name == b.name)
        }
        (N::IfStmt(a), N::IfStmt(b)) => {
            opt_stmt(&a.init, &b.init)
                && eq(&a.cond, &b.cond)
                && stmts(&a.body.list, &b.body.list)
                && opt_stmt(&a.else_, &b.else_)
        }
        (N::CaseClause(a), N::CaseClause(b)) => exprs(&a.list, &b.list) && stmts(&a.body, &b.body),
        (N::SwitchStmt(a), N::SwitchStmt(b)) => {
            opt_stmt(&a.init, &b.init)
                && both(a.tag.as_ref(), b.tag.as_ref(), eq)
                && stmts(&a.body.list, &b.body.list)
        }
        (N::TypeSwitchStmt(a), N::TypeSwitchStmt(b)) => {
            opt_stmt(&a.init, &b.init)
                && stmt(&a.assign, &b.assign)
                && stmts(&a.body.list, &b.body.list)
        }
        (N::CommClause(a), N::CommClause(b)) => {
            opt_stmt(&a.comm, &b.comm) && stmts(&a.body, &b.body)
        }
        (N::SelectStmt(a), N::SelectStmt(b)) => stmts(&a.body.list, &b.body.list),
        (N::ForStmt(a), N::ForStmt(b)) => {
            opt_stmt(&a.init, &b.init)
                && both(a.cond.as_ref(), b.cond.as_ref(), eq)
                && opt_stmt(&a.post, &b.post)
                && stmts(&a.body.list, &b.body.list)
        }
        (N::RangeStmt(a), N::RangeStmt(b)) => {
            both(a.key.as_ref(), b.key.as_ref(), eq)
                && both(a.value.as_ref(), b.value.as_ref(), eq)
                && a.tok == b.tok
                && eq(&a.x, &b.x)
                && stmts(&a.body.list, &b.body.list)
        }
        (N::GenDecl(a), N::GenDecl(b)) => {
            a.tok == b.tok
                && a.specs.len() == b.specs.len()
                && a.specs.iter().zip(&b.specs).all(|(a, b)| spec(a, b))
        }
        _ => false,
    }
}
