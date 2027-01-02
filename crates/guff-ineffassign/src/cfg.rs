//! CFG builder for ineffectual-assignment detection.
//!
//! Port of `github.com/gordonklaus/ineffassign` v0.2.0, `pkg/ineffassign`.
//!
//! Upstream is an `ast.Visitor`: every node it has no case for is walked with
//! `ast.Walk`'s default, and it keys its variable table on `*ast.Object`, which
//! go/parser fills in from lexical scopes. Both are kept as they are here. The
//! walk falls through to [`for_each_child`], so an identifier in a composite
//! literal's type or a type argument is a use like any other, and variables are
//! the parser's [`Object`]s rather than go/types', which differ:
//!
//! * the `x` of `switch x := v.(type)` is one object, not one per clause;
//! * a composite-literal key `T{v: x}` binds to a local `v` when there is one
//!   (go/parser cannot tell a field name from a map key, go.dev/issue/45160);
//! * a name declared in another file, dot-imported or predeclared has none, and
//!   is not tracked at all.

use rustc_hash::FxHashMap as HashMap;
use std::sync::Arc;

use guff::ast::{BranchStmt, Expr, FieldList, File, FuncType, Ident, Spec, Stmt};
use guff::scope::{ObjDecl, Object};
use guff::token::Token;
use guff::walk::{decl_ref, expr_ref, for_each_child, stmt_ref, NodeRef};

/// Identity of a parser object (upstream's `*ast.Object`). The file's
/// identifiers keep the `Arc`s alive for as long as the analysis runs.
type ObjKey = *const Object;

fn obj_key(id: &Ident) -> Option<ObjKey> {
    id.obj.lock().unwrap().as_ref().map(Arc::as_ptr)
}

/// The ineffectual assignments of one file, in source order.
///
/// `file` must have been parsed with object resolution
/// (`AST_OBJECT_RESOLUTION_ANALYZERS` in guff-lint).
pub fn analyze_file(file: &File, check_escaping_errors: bool) -> Vec<(u32, String)> {
    let mut bld = Builder {
        check_escaping_errors,
        ..Default::default()
    };
    for decl in &file.decls {
        bld.walk(decl_ref(decl));
    }
    let mut chk = Checker {
        blocks: &bld.blocks,
        vars: &bld.vars,
        seen: vec![false; bld.blocks.len()],
        used_seen: vec![0; bld.blocks.len()],
        generation: 0,
        ineff: Vec::new(),
    };
    for root in &bld.roots {
        chk.check(*root);
    }
    let mut ineff = chk.ineff;
    ineff.sort_by_key(|id| id.name_pos.0);
    ineff
        .into_iter()
        .map(|id| (id.name_pos.0 as u32, format!("ineffectual assignment to {}", id.name)))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BlockId(usize);

#[derive(Clone, Copy)]
struct BranchId(usize);

#[derive(Default)]
struct Block<'a> {
    children: Vec<BlockId>,
    ops: HashMap<ObjKey, Vec<Operation<'a>>>,
}

#[derive(Clone, Copy)]
struct Operation<'a> {
    id: &'a Ident,
    assign: bool,
}

struct Variable {
    /// Function nesting depth where the variable was first seen. Upstream
    /// keeps a counter per variable that every function increments on entry
    /// and decrements on exit; that is the current depth minus this one.
    depth: usize,
    escapes: bool,
}

/// A `break`/`continue`/`goto` target.
struct Branch {
    /// The label's object, `None` for an unlabelled statement.
    label: Option<ObjKey>,
    srcs: Vec<BlockId>,
    dst: Option<BlockId>,
}

#[derive(Default)]
struct Builder<'a> {
    roots: Vec<BlockId>,
    block: Option<BlockId>,
    blocks: Vec<Block<'a>>,
    vars: HashMap<ObjKey, Variable>,
    /// Result lists of the enclosing functions; the length is the depth.
    results: Vec<Option<&'a FieldList>>,
    defers: Vec<bool>,
    branches: Vec<Branch>,
    breaks: Vec<BranchId>,
    continues: Vec<BranchId>,
    gotos: Vec<BranchId>,
    /// The last labelled statement walked: the label, and the statement it is
    /// on ([`NodeRef::erased_ptr`]).
    label_stmt: Option<(Option<ObjKey>, *const ())>,
    /// Upstream's `check-escaping-errors` flag.
    check_escaping_errors: bool,
}

impl<'a> Builder<'a> {
    fn walk_stmt(&mut self, s: &'a Stmt) {
        self.walk(stmt_ref(s));
    }

    fn walk_expr(&mut self, e: &'a Expr) {
        self.walk(expr_ref(e));
    }

    /// `builder.Visit`, including the descent `ast.Walk` does after it.
    fn walk(&mut self, n: NodeRef<'a>) {
        match n {
            NodeRef::FuncDecl(f) => {
                if let Some(body) = &f.body {
                    self.fun(f.recv.as_ref(), &f.ty, NodeRef::BlockStmt(body));
                }
            }
            NodeRef::FuncLit(f) => self.fun(None, &f.ty, NodeRef::BlockStmt(&f.body)),
            NodeRef::IfStmt(s) => {
                if let Some(init) = &s.init {
                    self.walk_stmt(init);
                }
                self.walk_expr(&s.cond);
                let mut b0 = self.cur();
                self.new_block(&[b0]);
                self.walk(NodeRef::BlockStmt(&s.body));
                let b1 = self.cur();
                if let Some(else_) = &s.else_ {
                    self.new_block(&[b0]);
                    self.walk_stmt(else_);
                    b0 = self.cur();
                }
                self.new_block(&[b0, b1]);
            }
            NodeRef::ForStmt(s) => {
                let lbl = self.stmt_label(n);
                let brek = self.push_break(lbl);
                let continu = self.push_continue(lbl);
                if let Some(init) = &s.init {
                    self.walk_stmt(init);
                }
                let start = self.new_block(&[self.cur()]);
                if let Some(cond) = &s.cond {
                    self.walk_expr(cond);
                }
                let cond = self.cur();
                self.new_block(&[cond]);
                self.walk(NodeRef::BlockStmt(&s.body));
                let post = self.new_block(&[self.cur()]);
                self.set_destination(continu, post);
                if let Some(post) = &s.post {
                    self.walk_stmt(post);
                }
                self.add_child(self.cur(), start);
                let after = self.new_block(&[cond]);
                self.set_destination(brek, after);
                self.breaks.pop();
                self.continues.pop();
            }
            NodeRef::RangeStmt(s) => {
                let lbl = self.stmt_label(n);
                let brek = self.push_break(lbl);
                let continu = self.push_continue(lbl);
                self.walk_expr(&s.x);
                let pre = self.new_block(&[self.cur()]);
                let start = self.new_block(&[pre]);
                // Upstream walks a synthesized `key, value = <nil object>`.
                if let Some(key) = &s.key {
                    for x in std::iter::once(key).chain(&s.value) {
                        match ident(x) {
                            Some(id) => self.assign(id),
                            None => self.walk_expr(x),
                        }
                    }
                }
                self.walk(NodeRef::BlockStmt(&s.body));
                self.add_child(self.cur(), start);
                self.set_destination(continu, pre);
                let after = self.new_block(&[pre, self.cur()]);
                self.set_destination(brek, after);
                self.breaks.pop();
                self.continues.pop();
            }
            NodeRef::SwitchStmt(s) => {
                if let Some(init) = &s.init {
                    self.walk_stmt(init);
                }
                if let Some(tag) = &s.tag {
                    self.walk_expr(tag);
                }
                self.swtch(n, &s.body.list);
            }
            NodeRef::TypeSwitchStmt(s) => {
                if let Some(init) = &s.init {
                    self.walk_stmt(init);
                }
                self.walk_stmt(&s.assign);
                self.swtch(n, &s.body.list);
            }
            NodeRef::SelectStmt(s) => {
                let lbl = self.stmt_label(n);
                let brek = self.push_break(lbl);
                // Every comm's operands are evaluated before the select (for
                // `v = <-ch` only the right-hand side); each clause then walks
                // its whole comm again.
                for c in &s.body.list {
                    let Stmt::CommClause(c) = c else { continue };
                    match c.comm.as_deref() {
                        Some(Stmt::AssignStmt(a)) => self.walk_expr(&a.rhs[0]),
                        Some(comm) => self.walk_stmt(comm),
                        None => {}
                    }
                }
                let b0 = self.cur();
                let mut exits = Vec::with_capacity(s.body.list.len() + 1);
                let mut dfault = false;
                for c in &s.body.list {
                    let Stmt::CommClause(comm) = c else { continue };
                    self.new_block(&[b0]);
                    self.walk_stmt(c);
                    exits.push(self.cur());
                    dfault |= comm.comm.is_none();
                }
                if !dfault {
                    exits.push(b0);
                }
                let after = self.new_block(&exits);
                self.set_destination(brek, after);
                self.breaks.pop();
            }
            NodeRef::DeferStmt(s) => {
                self.walk_expr(&s.call.fun);
                for a in &s.call.args {
                    self.walk_expr(a);
                }
                if let Some(last) = self.defers.last_mut() {
                    *last = true;
                }
            }
            NodeRef::LabeledStmt(s) => {
                let label = obj_key(&s.label);
                let br = get_branch(&mut self.gotos, &mut self.branches, Some(&s.label));
                let dst = self.new_block(&[self.cur()]);
                self.set_destination(br, dst);
                self.label_stmt = Some((label, stmt_ref(&s.stmt).erased_ptr()));
                self.walk_stmt(&s.stmt);
            }
            NodeRef::BranchStmt(s) => {
                let stack = match s.tok {
                    Token::BREAK => &mut self.breaks,
                    Token::CONTINUE => &mut self.continues,
                    Token::GOTO => &mut self.gotos,
                    _ => return,
                };
                let br = get_branch(stack, &mut self.branches, s.label.as_ref());
                self.add_source(br, self.cur());
                self.new_block(&[]);
            }
            NodeRef::AssignStmt(s) => {
                if matches!(s.tok, Some(Token::QuoAssign | Token::RemAssign)) {
                    self.maybe_panic();
                }
                for x in &s.rhs {
                    self.walk_expr(x);
                }
                for (i, x) in s.lhs.iter().enumerate() {
                    let Some(id) = ident(x) else {
                        self.walk_expr(x);
                        continue;
                    };
                    if is_compound(s.tok) {
                        self.use_(id);
                    }
                    // An explicit initialization to zero is often shorthand for
                    // a bare declaration.
                    if s.tok == Some(Token::DEFINE)
                        && s.rhs.get(i).is_some_and(is_zero_initializer)
                    {
                        self.use_(id);
                    } else {
                        self.assign(id);
                    }
                }
            }
            NodeRef::GenDecl(g) if g.tok == Some(Token::VAR) => {
                for spec in &g.specs {
                    // The declared type is not walked: `var x [len(a)]int` does
                    // not use `a`.
                    let Spec::ValueSpec(vs) = spec else { continue };
                    for x in &vs.values {
                        self.walk_expr(x);
                    }
                    for id in &vs.names {
                        if vs.values.is_empty() {
                            self.use_(id);
                        } else {
                            self.assign(id);
                        }
                    }
                }
            }
            // Upstream's case returns nil whatever the token, so constant and
            // type declarations are not walked: `const n = len(a)` does not
            // use `a`.
            NodeRef::GenDecl(_) => {}
            NodeRef::IncDecStmt(s) => match ident(&s.x) {
                Some(id) => {
                    self.use_(id);
                    self.assign(id);
                }
                None => self.walk_expr(&s.x),
            },
            NodeRef::Ident(id) => self.use_(id),
            NodeRef::ReturnStmt(s) => {
                for x in &s.results {
                    self.walk_expr(x);
                }
                // An explicit result overwrites the named one before the
                // return reads it; a naked return only reads.
                if let Some(Some(res)) = self.results.last().copied() {
                    for id in res.list.iter().flat_map(|f| &f.names) {
                        if !s.results.is_empty() {
                            self.assign(id);
                        }
                        self.use_(id);
                    }
                }
                self.new_block(&[]);
            }

            // Operations that may panic, or that let a variable escape.
            NodeRef::SendStmt(_)
            | NodeRef::CallExpr(_)
            | NodeRef::IndexExpr(_)
            | NodeRef::StarExpr(_)
            | NodeRef::TypeAssertExpr(_) => {
                self.maybe_panic();
                self.walk_children(n);
            }
            NodeRef::BinaryExpr(x) => {
                if matches!(x.op, Token::EQL | Token::QUO | Token::REM) {
                    self.maybe_panic();
                }
                self.walk_children(n);
            }
            NodeRef::UnaryExpr(x) => {
                if x.op == Token::AND {
                    // Indexing a slice does not matter, but upstream cannot
                    // tell without type information.
                    let target = match x.x.as_ref() {
                        Expr::IndexExpr(ix) => ident(&ix.x),
                        x => ident(x),
                    };
                    self.escape(target);
                }
                self.walk_children(n);
            }
            NodeRef::SelectorExpr(x) => {
                self.maybe_panic();
                // A method call may take its receiver's address.
                self.escape(ident(&x.x));
                // go/parser never resolves `Sel`, so it cannot be a use.
                self.walk_expr(&x.x);
            }
            NodeRef::SliceExpr(x) => {
                self.maybe_panic();
                self.escape(ident(&x.x));
                self.walk_children(n);
            }
            _ => self.walk_children(n),
        }
    }

    fn walk_children(&mut self, n: NodeRef<'a>) {
        for_each_child(n, |c| self.walk(c));
    }

    fn fun(&mut self, recv: Option<&'a FieldList>, typ: &'a FuncType, body: NodeRef<'a>) {
        self.results.push(typ.results.as_ref());
        self.defers.push(false);

        let b = self.block;
        let root = self.new_block(&[]);
        self.roots.push(root);
        if let Some(recv) = recv {
            self.walk(NodeRef::FieldList(recv));
        }
        self.walk(NodeRef::FuncType(typ));
        self.walk(body);
        self.block = b;

        self.results.pop();
        self.defers.pop();
    }

    /// Each case's expression list hangs off the previous one (`list`), the
    /// way the cases are tried in order. A `default` clause is entered only
    /// from the last list (or by `fallthrough`), and with one the switch
    /// cannot be skipped: `b0` is an exit only without a default.
    fn swtch(&mut self, stmt: NodeRef<'a>, cases: &'a [Stmt]) {
        let lbl = self.stmt_label(stmt);
        let brek = self.push_break(lbl);
        let b0 = self.cur();
        let mut list = b0;
        let mut exits = Vec::with_capacity(cases.len() + 1);
        let mut dfault = None;
        let mut fallthru = None;
        for case in cases {
            let Stmt::CaseClause(c) = case else { continue };
            let is_default = c.list.is_empty();
            let mut parents = Vec::with_capacity(2);
            if !is_default {
                list = self.new_block(&[list]);
                for x in &c.list {
                    self.walk_expr(x);
                }
                parents.push(list);
            }
            parents.extend(fallthru.take());
            let entry = self.new_block(&parents);
            if is_default {
                dfault = Some(entry);
            }
            for s in &c.body {
                self.walk_stmt(s);
                if let Stmt::BranchStmt(BranchStmt { tok: Token::FALLTHROUGH, .. }) = s {
                    fallthru = Some(self.cur());
                }
            }
            if fallthru.is_none() {
                exits.push(self.cur());
            }
        }
        match dfault {
            Some(d) => self.add_child(list, d),
            None => exits.push(b0),
        }
        let after = self.new_block(&exits);
        self.set_destination(brek, after);
        self.breaks.pop();
    }

    /// With `check-escaping-errors`, a variable declared `var err error` never
    /// escapes. The test is on the syntax of its declaration, so `err := f()`,
    /// a parameter, `var err = f()` and `var e pkg.Error` still do.
    fn escape(&mut self, id: Option<&'a Ident>) {
        let Some(id) = id else { return };
        let guard = id.obj.lock().unwrap();
        let Some(obj) = guard.as_ref() else { return };
        if self.check_escaping_errors {
            if let ObjDecl::ValueSpec(d) = &obj.decl {
                if matches!(&d.ty, Some(Expr::Ident(t)) if t.name == "error") {
                    return;
                }
            }
        }
        if let Some(v) = self.vars.get_mut(&Arc::as_ptr(obj)) {
            v.escapes = true;
        }
    }

    /// If an operation might panic and be recovered, mark named function
    /// results as used.
    fn maybe_panic(&mut self) {
        if self.defers.last() != Some(&true) {
            return;
        }
        if let Some(Some(res)) = self.results.last().copied() {
            for id in res.list.iter().flat_map(|f| &f.names) {
                self.use_(id);
            }
        }
    }

    fn assign(&mut self, id: &'a Ident) {
        self.new_op(id, true);
    }

    fn use_(&mut self, id: &'a Ident) {
        self.new_op(id, false);
    }

    fn new_op(&mut self, id: &'a Ident, assign: bool) {
        if id.name == "_" {
            return;
        }
        let Some(obj) = obj_key(id) else { return };
        let depth = self.results.len();
        let v = self.vars.entry(obj).or_insert(Variable {
            depth,
            escapes: false,
        });
        v.escapes = v.escapes || depth > v.depth || self.block.is_none();
        if let (Some(b), false) = (self.block, v.escapes) {
            self.blocks[b.0]
                .ops
                .entry(obj)
                .or_default()
                .push(Operation { id, assign });
        }
    }

    // ---------------- blocks and branches ---------------------------

    /// The current block. Only statements ask, and those are inside a function.
    fn cur(&self) -> BlockId {
        self.block.expect("statement outside a function")
    }

    fn new_block(&mut self, parents: &[BlockId]) -> BlockId {
        let id = BlockId(self.blocks.len());
        self.blocks.push(Block::default());
        self.block = Some(id);
        for p in parents {
            self.add_child(*p, id);
        }
        id
    }

    fn add_child(&mut self, b: BlockId, child: BlockId) {
        self.blocks[b.0].children.push(child);
    }

    /// The label on `s` itself, not on a statement around it.
    fn stmt_label(&self, s: NodeRef<'a>) -> Option<ObjKey> {
        match self.label_stmt {
            Some((label, stmt)) if stmt == s.erased_ptr() => label,
            _ => None,
        }
    }

    fn push_break(&mut self, label: Option<ObjKey>) -> BranchId {
        push_branch(&mut self.breaks, &mut self.branches, label)
    }

    fn push_continue(&mut self, label: Option<ObjKey>) -> BranchId {
        push_branch(&mut self.continues, &mut self.branches, label)
    }

    fn add_source(&mut self, br: BranchId, src: BlockId) {
        let br = &mut self.branches[br.0];
        br.srcs.push(src);
        if let Some(dst) = br.dst {
            self.blocks[src.0].children.push(dst);
        }
    }

    fn set_destination(&mut self, br: BranchId, dst: BlockId) {
        let br = &mut self.branches[br.0];
        br.dst = Some(dst);
        for src in &br.srcs {
            self.blocks[src.0].children.push(dst);
        }
    }
}

/// `branchStack.push`.
fn push_branch(
    stack: &mut Vec<BranchId>,
    branches: &mut Vec<Branch>,
    label: Option<ObjKey>,
) -> BranchId {
    let id = BranchId(branches.len());
    branches.push(Branch {
        label,
        srcs: Vec::new(),
        dst: None,
    });
    stack.push(id);
    id
}

/// `branchStack.get`: the innermost target, or the one carrying `label`. A
/// label not on the stack yet (a forward `goto`) is pushed.
fn get_branch(
    stack: &mut Vec<BranchId>,
    branches: &mut Vec<Branch>,
    label: Option<&Ident>,
) -> BranchId {
    let label = label.map(obj_key);
    let found = stack
        .iter()
        .rev()
        .find(|b| label.is_none_or(|l| branches[b.0].label == l));
    match found {
        Some(b) => *b,
        None => push_branch(stack, branches, label.flatten()),
    }
}

struct Checker<'b, 'a> {
    blocks: &'b [Block<'a>],
    vars: &'b HashMap<ObjKey, Variable>,
    seen: Vec<bool>,
    /// `used`'s per-op visited set, as a generation stamp per block: an op
    /// bumps `generation` instead of allocating a fresh set (V9-92).
    used_seen: Vec<u32>,
    generation: u32,
    ineff: Vec<&'a Ident>,
}

impl Checker<'_, '_> {
    fn check(&mut self, b: BlockId) {
        if std::mem::replace(&mut self.seen[b.0], true) {
            return;
        }
        let blocks = self.blocks;
        let block = &blocks[b.0];
        // The iteration order does not matter: the caller sorts.
        for (obj, ops) in &block.ops {
            for (i, op) in ops.iter().enumerate() {
                if !op.assign {
                    continue;
                }
                if let Some(next) = ops.get(i + 1) {
                    if next.assign {
                        self.ineff.push(op.id);
                    }
                    continue;
                }
                if self.vars.get(obj).is_some_and(|v| v.escapes) {
                    continue;
                }
                self.generation += 1;
                if !block.children.iter().any(|c| self.used(*obj, *c)) {
                    self.ineff.push(op.id);
                }
            }
        }
        for child in &block.children {
            self.check(*child);
        }
    }

    fn used(&mut self, obj: ObjKey, b: BlockId) -> bool {
        if self.used_seen[b.0] == self.generation {
            return false;
        }
        self.used_seen[b.0] = self.generation;
        let blocks = self.blocks;
        let block = &blocks[b.0];
        if let Some(first) = block.ops.get(&obj).and_then(|ops| ops.first()) {
            return !first.assign;
        }
        block.children.iter().any(|c| self.used(obj, *c))
    }
}

/// `token.ADD_ASSIGN <= tok <= token.AND_NOT_ASSIGN`.
fn is_compound(tok: Option<Token>) -> bool {
    matches!(
        tok,
        Some(
            Token::AddAssign
                | Token::SubAssign
                | Token::MulAssign
                | Token::QuoAssign
                | Token::RemAssign
                | Token::AndAssign
                | Token::OrAssign
                | Token::XorAssign
                | Token::ShlAssign
                | Token::ShrAssign
                | Token::AndNotAssign
        )
    )
}

fn ident(e: &Expr) -> Option<&Ident> {
    match e {
        Expr::Ident(id) => Some(id),
        Expr::ParenExpr(p) => ident(&p.x),
        _ => None,
    }
}

fn is_zero_initializer(e: &Expr) -> bool {
    // Match gordonklaus/ineffassign: treat a single-arg call whose fun looks
    // like a type name as a conversion, then check the arg (no types available).
    let e = match e {
        Expr::CallExpr(c) if c.args.len() == 1 => {
            let mut fun = c.fun.as_ref();
            if let Expr::ParenExpr(p) = fun {
                fun = p.x.as_ref();
            }
            if let Expr::StarExpr(s) = fun {
                fun = s.x.as_ref();
            }
            match fun {
                Expr::Ident(_)
                | Expr::SelectorExpr(_)
                | Expr::ArrayType(_)
                | Expr::StructType(_)
                | Expr::FuncType(_)
                | Expr::InterfaceType(_)
                | Expr::MapType(_)
                | Expr::ChanType(_) => &c.args[0],
                _ => return false,
            }
        }
        other => other,
    };
    match e {
        Expr::BasicLit(l) => matches!(l.value.as_str(), "0" | "0.0" | "0." | ".0" | "\"\""),
        Expr::Ident(id) => {
            (id.name == "false" || id.name == "nil") && id.obj.lock().unwrap().is_none()
        }
        _ => false,
    }
}
