//! `shorten/format.go`: puts a line break into the nodes on lines that are
//! annotated as too long, by changing the spacing around them.

use guff::ast::{CallExpr, Decl, Expr, Field, FieldList, File, FuncType, Spec, Stmt};
use guff::token::Token;

use super::decorate::{Decorations, Space};
use super::visit::{expr_key, key, stmt_key, Key, Kind, Point};
use super::{tags, Options};

pub(super) fn format_file(file: &mut File, decorations: &mut Decorations, options: &Options) {
    let mut s = Shortener { d: decorations, options };
    for d in &mut file.decls {
        s.decl(d);
    }
}

struct Shortener<'a> {
    d: &'a mut Decorations,
    options: &'a Options,
}

impl Shortener<'_> {
    fn has(&self, key: Key) -> bool {
        self.d.is_annotated(key, Point::Start)
    }

    fn decl(&mut self, d: &mut Decl) {
        match d {
            Decl::FuncDecl(d) => {
                let annotated = self.has(key(d, Kind::Decl));
                if let Some(params) = &d.ty.params {
                    if annotated || self.fields_have(params) {
                        self.break_fields(params);
                    }
                }
                if let Some(body) = &mut d.body {
                    self.stmts(&mut body.list);
                }
            }
            Decl::GenDecl(d) => {
                let force = self.has(key(d, Kind::Decl));
                for s in &mut d.specs {
                    self.spec(s, force);
                }
            }
            Decl::BadDecl(_) => {}
        }
    }

    fn spec(&mut self, s: &mut Spec, force: bool) {
        match s {
            Spec::ValueSpec(s) => {
                let shorten = force || self.has(key(s, Kind::Spec));
                self.exprs(&mut s.values, shorten, false);
            }
            Spec::TypeSpec(s) => self.expr(&mut s.ty, false, false),
            Spec::ImportSpec(_) => {}
        }
    }

    fn stmts(&mut self, list: &mut [Stmt]) {
        for s in list {
            self.stmt(s, false);
        }
    }

    fn stmt(&mut self, s: &mut Stmt, force: bool) {
        let shorten = force || self.has(stmt_key(s));
        match s {
            Stmt::AssignStmt(s) => self.exprs(&mut s.rhs, shorten, false),
            Stmt::BlockStmt(s) => self.stmts(&mut s.list),
            Stmt::CaseClause(s) => {
                if shorten {
                    for x in &mut s.list {
                        self.d.node(expr_key(x)).after = Space::NewLine;
                        self.expr(x, false, false);
                    }
                }
                self.stmts(&mut s.body);
            }
            Stmt::CommClause(s) => self.stmts(&mut s.body),
            Stmt::DeclStmt(s) => self.decl(&mut s.decl),
            Stmt::DeferStmt(s) => self.call(&mut s.call, shorten, false),
            Stmt::GoStmt(s) => self.call(&mut s.call, shorten, false),
            Stmt::ExprStmt(s) => self.expr(&mut s.x, shorten, false),
            Stmt::ForStmt(s) => self.stmts(&mut s.body.list),
            Stmt::IfStmt(s) => {
                self.expr(&mut s.cond, shorten, false);
                self.stmts(&mut s.body.list);
                if let Some(init) = &mut s.init {
                    self.stmt(init, shorten);
                }
                if let Some(els) = &mut s.else_ {
                    self.stmt(els, shorten);
                }
            }
            Stmt::RangeStmt(s) => self.stmts(&mut s.body.list),
            Stmt::ReturnStmt(s) => self.exprs(&mut s.results, shorten, false),
            Stmt::SelectStmt(s) => self.stmts(&mut s.body.list),
            Stmt::SwitchStmt(s) => {
                self.stmts(&mut s.body.list);
                if let Some(tag) = &mut s.tag {
                    self.expr(tag, shorten, false);
                }
            }
            Stmt::TypeSwitchStmt(s) => self.stmts(&mut s.body.list),
            Stmt::BadStmt(_)
            | Stmt::EmptyStmt(_)
            | Stmt::LabeledStmt(_)
            | Stmt::SendStmt(_)
            | Stmt::IncDecStmt(_)
            | Stmt::BranchStmt(_) => {}
        }
    }

    fn exprs(&mut self, list: &mut [Expr], force: bool, chain: bool) {
        for x in list {
            self.expr(x, force, chain);
        }
    }

    fn expr(&mut self, x: &mut Expr, force: bool, chain: bool) {
        let shorten = force || self.has(expr_key(x));
        match x {
            Expr::BinaryExpr(x) => {
                if matches!(x.op, Token::LAND | Token::LOR) && shorten {
                    let y = self.d.node(expr_key(&x.y));
                    if y.before == Space::NewLine {
                        self.expr(&mut x.x, force, chain);
                    } else {
                        y.before = Space::NewLine;
                    }
                } else {
                    self.expr(&mut x.x, shorten, chain);
                    self.expr(&mut x.y, shorten, chain);
                }
            }
            Expr::CallExpr(x) => self.call(x, force, chain),
            Expr::CompositeLit(x) => {
                if shorten || x.elts.iter().any(|e| self.has_recursive(e)) {
                    for (i, e) in x.elts.iter().enumerate() {
                        let node = self.d.node(expr_key(e));
                        if i == 0 {
                            node.before = Space::NewLine;
                        }
                        node.after = Space::NewLine;
                    }
                }
                self.exprs(&mut x.elts, false, chain);
            }
            Expr::FuncLit(x) => self.stmts(&mut x.body.list),
            Expr::FuncType(x) => self.func_type(x, shorten),
            Expr::InterfaceType(x) => {
                for m in &mut x.methods.list {
                    if self.has(key(m, Kind::Field)) {
                        if let Some(ty) = &mut m.ty {
                            self.expr(ty, true, chain);
                        }
                    }
                }
            }
            Expr::KeyValueExpr(x) => self.expr(&mut x.value, shorten, chain),
            Expr::SelectorExpr(x) => self.expr(&mut x.x, shorten, chain),
            Expr::StructType(x) => {
                if self.options.reformat_tags {
                    tags::format(&mut x.fields, self.d);
                }
            }
            Expr::UnaryExpr(x) => self.expr(&mut x.x, shorten, chain),
            Expr::BadExpr(_)
            | Expr::Ident(_)
            | Expr::Ellipsis(_)
            | Expr::BasicLit(_)
            | Expr::ParenExpr(_)
            | Expr::IndexExpr(_)
            | Expr::IndexListExpr(_)
            | Expr::SliceExpr(_)
            | Expr::TypeAssertExpr(_)
            | Expr::StarExpr(_)
            | Expr::ArrayType(_)
            | Expr::MapType(_)
            | Expr::ChanType(_) => {}
        }
    }

    fn func_type(&mut self, x: &FuncType, shorten: bool) {
        if let (true, Some(params)) = (shorten, &x.params) {
            self.break_fields(params);
        }
    }

    fn call(&mut self, x: &mut CallExpr, force: bool, chain: bool) {
        let this = key(x, Kind::Expr);
        let shorten = force || self.has(this);
        let break_args = shorten || self.call_has(x);
        let split_dots = break_args
            && self.options.chain_split_dots
            && matches!(*x.fun, Expr::SelectorExpr(_))
            && (chain || chain_length(x) > 1);
        if split_dots {
            self.d.node(this).after = Space::NewLine;
            self.exprs(&mut x.args, false, true);
            self.expr(&mut x.fun, shorten, true);
        } else {
            for (i, arg) in x.args.iter_mut().enumerate() {
                if break_args {
                    self.break_item(expr_key(arg), i);
                }
                self.expr(arg, false, chain);
            }
            self.expr(&mut x.fun, shorten, chain);
        }
    }

    fn break_fields(&mut self, l: &FieldList) {
        for (i, f) in l.list.iter().enumerate() {
            self.break_item(key(f, Kind::Field), i);
        }
    }

    /// `formatList`: every item on a line of its own.
    fn break_item(&mut self, item: Key, index: usize) {
        let node = self.d.node(item);
        node.before = if index == 0 { Space::NewLine } else { Space::None };
        node.after = Space::NewLine;
    }

    // annotation.HasRecursive, by type.

    fn has_recursive(&self, x: &Expr) -> bool {
        self.has(expr_key(x))
            || match x {
                Expr::SelectorExpr(s) => {
                    self.has(key(&s.sel, Kind::Ident)) || self.has(expr_key(&s.x))
                }
                Expr::CallExpr(c) => self.call_has(c),
                Expr::InterfaceType(t) => self.fields_have(&t.methods),
                Expr::CompositeLit(c) => c.elts.iter().any(|e| self.has_recursive(e)),
                _ => false,
            }
    }

    fn call_has(&self, x: &CallExpr) -> bool {
        self.has_recursive(&x.fun) || x.args.iter().any(|a| self.has(expr_key(a)))
    }

    fn fields_have(&self, l: &FieldList) -> bool {
        self.has(key(l, Kind::FieldList)) || l.list.iter().any(|f| self.field_has(f))
    }

    fn field_has(&self, f: &Field) -> bool {
        let this = key(f, Kind::Field);
        self.has(this)
            || self.d.is_annotated(this, Point::End)
            || f.ty.as_ref().is_some_and(|t| self.has_recursive(t))
    }
}

/// How many calls follow each other in `a.b().c().d()`.
fn chain_length(x: &CallExpr) -> usize {
    let mut calls = 1;
    let mut current = x;
    while let Expr::SelectorExpr(s) = &*current.fun {
        let Expr::CallExpr(c) = &*s.x else { break };
        current = c;
        calls += 1;
    }
    calls
}
