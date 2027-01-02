//! `bare-return` — warn on bare returns in functions with named results.

use guff::ast::{BlockStmt, FuncType, ReturnStmt};
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;

pub struct Checker {
    failures: Vec<Failure>,
}

impl Checker {
    pub fn new() -> Self {
        Self {
            failures: Vec::new(),
        }
    }

    pub fn visit(&mut self, n: NodeRef<'_>) {
        match n {
            NodeRef::FuncDecl(f) => {
                if let Some(body) = &f.body {
                    self.check_func(&f.ty, body);
                }
            }
            NodeRef::FuncLit(f) => self.check_func(&f.ty, &f.body),
            _ => {}
        }
    }

    /// Every `return` of the body, except those of a function literal, which
    /// is a function of its own.
    fn check_func(&mut self, ty: &FuncType, body: &BlockStmt) {
        let named = ty
            .results
            .as_ref()
            .is_some_and(|r| r.list.first().is_some_and(|f| !f.names.is_empty()));
        if !named {
            return;
        }
        walk::inspect(NodeRef::BlockStmt(body), |n| match n {
            Some(NodeRef::FuncLit(_)) => false,
            Some(NodeRef::ReturnStmt(ret)) => {
                check_return(ret, &mut self.failures);
                true
            }
            _ => true,
        });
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

fn check_return(ret: &ReturnStmt, failures: &mut Vec<Failure>) {
    if ret.results.is_empty() {
        failures.push(Failure {
            rule: "bare-return",
            pos: ret.return_.0 as u32,
            message: "avoid using bare returns, please add return expressions".into(),
            ..Failure::default()
        });
    }
}
