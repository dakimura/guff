//! `identical-switch-branches` — warn on tagged switch statements with identical case bodies.

use std::collections::HashMap;

use guff::ast::{BranchStmt, CaseClause, Decl, File, Stmt, SwitchStmt};
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::astfmt::stmts_fmt;
use crate::config;
use crate::settings::RuleArgument;
use crate::failure::Failure;
use crate::util::line_of;

pub struct Checker<'a> {
    pass: &'a Pass<'a>,
    failures: Vec<Failure>,
    allow_identical_default: bool,
}

/// revive v1.17.0 `Configure`: `allow-identical-default` (any spelling
/// `isRuleOption` accepts) in a map as the first argument.
fn allow_identical_default(pass: &Pass<'_>) -> bool {
    let args = config::rule_arguments(pass, "identical-switch-branches");
    let Some(RuleArgument::Map(map)) = args.first() else {
        return false;
    };
    map.iter().any(|(k, v)| {
        config::is_rule_option(k, "allowIdenticalDefault")
            && matches!(v, RuleArgument::String(s) if s == "true")
    })
}

impl<'a> Checker<'a> {
    pub fn new(pass: &'a Pass<'a>) -> Self {
        Self {
            pass,
            failures: Vec::new(),
            allow_identical_default: allow_identical_default(pass),
        }
    }

    /// revive v1.17.1 walks function declarations' bodies only, and of a tagged
    /// switch only the bodies of the clauses that do not fall through.
    pub fn on_file(&mut self, file: &File) {
        for decl in &file.decls {
            if let Decl::FuncDecl(f) = decl {
                if let Some(body) = &f.body {
                    self.walk(NodeRef::BlockStmt(body));
                }
            }
        }
    }

    fn walk(&mut self, n: NodeRef<'_>) {
        walk::inspect(n, |n| match n {
            Some(NodeRef::SwitchStmt(sw)) if sw.tag.is_some() => {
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
            if ends_with_fallthrough(case) {
                continue;
            }
            // The default clause is neither reported nor recorded, so no later
            // clause is reported against it either; it is still walked.
            if !(self.allow_identical_default && case.list.is_empty()) {
                let line = line_of(self.pass, case.case.0);
                // A repeat moves the recorded line: a third clause is reported
                // against the second.
                if let Some(prev) = lines.insert(stmts_fmt(&case.body), line) {
                    self.failures.push(Failure {
                        rule: "identical-switch-branches",
                        pos: sw.switch.0 as u32,
                        end: crate::failure::node_end(NodeRef::SwitchStmt(sw)),
                        message: format!(
                            "\"switch\" with identical branches (lines {prev} and {line})"
                        ),
                        ..Failure::default()
                    });
                }
            }
            for s in &case.body {
                self.walk(walk::stmt_ref(s));
            }
        }
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut c = Checker::new(pass);
    for file in pass.files() {
        c.on_file(file);
    }
    c.into_failures()
}

fn ends_with_fallthrough(case: &CaseClause) -> bool {
    let Some(Stmt::BranchStmt(BranchStmt { tok, .. })) = case.body.last() else {
        return false;
    };
    *tok == Token::FALLTHROUGH
}
