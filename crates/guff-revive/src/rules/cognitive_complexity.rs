//! `cognitive-complexity` — restrict maximum cognitive complexity (default 7).

use guff::ast::{BlockStmt, Decl, Expr, File, FuncDecl, IfStmt, Stmt};
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;

const DEFAULT_MAX_COMPLEXITY: i64 = 7;

/// `Configure`: `arguments[0]` is the limit, and anything that is not an
/// integer is a configuration *error* upstream. guff had the default baked in
/// as a constant and never read the argument at all.
fn max_complexity(pass: &Pass<'_>) -> i64 {
    crate::config::rule_arg_int(pass, "cognitive-complexity", 0)
        .unwrap_or(DEFAULT_MAX_COMPLEXITY)
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let max = max_complexity(pass);
    let mut failures = Vec::new();
    for file in pass.files() {
        for decl in &file.decls {
            let Decl::FuncDecl(f) = decl else {
                continue;
            };
            let c = complexity(pass, file, f) as i64;
            if c > max {
                failures.push(Failure {
                    rule: "cognitive-complexity",
                    pos: f.ty.func.0 as u32,
                    end: crate::failure::node_end(guff::walk::NodeRef::FuncDecl(f)),
                    message: format!(
                        "function {} has cognitive complexity {} (> max enabled {})",
                        func_name(f),
                        c,
                        max
                    ),
                    ..Failure::default()
                });
            }
        }
    }
    failures
}

fn recv_string(expr: &Expr) -> String {
    match expr {
        Expr::Ident(id) => id.name.clone(),
        Expr::StarExpr(s) => format!("*{}", recv_string(&s.x)),
        _ => "BADRECV".into(),
    }
}

fn func_name(f: &FuncDecl) -> String {
    if let Some(recv) = &f.recv {
        if let Some(field) = recv.list.first() {
            if let Some(ty) = &field.ty {
                return format!("({}).{}", recv_string(ty), f.name.name);
            }
        }
    }
    f.name.name.clone()
}

/// revive v1.17.1 `cognitiveComplexityVisitor`.
struct ComplexityVisitor<'a, 'p> {
    pass: &'a Pass<'p>,
    file: &'a File,
    func: &'a FuncDecl,
    /// `v.name.Obj`: nil for a method, whose name go/parser never declares.
    func_obj: Option<i64>,
    complexity: usize,
    nesting: usize,
}

impl ComplexityVisitor<'_, '_> {
    fn walk_node(&mut self, n: NodeRef<'_>) {
        walk::inspect(n, |n| n.is_none_or(|n| self.visit(n)));
    }

    fn visit(&mut self, n: NodeRef<'_>) -> bool {
        match n {
            NodeRef::IfStmt(n) => {
                self.walk_if_else(n);
                false
            }
            // `Init` and `Post` are not walked, so a logical operator in
            // either does not count.
            NodeRef::ForStmt(n) => {
                self.walk(1, n.cond.as_ref().map(walk::expr_ref), &n.body);
                false
            }
            NodeRef::RangeStmt(n) => {
                self.walk(1, None, &n.body);
                false
            }
            NodeRef::SelectStmt(n) => {
                self.walk(1, None, &n.body);
                false
            }
            NodeRef::SwitchStmt(n) => {
                self.walk(1, None, &n.body);
                false
            }
            NodeRef::TypeSwitchStmt(n) => {
                self.walk(1, None, &n.body);
                false
            }
            // "do not increment the complexity, just do the nesting"
            NodeRef::FuncLit(n) => {
                self.walk(0, None, &n.body);
                false
            }
            // "skip visiting binexp subtree": a function literal or a recursive
            // call in an operand of any binary expression costs nothing.
            NodeRef::BinaryExpr(_) => {
                self.complexity += bin_exp_complexity(n);
                false
            }
            NodeRef::BranchStmt(n) => {
                if n.label.is_some() {
                    self.complexity += 1;
                }
                true
            }
            NodeRef::CallExpr(n) => {
                if let Expr::Ident(id) = &*n.fun {
                    if id.name == self.func.name.name
                        && crate::util::parser_obj(self.pass, self.file, id) == self.func_obj
                    {
                        self.complexity += 1;
                        return false;
                    }
                }
                true
            }
            _ => true,
        }
    }

    /// The increment is added to the *current* nesting level, which is why a
    /// function literal — increment 0 — still costs something once it is inside
    /// a loop.
    fn walk(&mut self, increment: usize, cond: Option<NodeRef<'_>>, body: &BlockStmt) {
        self.complexity += increment + self.nesting;
        self.nesting += 1;
        if let Some(cond) = cond {
            self.walk_node(cond);
        }
        self.walk_node(NodeRef::BlockStmt(body));
        self.nesting -= 1;
    }

    /// Only the first `if` of a chain pays the nesting level; an `else if`
    /// costs 1 and a plain `else` nothing. `Init` is not walked at all.
    fn walk_if_else(&mut self, n: &IfStmt) {
        self.complexity += 1 + self.nesting;
        self.nesting += 1;
        let mut n = n;
        loop {
            self.walk_node(walk::expr_ref(&n.cond));
            self.walk_node(NodeRef::BlockStmt(&n.body));
            match n.else_.as_deref() {
                Some(Stmt::IfStmt(elif)) => {
                    self.complexity += 1;
                    n = elif;
                }
                Some(other) => {
                    self.walk_node(walk::stmt_ref(other));
                    break;
                }
                None => break,
            }
        }
        self.nesting -= 1;
    }
}

/// `binExprComplexityCalculator`, run over the whole subtree of a binary
/// expression: a boolean operator costs 1 when it is the first one, differs
/// from the enclosing one, or is the first after an opening parenthesis.
fn bin_exp_complexity(n: NodeRef<'_>) -> usize {
    let bool_op = |n: &NodeRef<'_>| match n {
        NodeRef::BinaryExpr(b) if matches!(b.op, Token::LAND | Token::LOR) => Some(b.op),
        _ => None,
    };
    let mut complexity = 0;
    let mut ops: Vec<Token> = Vec::new();
    let mut subexp_started = false;
    let mut open: Vec<NodeRef<'_>> = Vec::new();
    walk::inspect(n, |n| {
        match n {
            Some(n) => {
                if let Some(op) = bool_op(&n) {
                    if subexp_started || ops.last() != Some(&op) {
                        complexity += 1;
                        subexp_started = false;
                    }
                    ops.push(op);
                } else if matches!(n, NodeRef::ParenExpr(_)) {
                    subexp_started = true;
                }
                open.push(n);
            }
            None => {
                let n = open.pop().expect("inspect closes only what it opened");
                if bool_op(&n).is_some() {
                    ops.pop();
                } else if matches!(n, NodeRef::ParenExpr(_)) {
                    subexp_started = false;
                }
            }
        }
        true
    });
    complexity
}

fn complexity(pass: &Pass<'_>, file: &File, func: &FuncDecl) -> usize {
    let Some(body) = &func.body else {
        return 0;
    };
    // `init` is not declared either, and cannot be called.
    let func_obj = (func.recv.is_none() && func.name.name != "init")
        .then_some(func.name.name_pos.0);
    let mut v = ComplexityVisitor {
        pass,
        file,
        func,
        func_obj,
        complexity: 0,
        nesting: 0,
    };
    v.walk_node(NodeRef::BlockStmt(body));
    v.complexity
}
