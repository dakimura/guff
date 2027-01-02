//! `call-to-gc` — warn on explicit calls to the garbage collector.

use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;
use crate::util::is_pkg_dot_name;

pub struct Checker {
    /// Span of the last call whose sub-tree is skipped.
    skip: (i64, i64),
    failures: Vec<Failure>,
}

impl Checker {
    pub fn new() -> Self {
        Self {
            skip: (0, 0),
            failures: Vec::new(),
        }
    }

    pub fn visit(&mut self, n: NodeRef<'_>) {
        let NodeRef::CallExpr(call) = n else {
            return;
        };
        let pos = call.fun.pos().0;
        if self.skip.0 <= pos && pos < self.skip.1 {
            return;
        }
        if !is_pkg_dot_name(&call.fun, "runtime", "GC") {
            // "return nil": nothing inside any other call is looked at.
            self.skip = (pos, call.end().0);
            return;
        }
        self.failures.push(Failure {
            rule: "call-to-gc",
            pos: pos as u32,
            end: crate::failure::node_end(n),
            message: "explicit call to the garbage collector".into(),
            ..Failure::default()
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

