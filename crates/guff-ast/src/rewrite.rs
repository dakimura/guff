// Port of Go's cmd/gofmt/rewrite.go — the `-r` flag.
//
// Original: Copyright 2009 The Go Authors. All rights reserved.
// Use of this source code is governed by a BSD-style license.
//
//! `gofmt -r 'pattern -> replacement'`, and therefore golangci-lint's
//! `formatters.settings.gofmt.rewrite-rules`.
//!
//! Upstream is written with `reflect`: it visits every field of every node, so
//! a rule reaches type positions, names and import paths as much as
//! expressions. Here the three generic pieces are:
//!
//! - *match* compares two [`NodeRef`]s: their own data ([`same_header`]) and
//!   then their children pairwise, in the order [`for_each_child`] lists them;
//! - *apply* and *subst* share one mutable traversal, [`Mutator`], which visits
//!   nodes in the order [`crate::walk::inspect`] does.
//!
//! # Slots
//!
//! Go stores most expressions in an `ast.Expr` interface field, which any
//! expression may replace. A few fields have a concrete pointer type instead —
//! a name (`*ast.Ident`), a tag or import path (`*ast.BasicLit`), the call of a
//! `go`/`defer` statement and a function's `*ast.FuncType` — and upstream's
//! `set` silently drops a replacement of another type. The traversal therefore
//! has one method per slot type.
//!
//! # Comments
//!
//! Upstream builds an `ast.CommentMap` first and keeps the comments whose node
//! is still in the tree afterwards. A match is replaced by a copy, wildcards
//! included, so every node under a replaced expression is gone, and only those
//! are. Nodes are identified by their place in the original traversal.

use std::ops::Range;
use std::sync::Arc;

use unicode_general_category::{get_general_category, GeneralCategory};

use crate::ast::*;
use crate::commentmap::{associate, node_list, node_pos};
use crate::position::FileSet;
use crate::walk::{expr_ref, for_each_child, inspect, NodeKind, NodeRef};
use crate::Pos;

/// One parsed `pattern -> replacement` rule.
#[derive(Debug, Clone)]
pub struct Rule {
    pattern: Expr,
    replacement: Expr,
}

impl Rule {
    /// Parse a rule. The error text is the one golangci-lint's fork of gofmt
    /// returns, including its trailing newline.
    pub fn parse(pattern: &str, replacement: &str) -> Result<Rule, String> {
        Ok(Rule {
            pattern: parse_expression(pattern, "pattern")?,
            replacement: parse_expression(replacement, "replacement")?,
        })
    }
}

fn parse_expression(s: &str, what: &str) -> Result<Expr, String> {
    crate::parser_interface::parse_expr(s)
        .map_err(|e| format!("parsing {what} {} at {e}\n", guff_gostd::strconv::quote(s)))
}

/// `rewriteFile`: apply one rule to the whole file.
///
/// Fails when a wildcard stands for something that cannot go where the
/// replacement puts it (`f(a) -> x.a` on `f(g())`). Upstream panics there.
pub fn rewrite_file(fset: &Arc<FileSet>, rule: &Rule, file: &mut File) -> Result<(), String> {
    let pattern = expr_ref(&rule.pattern);
    let nodes = node_list(NodeRef::File(file));
    // Most files have no match. Rewriting starts at the innermost match, so if
    // nothing in the original tree matches, nothing ever will.
    let mut binds = Vec::new();
    if !nodes.iter().any(|&n| {
        binds.clear();
        matches(Some(&mut binds), pattern, n)
    }) {
        return Ok(());
    }
    drop(binds);
    let owners = associate(fset, &nodes, &file.comments);
    let count = nodes.len();
    drop(nodes);

    let mut r = Rewriter {
        rule,
        next: 0,
        replaced: Vec::new(),
        error: None,
    };
    r.file(file);
    if let Some(e) = r.error {
        return Err(e);
    }
    debug_assert_eq!(r.next, count, "Mutator and walk::inspect disagree");

    // Recreate the comments list, in source order.
    let mut gone = vec![false; count];
    for range in r.replaced {
        gone[range].fill(true);
    }
    let mut old: Vec<Option<CommentGroup>> =
        std::mem::take(&mut file.comments).into_iter().map(Some).collect();
    file.comments = owners
        .into_iter()
        .filter(|(node, _)| !gone[*node])
        .filter_map(|(_, comment)| old[comment].take())
        .collect();
    if file.comments.is_empty() {
        // Upstream's list is now empty but not nil, which tells the printer
        // not to fall back on the `Doc` and `Comment` fields of the nodes. Here
        // the printer takes an empty list for nil; an empty group says the same
        // thing and prints nothing.
        file.comments.push(CommentGroup::default());
    }
    file.rebuild_imports();
    Ok(())
}

/// The printer's `f.Type.(*ast.FuncType)` on a named interface method. A rule
/// that puts another type there (`func() error -> Callback` on
/// `interface{ Close() error }`) makes upstream panic while printing; printing
/// the name alone would turn the method into an embedded type.
pub fn check_methods(file: &File) -> Result<(), String> {
    let mut bad = None;
    inspect(NodeRef::File(file), |n| {
        if let Some(NodeRef::InterfaceType(it)) = n {
            for f in it.methods.list.iter().filter(|f| !f.names.is_empty()) {
                if let Some(ty) = f.ty.as_ref().filter(|t| !matches!(t, Expr::FuncType(_))) {
                    bad.get_or_insert(expr_ref(ty).kind_name());
                }
            }
        }
        bad.is_none()
    });
    match bad {
        Some(kind) => Err(format!(
            "interface conversion: ast.Expr is *ast.{kind}, not *ast.FuncType"
        )),
        None => Ok(()),
    }
}

/// `isWildcard`: a single lower-case letter, in the sense of
/// `unicode.IsLower` (category Ll; `char::is_lowercase` has more).
fn is_wildcard(name: &str) -> bool {
    let mut chars = name.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return false;
    };
    c.is_ascii_lowercase()
        || (!c.is_ascii() && get_general_category(c) == GeneralCategory::LowercaseLetter)
}

// ============================================================
// match
// ============================================================

type Bindings<'p, 'v> = Vec<(&'p str, NodeRef<'v>)>;

fn is_expr(n: NodeRef<'_>) -> bool {
    use NodeKind::*;
    matches!(
        n.kind(),
        BadExpr | Ident | BasicLit | Ellipsis | FuncLit | CompositeLit | ParenExpr | SelectorExpr
            | IndexExpr | IndexListExpr | SliceExpr | TypeAssertExpr | CallExpr | StarExpr
            | UnaryExpr | BinaryExpr | KeyValueExpr | ArrayType | StructType | FuncType
            | InterfaceType | MapType | ChanType
    )
}

/// `match`: whether `pattern` matches `val`, recording what each wildcard
/// stands for in `binds`. Without `binds` there are no wildcards and the two
/// must be equal.
pub(crate) fn matches<'p, 'v>(
    mut binds: Option<&mut Bindings<'p, 'v>>,
    pattern: NodeRef<'p>,
    val: NodeRef<'v>,
) -> bool {
    // Wildcard matches any expression. If it appears multiple times in the
    // pattern, it must match the same expression each time.
    if let (Some(m), NodeRef::Ident(id)) = (binds.as_deref_mut(), pattern) {
        if is_wildcard(&id.name) && is_expr(val) {
            if let Some((_, old)) = m.iter().find(|(name, _)| *name == id.name) {
                return matches(None, *old, val);
            }
            m.push((&id.name, val));
            return true;
        }
    }
    if !same_header(pattern, val) {
        return false;
    }
    // The headers agree on how many children there are and on which optional
    // ones are present, so the lists pair up.
    let mut children = Vec::new();
    for_each_child(pattern, |c| children.push(c));
    let mut i = 0;
    let mut ok = true;
    for_each_child(val, |c| {
        ok = ok && matches(binds.as_deref_mut(), children[i], c);
        i += 1;
    });
    ok
}

/// Everything upstream's `match` compares that is not a child node: the node
/// type, tokens and literals, list lengths, and which optional children exist.
/// Positions always match.
fn same_header(p: NodeRef<'_>, v: NodeRef<'_>) -> bool {
    use NodeRef::*;
    /// The listed optional fields are present on both sides or on neither.
    macro_rules! opt {
        ($a:ident, $b:ident: $($f:ident),*) => { true $(&& $a.$f.is_some() == $b.$f.is_some())* };
    }
    macro_rules! len {
        ($a:ident, $b:ident: $($f:ident),*) => { true $(&& $a.$f.len() == $b.$f.len())* };
    }
    match (p, v) {
        (Comment(a), Comment(b)) => a.text == b.text,
        (CommentGroup(a), CommentGroup(b)) => len!(a, b: list),
        (Field(a), Field(b)) => len!(a, b: names) && opt!(a, b: doc, ty, tag, comment),
        (FieldList(a), FieldList(b)) => len!(a, b: list),
        // For identifiers, only the names need to match.
        (Ident(a), Ident(b)) => a.name == b.name,
        (BasicLit(a), BasicLit(b)) => a.kind == b.kind && a.value == b.value,
        (Ellipsis(a), Ellipsis(b)) => opt!(a, b: elt),
        (CompositeLit(a), CompositeLit(b)) => {
            opt!(a, b: ty) && len!(a, b: elts) && a.incomplete == b.incomplete
        }
        (IndexListExpr(a), IndexListExpr(b)) => len!(a, b: indices),
        (SliceExpr(a), SliceExpr(b)) => opt!(a, b: low, high, max) && a.slice3 == b.slice3,
        (TypeAssertExpr(a), TypeAssertExpr(b)) => opt!(a, b: ty),
        // For calls, the Ellipsis fields must match since that is how f(x) and
        // f(x...) are different.
        (CallExpr(a), CallExpr(b)) => {
            a.ellipsis.is_valid() == b.ellipsis.is_valid() && len!(a, b: args)
        }
        (UnaryExpr(a), UnaryExpr(b)) => a.op == b.op,
        (BinaryExpr(a), BinaryExpr(b)) => a.op == b.op,
        (ArrayType(a), ArrayType(b)) => opt!(a, b: len),
        (StructType(a), StructType(b)) => a.incomplete == b.incomplete,
        (FuncType(a), FuncType(b)) => opt!(a, b: type_params, params, results),
        (InterfaceType(a), InterfaceType(b)) => a.incomplete == b.incomplete,
        (ChanType(a), ChanType(b)) => a.dir == b.dir,
        (EmptyStmt(a), EmptyStmt(b)) => a.implicit == b.implicit,
        (IncDecStmt(a), IncDecStmt(b)) => a.tok == b.tok,
        (AssignStmt(a), AssignStmt(b)) => a.tok == b.tok && len!(a, b: lhs, rhs),
        (ReturnStmt(a), ReturnStmt(b)) => len!(a, b: results),
        (BranchStmt(a), BranchStmt(b)) => a.tok == b.tok && opt!(a, b: label),
        (BlockStmt(a), BlockStmt(b)) => len!(a, b: list),
        (IfStmt(a), IfStmt(b)) => opt!(a, b: init, else_),
        (CaseClause(a), CaseClause(b)) => len!(a, b: list, body),
        (SwitchStmt(a), SwitchStmt(b)) => opt!(a, b: init, tag),
        (TypeSwitchStmt(a), TypeSwitchStmt(b)) => opt!(a, b: init),
        (CommClause(a), CommClause(b)) => opt!(a, b: comm) && len!(a, b: body),
        (ForStmt(a), ForStmt(b)) => opt!(a, b: init, cond, post),
        (RangeStmt(a), RangeStmt(b)) => a.tok == b.tok && opt!(a, b: key, value),
        (ImportSpec(a), ImportSpec(b)) => opt!(a, b: doc, name, comment),
        (ValueSpec(a), ValueSpec(b)) => {
            len!(a, b: names, values) && opt!(a, b: doc, ty, comment)
        }
        (TypeSpec(a), TypeSpec(b)) => opt!(a, b: doc, type_params, comment),
        (GenDecl(a), GenDecl(b)) => a.tok == b.tok && len!(a, b: specs) && opt!(a, b: doc),
        (FuncDecl(a), FuncDecl(b)) => opt!(a, b: doc, recv, body),
        // The rest have no data of their own and a fixed number of children.
        // Files and packages are never inside an expression.
        _ => p.kind() == v.kind() && !matches!(p, File(_) | Package(_)),
    }
}

// ============================================================
// The mutable traversal
// ============================================================

/// Visits every node in [`crate::walk::inspect`] order, comments excepted.
///
/// The per-node functions below call [`node`](Mutator::node) on the way into a
/// node that no rule can replace, and one of the slot methods for a node that
/// can be. A slot method decides itself whether to descend (`*_children`).
trait Mutator: Sized {
    fn node(&mut self) {}
    /// A position held by the node being visited.
    fn pos(&mut self, _p: &mut Pos) {}
    fn expr(&mut self, e: &mut Expr);
    fn ident(&mut self, id: &mut Ident);
    fn basic_lit(&mut self, lit: &mut BasicLit);
    fn call(&mut self, call: &mut CallExpr);
    fn func_type(&mut self, ty: &mut FuncType);

    fn exprs(&mut self, list: &mut [Expr]) {
        for e in list {
            self.expr(e);
        }
    }

    fn positions(&mut self, list: &mut [&mut Pos]) {
        for p in list {
            self.pos(p);
        }
    }

    fn ident_children(&mut self, id: &mut Ident) {
        self.pos(&mut id.name_pos);
    }

    fn basic_lit_children(&mut self, lit: &mut BasicLit) {
        self.positions(&mut [&mut lit.value_pos, &mut lit.value_end]);
    }

    fn call_children(&mut self, n: &mut CallExpr) {
        self.positions(&mut [&mut n.lparen, &mut n.ellipsis, &mut n.rparen]);
        self.expr(&mut n.fun);
        self.exprs(&mut n.args);
    }

    fn func_type_children(&mut self, n: &mut FuncType) {
        self.pos(&mut n.func);
        for fl in [&mut n.type_params, &mut n.params, &mut n.results].into_iter().flatten() {
            self.field_list(fl);
        }
    }

    fn expr_children(&mut self, e: &mut Expr) {
        match e {
            Expr::BadExpr(n) => self.positions(&mut [&mut n.from, &mut n.to]),
            Expr::Ident(n) => self.ident_children(n),
            Expr::BasicLit(n) => self.basic_lit_children(n),
            Expr::Ellipsis(n) => {
                self.pos(&mut n.ellipsis);
                if let Some(elt) = &mut n.elt {
                    self.expr(elt);
                }
            }
            Expr::FuncLit(n) => {
                self.func_type(&mut n.ty);
                self.block(&mut n.body);
            }
            Expr::CompositeLit(n) => {
                self.positions(&mut [&mut n.lbrace, &mut n.rbrace]);
                if let Some(t) = &mut n.ty {
                    self.expr(t);
                }
                self.exprs(&mut n.elts);
            }
            Expr::ParenExpr(n) => {
                self.positions(&mut [&mut n.lparen, &mut n.rparen]);
                self.expr(&mut n.x);
            }
            Expr::SelectorExpr(n) => {
                self.expr(&mut n.x);
                self.ident(&mut n.sel);
            }
            Expr::IndexExpr(n) => {
                self.positions(&mut [&mut n.lbrack, &mut n.rbrack]);
                self.expr(&mut n.x);
                self.expr(&mut n.index);
            }
            Expr::IndexListExpr(n) => {
                self.positions(&mut [&mut n.lbrack, &mut n.rbrack]);
                self.expr(&mut n.x);
                self.exprs(&mut n.indices);
            }
            Expr::SliceExpr(n) => {
                self.positions(&mut [&mut n.lbrack, &mut n.rbrack]);
                self.expr(&mut n.x);
                for x in [&mut n.low, &mut n.high, &mut n.max].into_iter().flatten() {
                    self.expr(x);
                }
            }
            Expr::TypeAssertExpr(n) => {
                self.positions(&mut [&mut n.lparen, &mut n.rparen]);
                self.expr(&mut n.x);
                if let Some(t) = &mut n.ty {
                    self.expr(t);
                }
            }
            Expr::CallExpr(n) => self.call_children(n),
            Expr::StarExpr(n) => {
                self.pos(&mut n.star);
                self.expr(&mut n.x);
            }
            Expr::UnaryExpr(n) => {
                self.pos(&mut n.op_pos);
                self.expr(&mut n.x);
            }
            Expr::BinaryExpr(n) => {
                self.pos(&mut n.op_pos);
                self.expr(&mut n.x);
                self.expr(&mut n.y);
            }
            Expr::KeyValueExpr(n) => {
                self.pos(&mut n.colon);
                self.expr(&mut n.key);
                self.expr(&mut n.value);
            }
            Expr::ArrayType(n) => {
                self.pos(&mut n.lbrack);
                if let Some(len) = &mut n.len {
                    self.expr(len);
                }
                self.expr(&mut n.elt);
            }
            Expr::StructType(n) => {
                self.pos(&mut n.struct_);
                self.field_list(&mut n.fields);
            }
            Expr::FuncType(n) => self.func_type_children(n),
            Expr::InterfaceType(n) => {
                self.pos(&mut n.interface_);
                self.field_list(&mut n.methods);
            }
            Expr::MapType(n) => {
                self.pos(&mut n.map_);
                self.expr(&mut n.key);
                self.expr(&mut n.value);
            }
            Expr::ChanType(n) => {
                self.positions(&mut [&mut n.begin, &mut n.arrow]);
                self.expr(&mut n.value);
            }
        }
    }

    fn field_list(&mut self, fl: &mut FieldList) {
        self.node();
        self.positions(&mut [&mut fl.opening, &mut fl.closing]);
        for f in &mut fl.list {
            self.node();
            for n in &mut f.names {
                self.ident(n);
            }
            if let Some(t) = &mut f.ty {
                self.expr(t);
            }
            if let Some(t) = &mut f.tag {
                self.basic_lit(t);
            }
        }
    }

    fn block(&mut self, b: &mut BlockStmt) {
        self.node();
        self.positions(&mut [&mut b.lbrace, &mut b.rbrace]);
        self.stmts(&mut b.list);
    }

    fn stmts(&mut self, list: &mut [Stmt]) {
        for s in list {
            self.stmt(s);
        }
    }

    fn opt_stmt(&mut self, s: &mut Option<Box<Stmt>>) {
        if let Some(s) = s {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &mut Stmt) {
        if let Stmt::BlockStmt(b) = s {
            return self.block(b);
        }
        self.node();
        match s {
            Stmt::BlockStmt(_) => unreachable!("handled above"),
            Stmt::BadStmt(n) => self.positions(&mut [&mut n.from, &mut n.to]),
            Stmt::EmptyStmt(n) => self.pos(&mut n.semicolon),
            Stmt::DeclStmt(n) => self.decl(&mut n.decl),
            Stmt::LabeledStmt(n) => {
                self.pos(&mut n.colon);
                self.ident(&mut n.label);
                self.stmt(&mut n.stmt);
            }
            Stmt::ExprStmt(n) => self.expr(&mut n.x),
            Stmt::SendStmt(n) => {
                self.pos(&mut n.arrow);
                self.expr(&mut n.chan_);
                self.expr(&mut n.value);
            }
            Stmt::IncDecStmt(n) => {
                self.pos(&mut n.tok_pos);
                self.expr(&mut n.x);
            }
            Stmt::AssignStmt(n) => {
                self.pos(&mut n.tok_pos);
                self.exprs(&mut n.lhs);
                self.exprs(&mut n.rhs);
            }
            Stmt::GoStmt(n) => {
                self.pos(&mut n.go_);
                self.call(&mut n.call);
            }
            Stmt::DeferStmt(n) => {
                self.pos(&mut n.defer_);
                self.call(&mut n.call);
            }
            Stmt::ReturnStmt(n) => {
                self.pos(&mut n.return_);
                self.exprs(&mut n.results);
            }
            Stmt::BranchStmt(n) => {
                self.pos(&mut n.tok_pos);
                if let Some(l) = &mut n.label {
                    self.ident(l);
                }
            }
            Stmt::IfStmt(n) => {
                self.pos(&mut n.if_);
                self.opt_stmt(&mut n.init);
                self.expr(&mut n.cond);
                self.block(&mut n.body);
                self.opt_stmt(&mut n.else_);
            }
            Stmt::CaseClause(n) => {
                self.positions(&mut [&mut n.case, &mut n.colon]);
                self.exprs(&mut n.list);
                self.stmts(&mut n.body);
            }
            Stmt::SwitchStmt(n) => {
                self.pos(&mut n.switch);
                self.opt_stmt(&mut n.init);
                if let Some(tag) = &mut n.tag {
                    self.expr(tag);
                }
                self.block(&mut n.body);
            }
            Stmt::TypeSwitchStmt(n) => {
                self.pos(&mut n.switch);
                self.opt_stmt(&mut n.init);
                self.stmt(&mut n.assign);
                self.block(&mut n.body);
            }
            Stmt::CommClause(n) => {
                self.positions(&mut [&mut n.case, &mut n.colon]);
                self.opt_stmt(&mut n.comm);
                self.stmts(&mut n.body);
            }
            Stmt::SelectStmt(n) => {
                self.pos(&mut n.select_);
                self.block(&mut n.body);
            }
            Stmt::ForStmt(n) => {
                self.pos(&mut n.for_);
                self.opt_stmt(&mut n.init);
                if let Some(cond) = &mut n.cond {
                    self.expr(cond);
                }
                self.opt_stmt(&mut n.post);
                self.block(&mut n.body);
            }
            Stmt::RangeStmt(n) => {
                self.positions(&mut [&mut n.for_, &mut n.tok_pos, &mut n.range_]);
                for x in [&mut n.key, &mut n.value].into_iter().flatten() {
                    self.expr(x);
                }
                self.expr(&mut n.x);
                self.block(&mut n.body);
            }
        }
    }

    fn decl(&mut self, d: &mut Decl) {
        self.node();
        match d {
            Decl::BadDecl(n) => self.positions(&mut [&mut n.from, &mut n.to]),
            Decl::GenDecl(n) => {
                self.positions(&mut [&mut n.tok_pos, &mut n.lparen, &mut n.rparen]);
                for s in &mut n.specs {
                    self.spec(s);
                }
            }
            Decl::FuncDecl(n) => {
                if let Some(recv) = &mut n.recv {
                    self.field_list(recv);
                }
                self.ident(&mut n.name);
                self.func_type(&mut n.ty);
                if let Some(body) = &mut n.body {
                    self.block(body);
                }
            }
        }
    }

    fn spec(&mut self, s: &mut Spec) {
        self.node();
        match s {
            Spec::ImportSpec(n) => {
                self.pos(&mut n.end_pos);
                if let Some(name) = &mut n.name {
                    self.ident(name);
                }
                self.basic_lit(&mut n.path);
            }
            Spec::ValueSpec(n) => {
                for name in &mut n.names {
                    self.ident(name);
                }
                if let Some(t) = &mut n.ty {
                    self.expr(t);
                }
                self.exprs(&mut n.values);
            }
            Spec::TypeSpec(n) => {
                self.pos(&mut n.assign);
                self.ident(&mut n.name);
                if let Some(tp) = &mut n.type_params {
                    self.field_list(tp);
                }
                self.expr(&mut n.ty);
            }
        }
    }

    fn file(&mut self, f: &mut File) {
        self.node();
        self.ident(&mut f.name);
        for d in &mut f.decls {
            self.decl(d);
        }
    }
}

// ============================================================
// apply
// ============================================================

struct Rewriter<'r> {
    rule: &'r Rule,
    /// Index of the next node in the original traversal.
    next: usize,
    /// Original nodes that are no longer in the tree.
    replaced: Vec<Range<usize>>,
    error: Option<String>,
}

impl Rewriter<'_> {
    /// `rewriteVal` after its `apply`: what `val` becomes, if it matches.
    fn replacement(&mut self, val: NodeRef<'_>) -> Option<Expr> {
        if self.error.is_some() {
            return None;
        }
        let mut binds = Vec::new();
        if !matches(Some(&mut binds), expr_ref(&self.rule.pattern), val) {
            return None;
        }
        match subst(&self.rule.replacement, &binds, node_pos(val)) {
            Ok(e) => Some(e),
            Err(e) => {
                self.error = Some(e);
                None
            }
        }
    }
}

/// A slot of a concrete type: visit the children, then keep the replacement
/// only if it has the slot's type.
macro_rules! concrete_slot {
    ($method:ident, $children:ident, $ty:ident, $pat:pat => $val:expr) => {
        fn $method(&mut self, n: &mut $ty) {
            let start = self.next;
            self.next += 1;
            self.$children(n);
            if let Some($pat) = self.replacement(NodeRef::$ty(n)) {
                *n = $val;
                self.replaced.push(start..self.next);
            }
        }
    };
}

/// Calls `f` on every expression slot below and at `expr`, children first:
/// the `post` half of `astutil.Apply` for a callback that only looks at, and
/// only replaces, expressions. What `f` puts in a slot is not visited again.
pub fn apply_post_expr(expr: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
    PostExpr(f).expr(expr);
}

struct PostExpr<'f>(&'f mut dyn FnMut(&mut Expr));

impl Mutator for PostExpr<'_> {
    fn expr(&mut self, e: &mut Expr) {
        self.expr_children(e);
        (self.0)(e);
    }

    fn ident(&mut self, _: &mut Ident) {}
    fn basic_lit(&mut self, _: &mut BasicLit) {}

    fn call(&mut self, call: &mut CallExpr) {
        self.call_children(call);
    }

    fn func_type(&mut self, ty: &mut FuncType) {
        self.func_type_children(ty);
    }
}

impl Mutator for Rewriter<'_> {
    fn node(&mut self) {
        self.next += 1;
    }

    fn expr(&mut self, e: &mut Expr) {
        let start = self.next;
        self.next += 1;
        self.expr_children(e);
        // Upstream runs the match on the node and then once more on the
        // interface value that holds it. A pattern has a node type, so only a
        // pattern that is nothing but a wildcard matches the second time.
        let bare = matches!(&self.rule.pattern, Expr::Ident(id) if is_wildcard(&id.name));
        for _ in 0..1 + usize::from(bare) {
            let Some(new) = self.replacement(expr_ref(e)) else {
                return;
            };
            *e = new;
            self.replaced.push(start..self.next);
        }
    }

    concrete_slot!(ident, ident_children, Ident, Expr::Ident(x) => x);
    concrete_slot!(basic_lit, basic_lit_children, BasicLit, Expr::BasicLit(x) => x);
    concrete_slot!(call, call_children, CallExpr, Expr::CallExpr(x) => x);
    concrete_slot!(func_type, func_type_children, FuncType, Expr::FuncType(x) => *x);
}

// ============================================================
// subst
// ============================================================

/// `subst`: a copy of `replacement` with the bound expressions in place of
/// wildcards, and `pos` as the position of every token that has one.
fn subst(replacement: &Expr, binds: &Bindings<'_, '_>, pos: Pos) -> Result<Expr, String> {
    let mut out = replacement.clone();
    let mut s = Subst {
        binds,
        pos,
        error: None,
    };
    s.expr(&mut out);
    match s.error {
        Some(e) => Err(e),
        None => Ok(out),
    }
}

struct Subst<'m, 'p, 'v> {
    binds: &'m Bindings<'p, 'v>,
    pos: Pos,
    error: Option<String>,
}

impl<'v> Subst<'_, '_, 'v> {
    fn bound(&self, name: &str) -> Option<NodeRef<'v>> {
        if !is_wildcard(name) {
            return None;
        }
        self.binds.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
    }
}

impl Mutator for Subst<'_, '_, '_> {
    fn pos(&mut self, p: &mut Pos) {
        // Use the new position only if the old one was valid in the first place.
        if p.is_valid() {
            *p = self.pos;
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        if let Expr::Ident(id) = e {
            if let Some(val) = self.bound(&id.name) {
                *e = to_expr(val);
                return;
            }
        }
        self.expr_children(e);
    }

    fn ident(&mut self, id: &mut Ident) {
        match self.bound(&id.name) {
            Some(NodeRef::Ident(val)) => *id = val.clone(),
            Some(other) => {
                self.error.get_or_insert_with(|| {
                    format!(
                        "reflect.Set: value of type *ast.{} is not assignable to type *ast.Ident",
                        other.kind_name()
                    )
                });
            }
            None => self.ident_children(id),
        }
    }

    fn basic_lit(&mut self, lit: &mut BasicLit) {
        self.basic_lit_children(lit);
    }

    fn call(&mut self, call: &mut CallExpr) {
        self.call_children(call);
    }

    fn func_type(&mut self, ty: &mut FuncType) {
        self.func_type_children(ty);
    }
}

/// A copy of an expression node as an [`Expr`]. Wildcards bind nothing else.
fn to_expr(n: NodeRef<'_>) -> Expr {
    macro_rules! copy {
        ($($v:ident),*; $($boxed:ident),*) => {
            match n {
                $(NodeRef::$v(x) => Expr::$v(x.clone()),)*
                $(NodeRef::$boxed(x) => Expr::$boxed(Box::new(x.clone())),)*
                _ => unreachable!("a wildcard is bound to a {}", n.kind_name()),
            }
        };
    }
    copy!(
        BadExpr, Ident, BasicLit, Ellipsis, CompositeLit, ParenExpr, SelectorExpr, IndexExpr,
        IndexListExpr, SliceExpr, TypeAssertExpr, CallExpr, StarExpr, UnaryExpr, BinaryExpr,
        KeyValueExpr, ArrayType, StructType, InterfaceType, MapType, ChanType;
        FuncLit, FuncType
    )
}
