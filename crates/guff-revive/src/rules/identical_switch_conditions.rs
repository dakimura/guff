//! `identical-switch-conditions` — warn on duplicate conditions in untagged switch statements.
//!
//! Port of revive v1.17.1 `rule/identical_switch_conditions.go`. Only function
//! declarations' bodies are walked, and of an untagged switch only its clauses.

use std::collections::HashMap;

use guff::ast::{Decl, File, Stmt, SwitchStmt};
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
            Some(NodeRef::SwitchStmt(sw)) if sw.tag.is_none() => {
                self.check_switch(sw);
                false
            }
            _ => true,
        });
    }

    fn check_switch(&mut self, sw: &SwitchStmt) {
        let mut lines: HashMap<String, usize> = HashMap::new();
        for stmt in &sw.body.list {
            let Stmt::CaseClause(case) = stmt else {
                continue;
            };
            let line = line_of(self.pass, case.case.0);
            for expr in &case.list {
                // A repeat moves the recorded line: a third clause is reported
                // against the second.
                if let Some(prev) = lines.insert(expr_gofmt(expr), line) {
                    self.failures.push(Failure {
                        rule: "identical-switch-conditions",
                        pos: case.case.0 as u32,
                        end: crate::failure::node_end(NodeRef::CaseClause(case)),
                        message: format!("case clause at line {prev} has the same condition"),
                        ..Failure::default()
                    });
                }
            }
            self.walk(NodeRef::CaseClause(case));
        }
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut c = Checker::new(pass);
    for file in pass.files() {
        c.on_file(file);
    }
    c.into_failures()
}
