//! `useless-break` — warn on redundant `break` at the end of switch/select cases.
//!
//! Port of revive v1.17.1 `rule/useless_break.go`. `inLoopBody` is one flag on
//! the visitor, not a depth: a loop sets it and clears it on the way out, so
//! what follows an inner loop reads as outside any loop, and a function literal
//! in a loop body reads as inside it. Only a loop's body is walked, and nothing
//! inside a case clause is.

use guff::ast::Stmt;
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut v = Visitor {
        in_loop_body: false,
        failures: Vec::new(),
    };
    for file in pass.files() {
        v.in_loop_body = false;
        v.walk(NodeRef::File(file));
    }
    v.failures
}

struct Visitor {
    in_loop_body: bool,
    failures: Vec<Failure>,
}

impl Visitor {
    fn walk(&mut self, node: NodeRef<'_>) {
        walk::inspect(node, |n| n.is_none_or(|n| self.visit(n)));
    }

    fn visit(&mut self, n: NodeRef<'_>) -> bool {
        let body = match n {
            NodeRef::ForStmt(s) => &s.body,
            NodeRef::RangeStmt(s) => &s.body,
            NodeRef::CommClause(c) => {
                self.inspect_case_statement(&c.body);
                return false;
            }
            NodeRef::CaseClause(c) => {
                self.inspect_case_statement(&c.body);
                return false;
            }
            _ => return true,
        };
        self.in_loop_body = true;
        self.walk(NodeRef::BlockStmt(body));
        self.in_loop_body = false;
        false
    }

    fn inspect_case_statement(&mut self, body: &[Stmt]) {
        let Some(last @ Stmt::BranchStmt(b)) = body.last() else {
            return;
        };
        if b.tok != Token::BREAK || b.label.is_some() {
            return;
        }
        let mut msg = "useless break in case clause".to_string();
        if self.in_loop_body {
            msg.push_str(" (WARN: this break statement affects this switch or select statement and not the loop enclosing it)");
        }
        self.failures.push(Failure {
            rule: "useless-break",
            pos: last.pos().0 as u32,
            end: Some(last.end().0 as u32),
            message: msg,
            ..Failure::default()
        });
    }
}
