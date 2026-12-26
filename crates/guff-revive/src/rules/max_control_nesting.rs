//! `max-control-nesting` — restrict maximum nesting of control structures (default 5).
//!
//! Port of revive v1.17.1 `rule/max_control_nesting.go`.

use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;

const DEFAULT_MAX_NESTING: i64 = 5;

/// `Configure`: `arguments[0]` is the limit, 5 when there is none.
fn max_nesting(pass: &Pass<'_>) -> i64 {
    crate::config::rule_arg_int(pass, "max-control-nesting", 0).unwrap_or(DEFAULT_MAX_NESTING)
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let max = max_nesting(pass);
    let mut failures = Vec::new();
    for file in pass.files() {
        Walker::new(max, &mut failures).walk(NodeRef::File(file));
    }
    failures
}

struct Walker<'f> {
    max: i64,
    nesting: i64,
    /// `lastCtrlStmt`, where the failure is reported: (pos, end). The last one
    /// *entered*, so after an inner statement it still points at that one.
    last_ctrl: Option<(u32, u32)>,
    failures: &'f mut Vec<Failure>,
}

impl<'f> Walker<'f> {
    fn new(max: i64, failures: &'f mut Vec<Failure>) -> Self {
        Self {
            max,
            nesting: 0,
            last_ctrl: None,
            failures,
        }
    }

    fn walk(&mut self, n: NodeRef<'_>) {
        walk::inspect(n, |n| n.is_none_or(|n| self.visit(n)));
    }

    /// The level is checked on entering a node, so an empty block beyond the
    /// limit is reported as well.
    fn visit(&mut self, n: NodeRef<'_>) -> bool {
        if self.nesting > self.max {
            if let Some((pos, end)) = self.last_ctrl {
                self.failures.push(Failure {
                    rule: "max-control-nesting",
                    pos,
                    end: Some(end),
                    message: format!("control flow nesting exceeds {}", self.max),
                    ..Failure::default()
                });
            }
            return false;
        }
        match n {
            // Neither the init statement nor the condition is walked.
            NodeRef::IfStmt(s) => {
                self.enter(n, s.if_.0);
                self.walk_controlled(NodeRef::BlockStmt(&s.body));
                if let Some(e) = &s.else_ {
                    self.walk_controlled(walk::stmt_ref(e));
                }
            }
            // `for … range` is not a nesting level: upstream has no case for it.
            NodeRef::ForStmt(s) => {
                self.enter(n, s.for_.0);
                self.walk_controlled(NodeRef::BlockStmt(&s.body));
            }
            NodeRef::CaseClause(c) => {
                self.enter(n, c.case.0);
                for s in &c.body {
                    self.walk_controlled(walk::stmt_ref(s));
                }
            }
            NodeRef::CommClause(c) => {
                self.enter(n, c.case.0);
                for s in &c.body {
                    self.walk_controlled(walk::stmt_ref(s));
                }
            }
            NodeRef::FuncLit(f) => {
                Walker::new(self.max, self.failures).walk(NodeRef::BlockStmt(&f.body));
            }
            _ => return true,
        }
        false
    }

    fn enter(&mut self, n: NodeRef<'_>, pos: i64) {
        self.last_ctrl = Some((pos as u32, guff::commentmap::node_end(n).0 as u32));
    }

    fn walk_controlled(&mut self, n: NodeRef<'_>) {
        self.nesting += 1;
        self.walk(n);
        self.nesting -= 1;
    }
}
