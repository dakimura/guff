//! `identical-branches` — warn when both branches of an if/else are identical.

use guff::ast::{BlockStmt, Decl, File, IfStmt, Stmt};
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::astfmt::block_fmt;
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

    /// Only function declarations are walked, and an `if` with a plain `else`
    /// hands over its two blocks but not its condition.
    pub fn on_file(&mut self, file: &File) {
        for decl in &file.decls {
            let Decl::FuncDecl(f) = decl else {
                continue;
            };
            if let Some(body) = &f.body {
                self.walk(body);
            }
        }
    }

    fn walk(&mut self, block: &BlockStmt) {
        walk::inspect(NodeRef::BlockStmt(block), |n| {
            let Some(NodeRef::IfStmt(if_stmt)) = n else {
                return true;
            };
            let Some(Stmt::BlockStmt(else_block)) = if_stmt.else_.as_deref() else {
                return true;
            };
            self.check(if_stmt, else_block);
            self.walk(&if_stmt.body);
            self.walk(else_block);
            false
        });
    }

    fn check(&mut self, if_stmt: &IfStmt, else_block: &BlockStmt) {
        if if_stmt.body.list.len() == else_block.list.len()
            && block_fmt(&if_stmt.body) == block_fmt(else_block)
        {
            self.failures.push(Failure {
                rule: "identical-branches",
                pos: if_stmt.if_.0 as u32,
                end: crate::failure::node_end(NodeRef::IfStmt(if_stmt)),
                message: "both branches of the if are identical".into(),
                ..Failure::default()
            });
        }
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut c = Checker::new();
    for file in pass.files() {
        c.on_file(file);
    }
    c.into_failures()
}
