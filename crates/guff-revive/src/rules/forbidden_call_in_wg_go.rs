//! `forbidden-call-in-wg-go` — forbid `panic` / `wg.Done` inside `wg.Go` callbacks.

use guff::ast::{CallExpr, Expr};
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;
use crate::util::{go_version_at_least, is_ident, is_pkg_dot_name};

pub struct Checker {
    failures: Vec<Failure>,
}

impl Checker {
    pub fn try_new(pass: &Pass<'_>) -> Option<Self> {
        if !go_version_at_least(pass, 1, 25) {
            return None;
        }
        Some(Self {
            failures: Vec::new(),
        })
    }

    pub fn visit(&mut self, n: NodeRef<'_>) {
        let NodeRef::FuncDecl(f) = n else {
            return;
        };
        let Some(body) = &f.body else {
            return;
        };
        walk::inspect(NodeRef::BlockStmt(body), |n| match n {
            Some(NodeRef::CallExpr(call)) if is_pkg_dot_name(&call.fun, "wg", "Go") => {
                self.check(call);
                false
            }
            _ => true,
        });
    }

    /// Reports the first forbidden call of the function literal and no other.
    fn check(&mut self, call: &CallExpr) {
        let [Expr::FuncLit(lit)] = call.args.as_slice() else {
            return;
        };
        let mut found = false;
        walk::inspect(NodeRef::BlockStmt(&lit.body), |n| {
            if found {
                return false;
            }
            if let Some(NodeRef::CallExpr(inner)) = n {
                if let Some(callee) = forbidden_callee(inner) {
                    found = true;
                    self.failures.push(Failure {
                        rule: "forbidden-call-in-wg-go",
                        pos: inner.pos().0 as u32,
                        end: Some(inner.end().0 as u32),
                        message: format!("do not call {callee} inside wg.Go"),
                        ..Failure::default()
                    });
                }
            }
            !found
        });
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let Some(mut c) = Checker::try_new(pass) else {
        return Vec::new();
    };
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

fn forbidden_callee(call: &CallExpr) -> Option<&'static str> {
    if is_ident(&call.fun, "panic") {
        return Some("panic");
    }
    [
        ("wg", "Done", "wg.Done"),
        ("log", "Panic", "log.Panic"),
        ("log", "Panicf", "log.Panicf"),
        ("log", "Panicln", "log.Panicln"),
    ]
    .into_iter()
    .find(|(pkg, name, _)| is_pkg_dot_name(&call.fun, pkg, name))
    .map(|(_, _, callee)| callee)
}
