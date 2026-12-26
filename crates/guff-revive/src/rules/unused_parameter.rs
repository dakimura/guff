//! `unused-parameter` — warn on unused function parameters.

use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::config::AllowRegex;
use crate::failure::Failure;
use crate::util::{is_blank, NamedUse};

pub struct Checker<'a> {
    pass: &'a Pass<'a>,
    allow: AllowRegex,
    failures: Vec<Failure>,
}

impl<'a> Checker<'a> {
    pub fn new(pass: &'a Pass<'a>) -> Self {
        Self {
            pass,
            allow: AllowRegex::new(pass, "unused-parameter"),
            failures: Vec::new(),
        }
    }

    pub fn visit(&mut self, n: NodeRef<'_>) {
        match n {
            NodeRef::FuncDecl(f) => {
                if let Some(body) = &f.body {
                    if let Some(params) = &f.ty.params {
                        check_func(self.pass, &params.list, body, &self.allow, &mut self.failures);
                    }
                }
            }
            NodeRef::FuncLit(f) => {
                if let Some(params) = &f.ty.params {
                    check_func(self.pass, &params.list, &f.body, &self.allow, &mut self.failures);
                }
            }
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

fn check_func(
    pass: &Pass<'_>,
    params: &[guff::ast::Field],
    body: &guff::ast::BlockStmt,
    allow: &AllowRegex,
    failures: &mut Vec<Failure>,
) {
    let mut unused: Vec<(&str, i64)> = Vec::new();
    for field in params {
        for name in &field.names {
            if is_blank(name) {
                continue;
            }
            unused.push((name.name.as_str(), name.name_pos.0));
        }
    }
    if unused.is_empty() {
        return;
    }
    // A parameter is "used" when an identifier in the body has its object, and
    // a field, a label or a shadowing variable of that name does not. Match each
    // identifier against the handful of parameter names instead of cloning every identifier of the body into a set: on prometheus `./...`
    // that set (a `String` per identifier, SipHash on every insert, rebuilt for
    // each nested `FuncLit`) was half of this rule's CPU. The walk stops
    // descending once every name has been seen, which cannot change the answer.
    let mut used = vec![false; unused.len()];
    let mut left = unused.len();
    let mut uses = NamedUse::new(pass);
    walk::inspect(NodeRef::BlockStmt(body), |n| {
        if left == 0 {
            return false;
        }
        uses.enter(n);
        if let Some(NodeRef::Ident(id)) = n {
            for (seen, (name, pos)) in used.iter_mut().zip(&unused) {
                if !*seen && *name == id.name && uses.is(id, *pos) {
                    *seen = true;
                    left -= 1;
                }
            }
        }
        true
    });
    for ((name, pos), used) in unused.into_iter().zip(used) {
        // Upstream skips the allowed names before it ever looks at whether the
        // parameter is used, so a name the regex accepts is never a finding.
        if allow.allows(name) {
            continue;
        }
        if !used {
            let message = match &allow.configured {
                Some(pattern) => format!(
                    "parameter '{name}' seems to be unused, consider removing or renaming it to match {pattern}"
                ),
                None => format!(
                    "parameter '{name}' seems to be unused, consider removing or renaming it as _"
                ),
            };
            failures.push(Failure {
                rule: "unused-parameter",
                pos: pos as u32,
                message,
                ..Failure::default()
            });
        }
    }
}
