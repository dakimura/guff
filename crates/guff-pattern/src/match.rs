//! Pattern matching against guff AST nodes.
//!
//! Port of `honnef.co/go/tools/pattern/match.go`.
//!
//! Upstream's `match(m, l, r any)` works on *values*: a field of an AST node
//! may be a node, nil, a list, a token or a string, and one function takes them
//! all. [`MatchValue`] is that `any`. Three rules of `match` decide what a check
//! fires on, and all three apply at **every** step of the descent, before a
//! binding stores anything:
//!
//! - wrappers are looked through: parentheses, `ExprStmt`, `DeclStmt`, labels,
//!   and a block stands for its statement list;
//! - a list of one matches where a single node is asked for, so `{ { f() } }`
//!   is `f()`;
//! - `nil` matches an empty list, so `else {}` is no `else` at all.
//!
//! The second mention of a binding compares structurally ([`match_ast`]),
//! unless the binding holds an object, which any identifier or selector
//! denoting it matches.

use std::sync::Arc;

use guff::ast::{self, Expr, Ident as AstIdent, Stmt};
use guff::token::Token;
use guff::walk::{expr_ref, stmt_ref, NodeRef};
use guff_constant::Value;
use guff_types::arena::{ObjectArena, ObjectData, PackageArena, ScopeArena, TypeArena, TypeData};
use guff_types::signature::signature_recv;
use guff_types::{Info, ObjectId};

use crate::equal::match_values;
use crate::parser::token_from_str;
use crate::pattern::{Binding, List, Node, Pattern};

/// Environment for type-aware pattern matching.
pub struct MatchEnv<'a> {
    pub types: Option<&'a Info>,
    pub type_arena: Option<&'a TypeArena>,
    pub objects: Option<&'a ObjectArena>,
    pub packages: Option<&'a PackageArena>,
    pub scopes: Option<&'a ScopeArena>,
}

/// What a pattern is matched against, and what a binding holds.
#[derive(Debug, Clone, Copy)]
pub enum MatchValue<'a> {
    /// An absent optional field.
    Nil,
    Expr(&'a Expr),
    Stmt(&'a Stmt),
    /// A node that is neither behind an [`Expr`] nor a [`Stmt`]: the root of the
    /// match, a selector's `Sel`, the call of a `go` or `defer`.
    Node(NodeRef<'a>),
    Exprs(&'a [Expr]),
    Stmts(&'a [Stmt]),
    Token(Token),
    String(&'a str),
    Object(ObjectId),
}

impl<'a> MatchValue<'a> {
    pub fn as_expr(&self) -> Option<&'a Expr> {
        match self {
            Self::Expr(e) => Some(e),
            _ => None,
        }
    }

    pub fn as_ident(&self) -> Option<&'a AstIdent> {
        match self.as_node()? {
            NodeRef::Ident(i) => Some(i),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<ObjectId> {
        match self {
            Self::Object(o) => Some(*o),
            _ => None,
        }
    }

    pub fn as_token(&self) -> Option<Token> {
        match self {
            Self::Token(t) => Some(*t),
            _ => None,
        }
    }

    pub fn as_node(&self) -> Option<NodeRef<'a>> {
        match *self {
            Self::Expr(e) => Some(expr_ref(e)),
            Self::Stmt(s) => Some(stmt_ref(s)),
            Self::Node(n) => Some(n),
            _ => None,
        }
    }

    /// The id type information is recorded under, for an expression.
    pub fn expr_id(&self) -> Option<u32> {
        match *self {
            Self::Expr(e) => Some(e.id()),
            Self::Node(n) => node_expr_id(n),
            _ => None,
        }
    }

    fn of_expr(e: Option<&'a Expr>) -> Self {
        e.map_or(Self::Nil, Self::Expr)
    }

    fn of_stmt(s: Option<&'a Stmt>) -> Self {
        s.map_or(Self::Nil, Self::Stmt)
    }

    /// The element of a list of one, which matches where a node is asked for.
    fn single(self) -> Self {
        match self {
            Self::Exprs([e]) => Self::Expr(e).strip().single(),
            Self::Stmts([s]) => Self::Stmt(s).strip().single(),
            other => other,
        }
    }

    /// The type switches `match` opens with.
    pub(crate) fn strip(mut self) -> Self {
        loop {
            let Some(node) = self.as_node() else {
                return self;
            };
            self = match node {
                NodeRef::ParenExpr(p) => Self::Expr(&p.x),
                NodeRef::ExprStmt(s) => Self::Expr(&s.x),
                NodeRef::DeclStmt(d) => {
                    return Self::Node(match &d.decl {
                        ast::Decl::GenDecl(g) => NodeRef::GenDecl(g),
                        ast::Decl::FuncDecl(f) => NodeRef::FuncDecl(f),
                        ast::Decl::BadDecl(b) => NodeRef::BadDecl(b),
                    })
                }
                NodeRef::LabeledStmt(l) => Self::Stmt(&l.stmt),
                NodeRef::BlockStmt(b) => return Self::Stmts(&b.list),
                _ => return self,
            };
        }
    }
}

/// `Matcher.State`: the bindings of a match, by name.
#[derive(Default)]
pub struct State<'a> {
    names: Arc<[String]>,
    values: Vec<Option<MatchValue<'a>>>,
}

impl<'a> State<'a> {
    pub fn get(&self, name: &str) -> Option<&MatchValue<'a>> {
        let idx = self.names.iter().position(|n| n == name)?;
        self.at(idx)
    }

    fn at(&self, idx: usize) -> Option<&MatchValue<'a>> {
        self.values.get(idx)?.as_ref()
    }
}

/// Matcher state after a successful pattern match.
pub struct Matcher<'a> {
    pub state: State<'a>,
    env: MatchEnv<'a>,
    /// The bindings made since each enclosing `Or` alternative was entered.
    set_bindings: Vec<u64>,
}

impl<'a> Matcher<'a> {
    pub fn new(env: MatchEnv<'a>) -> Self {
        Self {
            state: State::default(),
            env,
            set_bindings: Vec::new(),
        }
    }

    pub fn match_pattern(&mut self, pat: &Pattern, node: NodeRef<'a>) -> bool {
        self.state = State {
            names: pat.bindings.clone(),
            values: Vec::new(),
        };
        self.set_bindings.clear();
        self.go(&pat.root, MatchValue::Node(node)).is_some()
    }

    fn set_binding(&mut self, idx: usize, value: MatchValue<'a>) {
        if self.state.values.len() <= idx {
            self.state.values.resize(idx + 1, None);
        }
        self.state.values[idx] = Some(value);
        if let Some(top) = self.set_bindings.last_mut() {
            *top |= 1u64 << idx;
        }
    }

    /// `match` with a pattern on the left. Answers what upstream returns as the
    /// matched value, which is what an enclosing binding stores.
    fn go(&mut self, pat: &Node, value: MatchValue<'a>) -> Option<MatchValue<'a>> {
        let value = value.strip();
        match pat {
            Node::Any => return Some(value),
            Node::Nil => {
                return match value {
                    // The parser leaves an empty list nil.
                    MatchValue::Nil | MatchValue::Exprs([]) | MatchValue::Stmts([]) => {
                        Some(MatchValue::Nil)
                    }
                    _ => None,
                }
            }
            Node::String(s) => {
                let ok = match value {
                    MatchValue::Token(t) => token_from_str(s) == Some(t),
                    MatchValue::String(v) => v == s,
                    _ => false,
                };
                return ok.then_some(value);
            }
            Node::Tok(t) => {
                return matches!(value, MatchValue::Token(v) if v == t.0).then_some(value)
            }
            Node::Binding(b) => return self.binding(b, value),
            Node::List(l) => return self.list(l, value),
            Node::Or(or) => {
                for opt in &or.nodes {
                    self.set_bindings.push(0);
                    let ret = self.go(opt, value);
                    let set = self.set_bindings.pop().unwrap_or(0);
                    if ret.is_some() {
                        // Unlike upstream's `merge`, hand the alternative's
                        // bindings to the enclosing one, so that its failure
                        // takes them back too.
                        if let Some(top) = self.set_bindings.last_mut() {
                            *top |= set;
                        }
                        return ret;
                    }
                    for (idx, slot) in self.state.values.iter_mut().enumerate() {
                        if set & (1u64 << idx) != 0 {
                            *slot = None;
                        }
                    }
                }
                return None;
            }
            Node::Not(n) => {
                return match self.go(&n.node, value) {
                    Some(_) => None,
                    None => Some(value),
                }
            }
            Node::Builtin(b) => {
                let value = value.single();
                let id = self.ident(&b.name, value)?;
                let obj = object_of(&self.env, id)?;
                // `obj == types.Universe.Lookup(name)`: only what the universe
                // declares has no package.
                return obj.pkg(self.env.objects?).is_none().then_some(value);
            }
            // Only a bare identifier, whereas recalling the object accepts a
            // selector: `r.buf[i:len(r.buf)]` does not bind.
            Node::Object(o) => {
                let id = self.ident(&o.name, value.single())?;
                return object_of(&self.env, id).map(MatchValue::Object);
            }
            Node::Symbol(s) => {
                let value = value.single();
                return symbol(&self.env, &s.name, value).map(MatchValue::Object);
            }
            Node::IntegerLiteral(l) => {
                let value = value.single();
                // The shape comes first: a named constant that happens to hold
                // the right number is not an integer literal. "This is to avoid
                // false positives when constant values differ under different
                // build tags."
                if !is_integer_literal_shape(value.as_node()?) {
                    return None;
                }
                return constant_matches(&l.value, self.constant(value)?).then_some(value);
            }
            Node::TrulyConstantExpression(t) => {
                let constant = self.constant(value)?;
                if expr_contains_ident(value.as_node()?) {
                    return None;
                }
                return constant_matches(&t.value, constant).then_some(value);
            }
            _ => {}
        }

        // `matchNodeAST`
        let value = value.single();
        self.fields(pat, value.as_node()?)?;
        Some(value)
    }

    /// The type name and the fields, in declaration order.
    fn fields(&mut self, pat: &Node, node: NodeRef<'a>) -> Option<()> {
        use MatchValue as V;
        let expr = |e: &'a Expr| V::Expr(e);
        let opt = |e: &'a Option<Box<Expr>>| V::of_expr(e.as_deref());
        let stmt = |s: &'a Option<Box<Stmt>>| V::of_stmt(s.as_deref());
        let tok = |t: Option<Token>| V::Token(t.unwrap_or(Token::ILLEGAL));
        match (pat, node) {
            (Node::RangeStmt(p), NodeRef::RangeStmt(n)) => {
                self.go(&p.key, V::of_expr(n.key.as_ref()))?;
                self.go(&p.value, V::of_expr(n.value.as_ref()))?;
                self.go(&p.tok, tok(n.tok))?;
                self.go(&p.x, expr(&n.x))?;
                self.go(&p.body, V::Stmts(&n.body.list))?;
            }
            (Node::AssignStmt(p), NodeRef::AssignStmt(n)) => {
                self.go(&p.lhs, V::Exprs(&n.lhs))?;
                self.go(&p.tok, tok(n.tok))?;
                self.go(&p.rhs, V::Exprs(&n.rhs))?;
            }
            (Node::IndexExpr(p), NodeRef::IndexExpr(n)) => {
                self.go(&p.x, expr(&n.x))?;
                self.go(&p.index, expr(&n.index))?;
            }
            (Node::IndexListExpr(p), NodeRef::IndexListExpr(n)) => {
                self.go(&p.x, expr(&n.x))?;
                self.go(&p.indices, V::Exprs(&n.indices))?;
            }
            (Node::Ident(p), NodeRef::Ident(n)) => {
                self.go(&p.name, V::String(&n.name))?;
            }
            (Node::BinaryExpr(p), NodeRef::BinaryExpr(n)) => {
                self.go(&p.x, expr(&n.x))?;
                self.go(&p.op, V::Token(n.op))?;
                self.go(&p.y, expr(&n.y))?;
            }
            (Node::ForStmt(p), NodeRef::ForStmt(n)) => {
                self.go(&p.init, stmt(&n.init))?;
                self.go(&p.cond, V::of_expr(n.cond.as_ref()))?;
                self.go(&p.post, stmt(&n.post))?;
                self.go(&p.body, V::Stmts(&n.body.list))?;
            }
            (Node::CallExpr(p), NodeRef::CallExpr(n)) => {
                self.go(&p.fun, expr(&n.fun))?;
                self.go(&p.args, V::Exprs(&n.args))?;
            }
            (Node::SliceExpr(p), NodeRef::SliceExpr(n)) => {
                self.go(&p.x, expr(&n.x))?;
                self.go(&p.low, opt(&n.low))?;
                self.go(&p.high, opt(&n.high))?;
                self.go(&p.max, opt(&n.max))?;
            }
            (Node::UnaryExpr(p), NodeRef::UnaryExpr(n)) => {
                self.go(&p.op, V::Token(n.op))?;
                self.go(&p.x, expr(&n.x))?;
            }
            (Node::IfStmt(p), NodeRef::IfStmt(n)) => {
                self.go(&p.init, stmt(&n.init))?;
                self.go(&p.cond, expr(&n.cond))?;
                self.go(&p.body, V::Stmts(&n.body.list))?;
                self.go(&p.else_, stmt(&n.else_))?;
            }
            (Node::ReturnStmt(p), NodeRef::ReturnStmt(n)) => {
                self.go(&p.results, V::Exprs(&n.results))?;
            }
            (Node::IncDecStmt(p), NodeRef::IncDecStmt(n)) => {
                self.go(&p.x, expr(&n.x))?;
                self.go(&p.tok, V::Token(n.tok))?;
            }
            (Node::BasicLit(p), NodeRef::BasicLit(n)) => {
                self.go(&p.kind, tok(n.kind))?;
                self.go(&p.value, V::String(&n.value))?;
            }
            (Node::SelectorExpr(p), NodeRef::SelectorExpr(n)) => {
                self.go(&p.x, expr(&n.x))?;
                self.go(&p.sel, V::Node(NodeRef::Ident(&n.sel)))?;
            }
            (Node::SelectStmt(p), NodeRef::SelectStmt(n)) => {
                self.go(&p.body, V::Stmts(&n.body.list))?;
            }
            (Node::CommClause(p), NodeRef::CommClause(n)) => {
                self.go(&p.comm, stmt(&n.comm))?;
                self.go(&p.body, V::Stmts(&n.body))?;
            }
            (Node::StarExpr(p), NodeRef::StarExpr(n)) => {
                self.go(&p.x, expr(&n.x))?;
            }
            (Node::CompositeLit(p), NodeRef::CompositeLit(n)) => {
                self.go(&p.ty, opt(&n.ty))?;
                self.go(&p.elts, V::Exprs(&n.elts))?;
            }
            (Node::TypeAssertExpr(p), NodeRef::TypeAssertExpr(n)) => {
                self.go(&p.x, expr(&n.x))?;
                self.go(&p.ty, opt(&n.ty))?;
            }
            (Node::DeferStmt(p), NodeRef::DeferStmt(n)) => {
                self.go(&p.call, V::Node(NodeRef::CallExpr(&n.call)))?;
            }
            (Node::GoStmt(p), NodeRef::GoStmt(n)) => {
                self.go(&p.call, V::Node(NodeRef::CallExpr(&n.call)))?;
            }
            (Node::SendStmt(p), NodeRef::SendStmt(n)) => {
                self.go(&p.chan_, expr(&n.chan_))?;
                self.go(&p.value, expr(&n.value))?;
            }
            (Node::SwitchStmt(p), NodeRef::SwitchStmt(n)) => {
                self.go(&p.init, stmt(&n.init))?;
                self.go(&p.tag, V::of_expr(n.tag.as_ref()))?;
                self.go(&p.body, V::Stmts(&n.body.list))?;
            }
            (Node::CaseClause(p), NodeRef::CaseClause(n)) => {
                self.go(&p.list, V::Exprs(&n.list))?;
                self.go(&p.body, V::Stmts(&n.body))?;
            }
            (Node::BranchStmt(p), NodeRef::BranchStmt(n)) => {
                self.go(&p.tok, V::Token(n.tok))?;
                let label = n.label.as_ref();
                self.go(&p.label, label.map_or(V::Nil, |l| V::Node(NodeRef::Ident(l))))?;
            }
            // DEFERRED: declarations and type expressions; no pattern in use
            // names one.
            _ => return None,
        }
        Some(())
    }

    fn binding(&mut self, b: &Binding, value: MatchValue<'a>) -> Option<MatchValue<'a>> {
        if b.node.is_none() {
            if let Some(bound) = self.state.at(b.idx).copied() {
                return self.recall(bound, value).then_some(value);
            }
        }
        let ret = match &b.node {
            Some(node) => self.go(node, value)?,
            None => value,
        };
        self.set_binding(b.idx, ret);
        Some(ret)
    }

    /// `match` with a stored value on the left.
    fn recall(&self, bound: MatchValue<'a>, value: MatchValue<'a>) -> bool {
        let MatchValue::Object(obj) = bound else {
            return match_values(bound, value);
        };
        let id = match value.as_node() {
            Some(NodeRef::Ident(i)) => i,
            Some(NodeRef::SelectorExpr(s)) => &s.sel,
            _ => return false,
        };
        object_of(&self.env, id) == Some(obj)
    }

    fn list(&mut self, l: &List, value: MatchValue<'a>) -> Option<MatchValue<'a>> {
        use MatchValue::{Exprs, Expr, Stmt, Stmts};
        let split = match value {
            Exprs(v) => v.split_first().map(|(h, t)| (Expr(h), Exprs(t))),
            Stmts(v) => v.split_first().map(|(h, t)| (Stmt(h), Stmts(t))),
            _ => return None,
        };
        match (&l.head, split) {
            (None, None) => {}
            (Some(head), Some((first, rest))) => {
                self.go(head, first)?;
                self.go(l.tail.as_deref()?, rest)?;
            }
            _ => return None,
        }
        Some(value)
    }

    /// `(Ident name)`, for the matchers that go on to resolve it.
    fn ident(&mut self, name: &Node, value: MatchValue<'a>) -> Option<&'a AstIdent> {
        let id = value.as_ident()?;
        self.go(name, MatchValue::String(&id.name))?;
        Some(id)
    }

    fn constant(&self, value: MatchValue<'a>) -> Option<&'a Value> {
        self.env.types?.types.get(&value.expr_id()?)?.val.as_ref()
    }
}

/// A value pattern against a `types.TypeAndValue`: strings compare with
/// `constant.Value.String()`.
fn constant_matches(pat: &Node, value: &Value) -> bool {
    match pat {
        Node::Any => true,
        Node::String(want) => value.go_string() == *want,
        Node::Or(or) => or.nodes.iter().any(|n| constant_matches(n, value)),
        _ => false,
    }
}

/// `(Or (BasicLit "INT" _) (UnaryExpr (Or "+" "-") (IntegerLiteral _)))`, as a
/// shape.
fn is_integer_literal_shape(node: NodeRef<'_>) -> bool {
    match node {
        NodeRef::BasicLit(l) => l.kind == Some(Token::INT),
        NodeRef::UnaryExpr(u) => {
            matches!(u.op, Token::ADD | Token::SUB) && is_integer_literal_shape(expr_ref(&u.x))
        }
        NodeRef::ParenExpr(p) => is_integer_literal_shape(expr_ref(&p.x)),
        _ => false,
    }
}

fn node_expr_id(node: NodeRef<'_>) -> Option<u32> {
    match node {
        NodeRef::BasicLit(l) => Some(l.id),
        NodeRef::Ident(i) => Some(i.id),
        NodeRef::UnaryExpr(u) => Some(u.id),
        NodeRef::BinaryExpr(b) => Some(b.id),
        NodeRef::CallExpr(c) => Some(c.id),
        NodeRef::ParenExpr(p) => Some(p.id),
        NodeRef::IndexExpr(e) => Some(e.id),
        NodeRef::IndexListExpr(e) => Some(e.id),
        NodeRef::SliceExpr(e) => Some(e.id),
        NodeRef::CompositeLit(c) => Some(c.id),
        NodeRef::SelectorExpr(s) => Some(s.id),
        NodeRef::StarExpr(s) => Some(s.id),
        NodeRef::TypeAssertExpr(t) => Some(t.id),
        NodeRef::FuncLit(f) => Some(f.id),
        NodeRef::KeyValueExpr(k) => Some(k.id),
        _ => None,
    }
}

/// Reports whether `node`'s expression tree contains any `Ident`
/// (named constants / variables make an expression not "truly" constant).
fn expr_contains_ident(node: NodeRef<'_>) -> bool {
    let mut found = false;
    guff::walk::preorder(node, |n| {
        if matches!(n, NodeRef::Ident(_)) {
            found = true;
            false
        } else {
            true
        }
    });
    found
}

fn symbol_pattern_matches(pat: &Node, name: &str) -> bool {
    match pat {
        Node::String(s) => s == name,
        Node::Or(or) => or.nodes.iter().any(|n| symbol_pattern_matches(n, name)),
        Node::Any => true,
        _ => false,
    }
}

/// `Symbol.Match`: an identifier or a selector, instantiated or not, whose
/// object has a name `pat` accepts.
fn symbol(env: &MatchEnv<'_>, pat: &Node, value: MatchValue<'_>) -> Option<ObjectId> {
    let fun = match value.as_node()? {
        NodeRef::IndexExpr(ix) => MatchValue::Expr(&ix.x).strip().as_node()?,
        NodeRef::IndexListExpr(ix) => MatchValue::Expr(&ix.x).strip().as_node()?,
        other => other,
    };
    let (id, sel) = match fun {
        NodeRef::Ident(id) => (id, None),
        NodeRef::SelectorExpr(s) => (&s.sel, Some(s)),
        _ => return None,
    };
    let obj = object_of(env, id)?;
    let ok = match env.objects?.get(obj) {
        ObjectData::TypeName(_) => type_name_matches(env, pat, obj)?,
        _ => symbol_pattern_matches(pat, &symbol_name_for_object(env, obj, sel)?),
    };
    ok.then_some(obj)
}

/// The `*types.TypeName` case: the type's own name, then what it is an alias
/// for. A type declared inside a function never matches, at either step.
fn type_name_matches(env: &MatchEnv<'_>, pat: &Node, mut obj: ObjectId) -> Option<bool> {
    let (types, objects, packages) = (env.type_arena?, env.objects?, env.packages?);
    loop {
        if let Some(pkg) = obj.pkg(objects) {
            let scope = packages.get(pkg).scope();
            if guff_types::scope::lookup(env.scopes?, scope, obj.name(objects)) != Some(obj) {
                return Some(false);
            }
        }
        let typ = obj.typ(objects)?;
        let name = guff_types::typestring::type_string(types, objects, packages, typ, None);
        if symbol_pattern_matches(pat, &name) {
            return Some(true);
        }
        if !matches!(types.get(typ), TypeData::Alias(_)) {
            return Some(false);
        }
        obj = match types.get(guff_types::unalias_readonly(types, typ)) {
            TypeData::Named(n) => n.obj(),
            TypeData::Basic(b) => return Some(symbol_pattern_matches(pat, b.name())),
            _ => return Some(false),
        };
    }
}

fn symbol_name_for_object(
    env: &MatchEnv<'_>,
    obj_id: ObjectId,
    sel: Option<&ast::SelectorExpr>,
) -> Option<String> {
    let objects = env.objects?;
    let packages = env.packages?;
    let type_arena = env.type_arena?;

    match objects.get(obj_id) {
        ObjectData::Func(_) => {
            // A method (function with a receiver) is named `(RecvType).Method`.
            // A package-level function accessed via a selector (`pkg.Func`) also
            // arrives here with `sel = Some`, but has no receiver — in that case
            // fall through to the package-qualified name instead of bailing out.
            if let Some(sel) = sel {
                let sig = obj_id.typ(objects)?;
                if let Some(recv) = signature_recv(type_arena, sig) {
                    let recv_type = recv.typ(objects)?;
                    let recv_str = guff_types::typestring::type_string(
                        type_arena, objects, packages, recv_type, None,
                    );
                    return Some(format!("({recv_str}).{}", sel.sel.name));
                }
            }
            let name = obj_id.name(objects);
            match obj_id.pkg(objects) {
                Some(pkg) => {
                    let path = packages.get(pkg).path();
                    if path.is_empty() {
                        Some(name.to_string())
                    } else {
                        Some(format!("{path}.{name}"))
                    }
                }
                None => Some(name.to_string()),
            }
        }
        ObjectData::Builtin(b) => Some(b.name().to_string()),
        // DEFERRED: upstream also names package-level constants and variables
        // here; no pattern in use asks for one.
        _ => None,
    }
}

fn object_of(env: &MatchEnv<'_>, ident: &AstIdent) -> Option<ObjectId> {
    let info = env.types?;
    info.uses
        .get(&ident.id)
        .copied()
        .or_else(|| info.defs.get(&ident.id).and_then(|o| *o))
}

pub fn match_node<'a>(
    env: MatchEnv<'a>,
    pat: &Pattern,
    node: NodeRef<'a>,
) -> Option<Matcher<'a>> {
    let mut m = Matcher::new(env);
    m.match_pattern(pat, node).then_some(m)
}
