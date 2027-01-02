//! `identical-ifelseif-conditions` — warn on duplicate conditions in if/else-if chains.
//!
//! Port of revive v1.17.1 `rule/identical_ifelseif_condition.go`. Only function
//! declarations' bodies are walked, and of a chain only its branches.

use std::collections::hash_map::{Entry, HashMap};

use guff::ast::{Decl, File, IfStmt, Stmt};
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::astfmt::expr_gofmt;
use crate::failure::Failure;
use crate::util::line_of;

pub struct Checker<'a> {
    pass: &'a Pass<'a>,
    failures: Vec<Failure>,
}

impl<'a> Checker<'a> {
    pub fn new(pass: &'a Pass<'a>) -> Self {
        Self {
            pass,
            failures: Vec::new(),
        }
    }

    pub fn on_file(&mut self, file: &File) {
        for decl in &file.decls {
            if let Decl::FuncDecl(f) = decl {
                if let Some(body) = &f.body {
                    self.walk(NodeRef::BlockStmt(body));
                }
            }
        }
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }

    fn walk(&mut self, n: NodeRef<'_>) {
        walk::inspect(n, |n| match n {
            Some(NodeRef::IfStmt(s)) if matches!(s.else_.as_deref(), Some(Stmt::IfStmt(_))) => {
                self.check_chain(s);
                false
            }
            _ => true,
        });
    }

    fn check_chain(&mut self, start: &IfStmt) {
        let mut conditions: HashMap<String, usize> = HashMap::new();
        let mut s = start;
        loop {
            self.walk(NodeRef::BlockStmt(&s.body));
            // A condition behind an init statement may read a new variable.
            if s.init.is_none() {
                let line = line_of(self.pass, s.if_.0);
                match conditions.entry(expr_gofmt(&s.cond)) {
                    Entry::Occupied(prev) => self.report(s, *prev.get(), line),
                    Entry::Vacant(e) => {
                        e.insert(line);
                    }
                }
            }
            match s.else_.as_deref() {
                Some(Stmt::IfStmt(next)) => s = next,
                Some(other) => {
                    self.walk(walk::stmt_ref(other));
                    return;
                }
                None => return,
            }
        }
    }

    fn report(&mut self, s: &IfStmt, prev: usize, line: usize) {
        self.failures.push(Failure {
            rule: "identical-ifelseif-conditions",
            pos: s.if_.0 as u32,
            end: crate::failure::node_end(NodeRef::IfStmt(s)),
            message: format!(
                "\"if...else if\" chain with identical conditions (lines {prev} and {line})"
            ),
            ..Failure::default()
        });
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut c = Checker::new(pass);
    for file in pass.files() {
        c.on_file(file);
    }
    c.into_failures()
}
