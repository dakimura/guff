//! The order in which `github.com/dave/dst`'s decorator and restorer go
//! through a file, node by node and token by token.
//!
//! Upstream generates the two from one table (`addNodeFragments` and
//! `restoreNode`), and here they are one walk: the decorator reads the
//! positions, the restorer assigns new ones.

use guff::ast::{
    BasicLit, BlockStmt, CallExpr, ChanDir, CommentGroup, Decl, Expr, Field, FieldList, File,
    FuncType, Ident, Spec, Stmt,
};
use guff::{Pos, NO_POS};

/// What a node is, as far as the walk's users care. Together with its address
/// this identifies a node: one may start where the node that holds it does, but
/// never with the same kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    File,
    Decl,
    Import,
    Spec,
    Field,
    FieldList,
    Block,
    Labeled,
    Clause,
    Stmt,
    FuncType,
    Ident,
    Expr,
}

pub(super) type Key = (usize, Kind);

pub(super) fn key<T>(node: &T, kind: Kind) -> Key {
    (std::ptr::from_ref(node) as usize, kind)
}

/// The points of a node that comments attach to. Upstream names each after the
/// token or child before it; no node has two of a name, so the inner ones only
/// need to be told apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Point {
    Start,
    End,
    Inner(u8),
}

/// A node as the walk opened it.
pub(super) type Id = usize;

pub(super) trait Visitor {
    /// Before the node: its spacing and its `Start` point. `pos` is `Pos()`.
    fn open(&mut self, key: Key, pos: Pos) -> Id;
    /// The next inner point.
    fn point(&mut self, id: Id, n: u8);
    /// A token of `len` bytes whose position the AST has.
    fn token(&mut self, pos: &mut Pos, len: usize);
    /// A token of `len` bytes whose position it has not.
    fn hidden(&mut self, len: usize);
    /// The text of an identifier or a literal.
    fn text(&mut self, id: Id, pos: &mut Pos, text: &mut String);
    /// The `End` point and the spacing after the node. `comment` is the line
    /// comment, of the nodes that have a field for one.
    fn close(&mut self, id: Id, comment: Option<&mut Option<CommentGroup>>);
    /// After the declarations: upstream's decorator goes through `File.Imports`
    /// as well, and so visits the import specs twice.
    fn imports(&mut self) {}
}

/// Gives the inner points of one node their numbers.
struct Node<'v, V: Visitor> {
    v: &'v mut V,
    id: Id,
    points: u8,
}

impl<'v, V: Visitor> Node<'v, V> {
    fn open(v: &'v mut V, key: Key, pos: Pos) -> Self {
        let id = v.open(key, pos);
        Node { v, id, points: 0 }
    }

    /// Skipped points keep their numbers.
    fn point_if(&mut self, present: bool) {
        if present {
            self.v.point(self.id, self.points);
        }
        self.points += 1;
    }

    fn point(&mut self) {
        self.point_if(true);
    }

    fn token(&mut self, pos: &mut Pos, len: usize) {
        self.v.token(pos, len);
    }

    fn hidden(&mut self, len: usize) {
        self.v.hidden(len);
    }

    fn expr(&mut self, x: &mut Expr) {
        expr(self.v, x);
    }

    fn exprs(&mut self, list: &mut [Expr]) {
        for x in list {
            expr(self.v, x);
        }
    }

    fn stmts(&mut self, list: &mut [Stmt]) {
        for s in list {
            stmt(self.v, s);
        }
    }

    fn close(self) {
        self.v.close(self.id, None);
    }

    fn close_with(self, comment: &mut Option<CommentGroup>) {
        self.v.close(self.id, Some(comment));
    }
}

pub(super) fn file<V: Visitor>(v: &mut V, f: &mut File) {
    f.doc = None;
    f.file_start = NO_POS;
    f.file_end = NO_POS;
    let mut n = Node::open(v, key(f, Kind::File), f.package);
    n.token(&mut f.package, "package".len());
    n.point();
    ident(n.v, &mut f.name);
    n.point();
    for d in &mut f.decls {
        decl(n.v, d);
    }
    n.v.imports();
}

fn decl<V: Visitor>(v: &mut V, d: &mut Decl) {
    let pos = d.pos();
    match d {
        Decl::BadDecl(_) => unreachable!("a file with syntax errors is not decorated"),
        Decl::GenDecl(d) => {
            d.doc = None;
            let mut n = Node::open(v, key(d, Kind::Decl), pos);
            let tok = d.tok.map_or(0, |t| t.as_str().len());
            n.token(&mut d.tok_pos, tok);
            n.point();
            let lparen = d.lparen.is_valid();
            if lparen {
                n.token(&mut d.lparen, 1);
            }
            n.point_if(lparen);
            for s in &mut d.specs {
                spec(n.v, s);
            }
            if d.rparen.is_valid() {
                n.token(&mut d.rparen, 1);
            }
            n.close();
        }
        Decl::FuncDecl(d) => {
            d.doc = None;
            let mut n = Node::open(v, key(d, Kind::Decl), pos);
            n.token(&mut d.ty.func, "func".len());
            n.point();
            if let Some(recv) = &mut d.recv {
                field_list(n.v, recv);
            }
            n.point_if(d.recv.is_some());
            ident(n.v, &mut d.name);
            n.point();
            if let Some(l) = &mut d.ty.type_params {
                field_list(n.v, l);
            }
            n.point_if(d.ty.type_params.is_some());
            if let Some(l) = &mut d.ty.params {
                field_list(n.v, l);
            }
            n.point();
            if let Some(l) = &mut d.ty.results {
                field_list(n.v, l);
            }
            n.point_if(d.ty.results.is_some());
            if let Some(b) = &mut d.body {
                block(n.v, b);
            }
            n.close();
        }
    }
}

fn spec<V: Visitor>(v: &mut V, s: &mut Spec) {
    let pos = s.pos();
    match s {
        Spec::ImportSpec(s) => {
            s.doc = None;
            s.end_pos = NO_POS;
            let mut n = Node::open(v, key(s, Kind::Import), pos);
            if let Some(name) = &mut s.name {
                ident(n.v, name);
            }
            n.point_if(s.name.is_some());
            basic_lit(n.v, &mut s.path);
            n.close_with(&mut s.comment);
        }
        Spec::ValueSpec(s) => {
            s.doc = None;
            let mut n = Node::open(v, key(s, Kind::Spec), pos);
            for name in &mut s.names {
                ident(n.v, name);
            }
            if let Some(ty) = &mut s.ty {
                n.expr(ty);
            }
            let assign = !s.values.is_empty();
            if assign {
                n.hidden(1);
            }
            n.point_if(assign);
            n.exprs(&mut s.values);
            n.close_with(&mut s.comment);
        }
        Spec::TypeSpec(s) => {
            s.doc = None;
            let mut n = Node::open(v, key(s, Kind::Spec), pos);
            ident(n.v, &mut s.name);
            if s.assign.is_valid() {
                n.token(&mut s.assign, 1);
            }
            n.point();
            if let Some(l) = &mut s.type_params {
                field_list(n.v, l);
            }
            n.point_if(s.type_params.is_some());
            n.expr(&mut s.ty);
            n.close_with(&mut s.comment);
        }
    }
}

fn field_list<V: Visitor>(v: &mut V, l: &mut FieldList) {
    let mut n = Node::open(v, key(l, Kind::FieldList), l.pos());
    if l.opening.is_valid() {
        n.token(&mut l.opening, 1);
    }
    n.point();
    for f in &mut l.list {
        field(n.v, f);
    }
    if l.closing.is_valid() {
        n.token(&mut l.closing, 1);
    }
    n.close();
}

fn field<V: Visitor>(v: &mut V, f: &mut Field) {
    f.doc = None;
    let mut n = Node::open(v, key(f, Kind::Field), f.pos());
    for name in &mut f.names {
        ident(n.v, name);
    }
    if let Some(ty) = &mut f.ty {
        n.expr(ty);
    }
    n.point_if(f.tag.is_some());
    if let Some(tag) = &mut f.tag {
        basic_lit(n.v, tag);
    }
    n.close_with(&mut f.comment);
}

fn ident<V: Visitor>(v: &mut V, x: &mut Ident) {
    let mut n = Node::open(v, key(x, Kind::Ident), x.name_pos);
    n.point();
    n.v.text(n.id, &mut x.name_pos, &mut x.name);
    n.close();
}

fn basic_lit<V: Visitor>(v: &mut V, x: &mut BasicLit) {
    x.value_end = NO_POS;
    let n = Node::open(v, key(x, Kind::Expr), x.value_pos);
    n.v.text(n.id, &mut x.value_pos, &mut x.value);
    n.close();
}

fn call<V: Visitor>(v: &mut V, x: &mut CallExpr) {
    let mut n = Node::open(v, key(x, Kind::Expr), x.fun.pos());
    n.expr(&mut x.fun);
    n.point();
    n.token(&mut x.lparen, 1);
    n.point();
    n.exprs(&mut x.args);
    let ellipsis = x.ellipsis.is_valid();
    if ellipsis {
        n.token(&mut x.ellipsis, "...".len());
    }
    n.point_if(ellipsis);
    n.token(&mut x.rparen, 1);
    n.close();
}

fn func_type<V: Visitor>(v: &mut V, x: &mut FuncType) {
    let mut n = Node::open(v, key(x, Kind::FuncType), x.pos());
    let func = x.func.is_valid();
    if func {
        n.token(&mut x.func, "func".len());
    }
    n.point_if(func);
    if let Some(l) = &mut x.type_params {
        field_list(n.v, l);
    }
    n.point_if(x.type_params.is_some());
    if let Some(l) = &mut x.params {
        field_list(n.v, l);
    }
    n.point_if(x.results.is_some());
    if let Some(l) = &mut x.results {
        field_list(n.v, l);
    }
    n.close();
}

fn block<V: Visitor>(v: &mut V, b: &mut BlockStmt) {
    let mut n = Node::open(v, key(b, Kind::Block), b.lbrace);
    n.token(&mut b.lbrace, 1);
    n.point();
    n.stmts(&mut b.list);
    n.token(&mut b.rbrace, 1);
    n.close();
}

pub(super) fn expr_key(x: &Expr) -> Key {
    match x {
        Expr::BadExpr(x) => key(x, Kind::Expr),
        Expr::Ident(x) => key(x, Kind::Ident),
        Expr::Ellipsis(x) => key(x, Kind::Expr),
        Expr::BasicLit(x) => key(x, Kind::Expr),
        Expr::FuncLit(x) => key(&**x, Kind::Expr),
        Expr::CompositeLit(x) => key(x, Kind::Expr),
        Expr::ParenExpr(x) => key(x, Kind::Expr),
        Expr::SelectorExpr(x) => key(x, Kind::Expr),
        Expr::IndexExpr(x) => key(x, Kind::Expr),
        Expr::IndexListExpr(x) => key(x, Kind::Expr),
        Expr::SliceExpr(x) => key(x, Kind::Expr),
        Expr::TypeAssertExpr(x) => key(x, Kind::Expr),
        Expr::CallExpr(x) => key(x, Kind::Expr),
        Expr::StarExpr(x) => key(x, Kind::Expr),
        Expr::UnaryExpr(x) => key(x, Kind::Expr),
        Expr::BinaryExpr(x) => key(x, Kind::Expr),
        Expr::KeyValueExpr(x) => key(x, Kind::Expr),
        Expr::ArrayType(x) => key(x, Kind::Expr),
        Expr::StructType(x) => key(x, Kind::Expr),
        Expr::FuncType(x) => key(&**x, Kind::FuncType),
        Expr::InterfaceType(x) => key(x, Kind::Expr),
        Expr::MapType(x) => key(x, Kind::Expr),
        Expr::ChanType(x) => key(x, Kind::Expr),
    }
}

fn expr<V: Visitor>(v: &mut V, x: &mut Expr) {
    match x {
        Expr::Ident(x) => return ident(v, x),
        Expr::BasicLit(x) => return basic_lit(v, x),
        Expr::CallExpr(x) => return call(v, x),
        Expr::FuncType(x) => return func_type(v, x),
        _ => {}
    }
    let mut n = Node::open(v, expr_key(x), x.pos());
    match x {
        Expr::BadExpr(_) => unreachable!("a file with syntax errors is not decorated"),
        Expr::Ident(_) | Expr::BasicLit(_) | Expr::CallExpr(_) | Expr::FuncType(_) => {
            unreachable!("visited above")
        }
        Expr::Ellipsis(x) => {
            n.token(&mut x.ellipsis, "...".len());
            n.point_if(x.elt.is_some());
            if let Some(elt) = &mut x.elt {
                n.expr(elt);
            }
        }
        Expr::FuncLit(x) => {
            func_type(n.v, &mut x.ty);
            n.point();
            block(n.v, &mut x.body);
        }
        Expr::CompositeLit(x) => {
            if let Some(ty) = &mut x.ty {
                n.expr(ty);
            }
            n.point_if(x.ty.is_some());
            n.token(&mut x.lbrace, 1);
            n.point();
            n.exprs(&mut x.elts);
            n.token(&mut x.rbrace, 1);
        }
        Expr::ParenExpr(x) => {
            n.token(&mut x.lparen, 1);
            n.point();
            n.expr(&mut x.x);
            n.point();
            n.token(&mut x.rparen, 1);
        }
        Expr::SelectorExpr(x) => {
            n.expr(&mut x.x);
            n.hidden(1);
            n.point();
            ident(n.v, &mut x.sel);
        }
        Expr::IndexExpr(x) => {
            n.expr(&mut x.x);
            n.point();
            n.token(&mut x.lbrack, 1);
            n.point();
            n.expr(&mut x.index);
            n.point();
            n.token(&mut x.rbrack, 1);
        }
        Expr::IndexListExpr(x) => {
            n.expr(&mut x.x);
            n.point();
            n.token(&mut x.lbrack, 1);
            n.point();
            n.exprs(&mut x.indices);
            n.point();
            n.token(&mut x.rbrack, 1);
        }
        Expr::SliceExpr(x) => {
            n.expr(&mut x.x);
            n.point();
            n.token(&mut x.lbrack, 1);
            n.point_if(x.low.is_some());
            if let Some(low) = &mut x.low {
                n.expr(low);
            }
            n.hidden(1);
            n.point();
            if let Some(high) = &mut x.high {
                n.expr(high);
            }
            if x.slice3 {
                n.hidden(1);
            }
            n.point_if(x.high.is_some());
            if let Some(max) = &mut x.max {
                n.expr(max);
            }
            n.point_if(x.max.is_some());
            n.token(&mut x.rbrack, 1);
        }
        Expr::TypeAssertExpr(x) => {
            n.expr(&mut x.x);
            n.hidden(1);
            n.point();
            n.token(&mut x.lparen, 1);
            n.point();
            match &mut x.ty {
                Some(ty) => n.expr(ty),
                None => n.hidden("type".len()),
            }
            n.point();
            n.token(&mut x.rparen, 1);
        }
        Expr::StarExpr(x) => {
            n.token(&mut x.star, 1);
            n.point();
            n.expr(&mut x.x);
        }
        Expr::UnaryExpr(x) => {
            n.token(&mut x.op_pos, x.op.as_str().len());
            n.point();
            n.expr(&mut x.x);
        }
        Expr::BinaryExpr(x) => {
            n.expr(&mut x.x);
            n.point();
            n.token(&mut x.op_pos, x.op.as_str().len());
            n.point();
            n.expr(&mut x.y);
        }
        Expr::KeyValueExpr(x) => {
            n.expr(&mut x.key);
            n.point();
            n.token(&mut x.colon, 1);
            n.point();
            n.expr(&mut x.value);
        }
        Expr::ArrayType(x) => {
            n.token(&mut x.lbrack, 1);
            n.point();
            if let Some(len) = &mut x.len {
                n.expr(len);
            }
            n.hidden(1);
            n.point();
            n.expr(&mut x.elt);
        }
        Expr::StructType(x) => {
            n.token(&mut x.struct_, "struct".len());
            n.point();
            field_list(n.v, &mut x.fields);
        }
        Expr::InterfaceType(x) => {
            n.token(&mut x.interface_, "interface".len());
            n.point();
            field_list(n.v, &mut x.methods);
        }
        Expr::MapType(x) => {
            n.token(&mut x.map_, "map".len());
            n.hidden(1);
            n.point();
            n.expr(&mut x.key);
            n.hidden(1);
            n.point();
            n.expr(&mut x.value);
        }
        Expr::ChanType(x) => {
            let recv = x.dir == ChanDir::RECV;
            n.token(&mut x.begin, if recv { "<-".len() } else { "chan".len() });
            if recv {
                n.hidden("chan".len());
            }
            n.point();
            let send = x.dir == ChanDir::SEND;
            if send {
                n.token(&mut x.arrow, "<-".len());
            } else {
                x.arrow = NO_POS;
            }
            n.point_if(send);
            n.expr(&mut x.value);
        }
    }
    n.close();
}

pub(super) fn stmt_key(s: &Stmt) -> Key {
    match s {
        Stmt::BadStmt(s) => key(s, Kind::Stmt),
        Stmt::DeclStmt(s) => key(&**s, Kind::Stmt),
        Stmt::EmptyStmt(s) => key(s, Kind::Stmt),
        Stmt::LabeledStmt(s) => key(s, Kind::Labeled),
        Stmt::ExprStmt(s) => key(s, Kind::Stmt),
        Stmt::SendStmt(s) => key(s, Kind::Stmt),
        Stmt::IncDecStmt(s) => key(s, Kind::Stmt),
        Stmt::AssignStmt(s) => key(s, Kind::Stmt),
        Stmt::GoStmt(s) => key(s, Kind::Stmt),
        Stmt::DeferStmt(s) => key(s, Kind::Stmt),
        Stmt::ReturnStmt(s) => key(s, Kind::Stmt),
        Stmt::BranchStmt(s) => key(s, Kind::Stmt),
        Stmt::BlockStmt(s) => key(s, Kind::Block),
        Stmt::IfStmt(s) => key(s, Kind::Stmt),
        Stmt::CaseClause(s) => key(s, Kind::Clause),
        Stmt::SwitchStmt(s) => key(s, Kind::Stmt),
        Stmt::TypeSwitchStmt(s) => key(s, Kind::Stmt),
        Stmt::CommClause(s) => key(s, Kind::Clause),
        Stmt::SelectStmt(s) => key(s, Kind::Stmt),
        Stmt::ForStmt(s) => key(s, Kind::Stmt),
        Stmt::RangeStmt(s) => key(&**s, Kind::Stmt),
    }
}

fn stmt<V: Visitor>(v: &mut V, s: &mut Stmt) {
    if let Stmt::BlockStmt(b) = s {
        return block(v, b);
    }
    let mut n = Node::open(v, stmt_key(s), s.pos());
    match s {
        Stmt::BadStmt(_) => unreachable!("a file with syntax errors is not decorated"),
        Stmt::BlockStmt(_) => unreachable!("visited above"),
        Stmt::DeclStmt(s) => decl(n.v, &mut s.decl),
        Stmt::EmptyStmt(s) => {
            if s.implicit {
                s.semicolon = NO_POS;
            } else {
                // Upstream takes the length of an arrow here.
                n.token(&mut s.semicolon, 2);
            }
        }
        Stmt::LabeledStmt(s) => {
            ident(n.v, &mut s.label);
            n.point();
            n.token(&mut s.colon, 1);
            n.point();
            stmt(n.v, &mut s.stmt);
        }
        Stmt::ExprStmt(s) => n.expr(&mut s.x),
        Stmt::SendStmt(s) => {
            n.expr(&mut s.chan_);
            n.point();
            n.token(&mut s.arrow, "<-".len());
            n.point();
            n.expr(&mut s.value);
        }
        Stmt::IncDecStmt(s) => {
            n.expr(&mut s.x);
            n.point();
            n.token(&mut s.tok_pos, s.tok.as_str().len());
        }
        Stmt::AssignStmt(s) => {
            n.exprs(&mut s.lhs);
            n.token(&mut s.tok_pos, s.tok.map_or(0, |t| t.as_str().len()));
            n.point();
            n.exprs(&mut s.rhs);
        }
        Stmt::GoStmt(s) => {
            n.token(&mut s.go_, "go".len());
            n.point();
            call(n.v, &mut s.call);
        }
        Stmt::DeferStmt(s) => {
            n.token(&mut s.defer_, "defer".len());
            n.point();
            call(n.v, &mut s.call);
        }
        Stmt::ReturnStmt(s) => {
            n.token(&mut s.return_, "return".len());
            n.point();
            n.exprs(&mut s.results);
        }
        Stmt::BranchStmt(s) => {
            n.token(&mut s.tok_pos, s.tok.as_str().len());
            n.point_if(s.label.is_some());
            if let Some(label) = &mut s.label {
                ident(n.v, label);
            }
        }
        Stmt::IfStmt(s) => {
            n.token(&mut s.if_, "if".len());
            n.point();
            if let Some(init) = &mut s.init {
                stmt(n.v, init);
            }
            n.point_if(s.init.is_some());
            n.expr(&mut s.cond);
            n.point();
            block(n.v, &mut s.body);
            if s.else_.is_some() {
                n.hidden("else".len());
            }
            n.point_if(s.else_.is_some());
            if let Some(els) = &mut s.else_ {
                stmt(n.v, els);
            }
        }
        Stmt::CaseClause(s) => {
            let word = if s.list.is_empty() { "default" } else { "case" };
            n.token(&mut s.case, word.len());
            n.point();
            n.exprs(&mut s.list);
            n.token(&mut s.colon, 1);
            n.point();
            n.stmts(&mut s.body);
        }
        Stmt::SwitchStmt(s) => {
            n.token(&mut s.switch, "switch".len());
            n.point();
            if let Some(init) = &mut s.init {
                stmt(n.v, init);
            }
            n.point_if(s.init.is_some());
            if let Some(tag) = &mut s.tag {
                n.expr(tag);
            }
            n.point_if(s.tag.is_some());
            block(n.v, &mut s.body);
        }
        Stmt::TypeSwitchStmt(s) => {
            n.token(&mut s.switch, "switch".len());
            n.point();
            if let Some(init) = &mut s.init {
                stmt(n.v, init);
            }
            n.point_if(s.init.is_some());
            stmt(n.v, &mut s.assign);
            n.point();
            block(n.v, &mut s.body);
        }
        Stmt::CommClause(s) => {
            let word = if s.comm.is_none() { "default" } else { "case" };
            n.token(&mut s.case, word.len());
            n.point();
            if let Some(comm) = &mut s.comm {
                stmt(n.v, comm);
            }
            n.point_if(s.comm.is_some());
            n.token(&mut s.colon, 1);
            n.point();
            n.stmts(&mut s.body);
        }
        Stmt::SelectStmt(s) => {
            n.token(&mut s.select_, "select".len());
            n.point();
            block(n.v, &mut s.body);
        }
        Stmt::ForStmt(s) => {
            n.token(&mut s.for_, "for".len());
            n.point();
            if let Some(init) = &mut s.init {
                stmt(n.v, init);
                n.hidden(1);
            }
            n.point_if(s.init.is_some());
            if let Some(cond) = &mut s.cond {
                n.expr(cond);
            }
            if s.post.is_some() {
                n.hidden(1);
            }
            n.point_if(s.cond.is_some());
            if let Some(post) = &mut s.post {
                stmt(n.v, post);
            }
            n.point_if(s.post.is_some());
            block(n.v, &mut s.body);
        }
        Stmt::RangeStmt(s) => {
            n.token(&mut s.for_, "for".len());
            n.point_if(s.key.is_some());
            if let Some(key) = &mut s.key {
                n.expr(key);
            }
            if s.value.is_some() {
                n.hidden(1);
            }
            n.point_if(s.key.is_some());
            if let Some(value) = &mut s.value {
                n.expr(value);
            }
            n.point_if(s.value.is_some());
            if let Some(tok) = s.tok {
                n.token(&mut s.tok_pos, tok.as_str().len());
            }
            s.range_ = NO_POS;
            n.hidden("range".len());
            n.point();
            n.expr(&mut s.x);
            n.point();
            block(n.v, &mut s.body);
        }
    }
    n.close();
}
