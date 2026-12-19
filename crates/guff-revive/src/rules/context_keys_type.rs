//! `context-keys-type` — disallow basic types as `context.WithValue` keys.

use guff::ast::CallExpr;
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;
use guff_types::arena::TypeData;
use guff_types::basic::BasicKind;

use crate::failure::Failure;
use crate::util::{is_pkg_dot_name, type_of};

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

    pub fn visit(&mut self, n: NodeRef<'_>) {
                    let NodeRef::CallExpr(call) = n else { return; };
                    check_call(self.pass, call, &mut self.failures);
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


fn check_call(pass: &Pass<'_>, call: &CallExpr, failures: &mut Vec<Failure>) {
    if !is_pkg_dot_name(&call.fun, "context", "WithValue") || call.args.len() != 3 {
        return;
    }
    let Some(typ) = type_of(pass, &call.args[1]) else {
        return;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    // Upstream checks the key's type itself (`go/types`), not its underlying
    // type — `type testKey string` is the recommended pattern and must pass.
    let resolved = guff_types::alias::unalias_readonly(&artifacts.types, typ);
    let TypeData::Basic(b) = artifacts.types.get(resolved) else {
        return;
    };
    if b.kind() == BasicKind::Invalid {
        return;
    }
    failures.push(Failure {
        rule: "context-keys-type",
        // Upstream's node is the whole `context.WithValue(...)` call, not the
        // key argument.
        pos: call.pos().0 as u32,
        message: format!(
            "should not use basic type {} as key in context.WithValue",
            crate::util::type_string(pass, typ)
        ),
        end: Some(call.end().0 as u32),
        ..Failure::default()
    });
}
