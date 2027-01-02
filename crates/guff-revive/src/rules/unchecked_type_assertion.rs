//! `unchecked-type-assertion` — warn on unchecked type assertions.

use guff::ast::{
    AssignStmt, Expr, TypeAssertExpr,
};
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::astfmt::expr_gofmt;
use crate::config;
use crate::failure::Failure;
use crate::settings::RuleArgument;
use crate::util::is_ident;

pub struct Checker {
    /// `acceptIgnoredAssertionResult`.
    accept_ignored: bool,
    failures: Vec<Failure>,
}

impl Checker {
    pub fn new(pass: &Pass<'_>) -> Self {
        let args = config::rule_arguments(pass, "unchecked-type-assertion");
        let accept_ignored = matches!(args.first(), Some(RuleArgument::Map(map)) if map.iter().any(|(key, value)| {
            config::is_rule_option(key, "acceptIgnoredAssertionResult")
                && matches!(value, RuleArgument::String(s) if s == "true")
        }));
        Self {
            accept_ignored,
            failures: Vec::new(),
        }
    }

    pub fn visit(&mut self, n: NodeRef<'_>) {
        match n {
            NodeRef::RangeStmt(s) => require_no_type_assert(&s.x, &mut self.failures),
            NodeRef::SwitchStmt(s) => {
                if let Some(tag) = &s.tag {
                    require_no_type_assert(tag, &mut self.failures);
                    require_binary_without_type_assert(tag, &mut self.failures);
                }
            }
            NodeRef::ReturnStmt(r) => {
                for e in &r.results {
                    require_no_type_assert(e, &mut self.failures);
                }
            }
            NodeRef::AssignStmt(a) => handle_assign(a, self.accept_ignored, &mut self.failures),
            NodeRef::IfStmt(i) => {
                if let Expr::BinaryExpr(b) = &i.cond {
                    require_no_type_assert(&b.x, &mut self.failures);
                    require_no_type_assert(&b.y, &mut self.failures);
                }
            }
            NodeRef::CaseClause(c) => {
                for e in &c.list {
                    require_no_type_assert(e, &mut self.failures);
                    require_binary_without_type_assert(e, &mut self.failures);
                }
            }
            NodeRef::SendStmt(s) => require_no_type_assert(&s.value, &mut self.failures),
            _ => {}
        }
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut c = Checker::new(pass);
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

fn is_type_switch(e: &TypeAssertExpr) -> bool {
    e.ty.is_none()
}

fn add_failure(e: &TypeAssertExpr, why: &str, failures: &mut Vec<Failure>) {
    failures.push(Failure {
        rule: "unchecked-type-assertion",
        pos: e.x.pos().0 as u32,
        end: crate::failure::node_end(guff::walk::NodeRef::TypeAssertExpr(e)),
        // Upstream prints the assertion itself: "…unchecked in v.(int) - …".
        message: format!(
            "type cast result is unchecked in {} - {why}",
            expr_gofmt(&Expr::TypeAssertExpr(e.clone()))
        ),
        ..Failure::default()
    });
}

fn require_no_type_assert(expr: &Expr, failures: &mut Vec<Failure>) {
    let Expr::TypeAssertExpr(e) = expr else {
        return;
    };
    if !is_type_switch(e) {
        add_failure(e, "type assertion will panic if not matched", failures);
    }
}

fn require_binary_without_type_assert(expr: &Expr, failures: &mut Vec<Failure>) {
    let Expr::BinaryExpr(b) = expr else {
        return;
    };
    require_no_type_assert(&b.x, failures);
    require_no_type_assert(&b.y, failures);
}

fn handle_assign(assign: &AssignStmt, accept_ignored: bool, failures: &mut Vec<Failure>) {
    if assign.rhs.is_empty() {
        return;
    }
    let Expr::TypeAssertExpr(e) = &assign.rhs[0] else {
        return;
    };
    if is_type_switch(e) {
        return;
    }
    if assign.lhs.len() == 1 {
        add_failure(e, "type assertion will panic if not matched", failures);
    } else if assign.lhs.len() == 2 && !accept_ignored && is_ident(&assign.lhs[1], "_") {
        add_failure(e, "type assertion result ignored", failures);
    }
}
