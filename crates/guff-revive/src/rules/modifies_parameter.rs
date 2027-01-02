//! `modifies-parameter` — warn on assignments to function parameters.

use std::collections::HashSet;

use guff::ast::{Expr, FuncDecl, Ident};
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::astfmt::expr_gofmt;
use crate::failure::Failure;

pub struct Checker {
    /// The parameters of the last function declaration entered. Upstream sets
    /// them there and never clears them, so a function literal in a package
    /// `var` is checked against the declaration before it in the file.
    params: HashSet<String>,
    failures: Vec<Failure>,
}

impl Checker {
    pub fn new() -> Self {
        Self {
            params: HashSet::new(),
            failures: Vec::new(),
        }
    }

    pub fn visit(&mut self, n: NodeRef<'_>) {
        // No `unparen` anywhere: upstream type-asserts the nodes as they are.
        match n {
            NodeRef::File(_) => self.params.clear(),
            NodeRef::FuncDecl(f) => self.params = collect_param_names(f),
            NodeRef::IncDecStmt(inc) => {
                if let Expr::Ident(id) = &inc.x {
                    check_param(id, &self.params, &mut self.failures);
                }
            }
            NodeRef::AssignStmt(assign) => {
                for (i, lhs) in assign.lhs.iter().enumerate() {
                    if let Expr::Ident(id) = lhs {
                        if let Some(rhs) = assign.rhs.get(i) {
                            check_modifying_call(rhs, &self.params, &mut self.failures);
                        }
                        check_param(id, &self.params, &mut self.failures);
                    }
                }
            }
            NodeRef::ExprStmt(expr) => {
                check_modifying_call(&expr.x, &self.params, &mut self.failures);
            }
            _ => {}
        }
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut c = Checker::new();
    for file in pass.files() {
        walk::inspect(NodeRef::File(file), |n| {
            if let Some(n) = n {
                c.visit(n);
            }
            true
        });
    }
    c.into_failures()
}

fn collect_param_names(f: &FuncDecl) -> HashSet<String> {
    let mut out = HashSet::new();
    let Some(params) = &f.ty.params else {
        return out;
    };
    for field in &params.list {
        for name in &field.names {
            if name.name != "_" {
                out.insert(name.name.clone());
            }
        }
    }
    out
}

fn check_param(id: &Ident, params: &HashSet<String>, failures: &mut Vec<Failure>) {
    if params.contains(&id.name) {
        failures.push(Failure {
            rule: "modifies-parameter",
            pos: id.name_pos.0 as u32,
            message: format!("parameter '{}' seems to be modified", id.name),
            ..Failure::default()
        });
    }
}

fn check_modifying_call(
    node: &Expr,
    params: &HashSet<String>,
    failures: &mut Vec<Failure>,
) {
    let Expr::CallExpr(call) = node else {
        return;
    };
    let func_name = expr_gofmt(&call.fun);
    let modifying = match func_name.as_str() {
        "slices.Delete" | "slices.DeleteFunc" => Some(0),
        _ => None,
    };
    let Some(pos) = modifying else {
        return;
    };
    let Some(arg) = call.args.get(pos) else {
        return;
    };
    let Expr::Ident(id) = arg else {
        return;
    };
    if params.contains(&id.name) {
        failures.push(Failure {
            rule: "modifies-parameter",
            pos: call.fun.pos().0 as u32,
            end: crate::failure::node_end(guff::walk::NodeRef::CallExpr(call)),
            message: format!(
                "parameter '{}' seems to be modified by '{}'",
                id.name, func_name
            ),
            ..Failure::default()
        });
    }
}
