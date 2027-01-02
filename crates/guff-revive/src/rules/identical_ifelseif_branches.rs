//! `identical-ifelseif-branches` — warn on if/else-if chains with identical branches.
//!
//! Port of revive v1.17.1 `rule/identical_ifelseif_branches.go`. Only function
//! declarations' bodies are walked, and of a chain only its branches.

use std::collections::HashMap;

use guff::ast::{Decl, Expr, File, IfStmt, Stmt};
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::astfmt::{block_fmt, stmt_fmt};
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
        // `w.branches`: each branch's text and first line.
        let mut branches: Vec<(String, usize)> = Vec::new();
        // The failure's node, `w.branches[0]`: the first branch added, which
        // skips an `if` with an init statement.
        let mut first: Option<(u32, u32)> = None;
        let mut has_complex_condition = false;
        let mut s = start;
        loop {
            self.walk(NodeRef::BlockStmt(&s.body));
            // A branch behind an init statement may read a new variable.
            if s.init.is_none() {
                // `addBranch` resets the chain when it adds the first branch,
                // forgetting the conditions before it.
                has_complex_condition &= first.is_some();
                first.get_or_insert((s.body.lbrace.0 as u32, s.body.end().0 as u32));
                branches.push((block_fmt(&s.body), line_of(self.pass, s.body.lbrace.0)));
            }
            has_complex_condition |= has_call(&s.cond);
            match s.else_.as_deref() {
                Some(Stmt::IfStmt(next)) => s = next,
                Some(other) => {
                    has_complex_condition &= first.is_some();
                    first.get_or_insert((other.pos().0 as u32, other.end().0 as u32));
                    branches.push((stmt_fmt(other), line_of(self.pass, other.pos().0)));
                    self.walk(walk::stmt_ref(other));
                    break;
                }
                None => break,
            }
        }
        let Some((pos, end)) = first else {
            return;
        };
        let mut lines: HashMap<String, usize> = HashMap::new();
        for (text, line) in branches {
            // A repeat moves the recorded line: a third branch is reported
            // against the second.
            if let Some(prev) = lines.insert(text, line) {
                self.failures.push(Failure {
                    rule: "identical-ifelseif-branches",
                    pos,
                    end: Some(end),
                    message: format!(
                        "\"if...else if\" chain with identical branches (lines {prev} and {line})"
                    ),
                    confidence: has_complex_condition.then_some(0.8),
                    ..Failure::default()
                });
            }
        }
    }
}

/// `isComplexCondition`: a call anywhere below, function literals included.
fn has_call(expr: &Expr) -> bool {
    let mut found = false;
    walk::preorder(walk::expr_ref(expr), |n| {
        found |= matches!(n, NodeRef::CallExpr(_));
        !found
    });
    found
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut c = Checker::new(pass);
    for file in pass.files() {
        c.on_file(file);
    }
    c.into_failures()
}
