//! `nested-structs` — warn on struct types nested inside other structs.

use guff::ast::Expr;
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;

pub struct Checker {
    failures: Vec<Failure>,
}

impl Checker {
    pub fn new() -> Self {
        Self {
            failures: Vec::new(),
        }
    }

    pub fn visit(&mut self, n: NodeRef<'_>) {
                    let NodeRef::StructType(st) = n else { return; };
                    for field in &st.fields.list {
                        if let Some(ty) = &field.ty {
                            check_field_type(ty, &mut self.failures);
                        }
                    }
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


/// Upstream's `lintStruct` walk over a struct's fields: a struct type
/// anywhere in a field's type — behind a pointer, in a func signature, as a
/// type argument — is reported, except under a `chan` or `map`, and an array
/// is reported (at its `[`) only when its element is a struct type as written,
/// parentheses included. The walk does not descend into what it reports.
fn check_field_type(ty: &Expr, failures: &mut Vec<Failure>) {
    walk::inspect(walk::expr_ref(ty), |n| match n {
        Some(NodeRef::StructType(st)) => {
            failures.push(Failure {
                rule: "nested-structs",
                pos: st.struct_.0 as u32,
                end: crate::failure::node_end(NodeRef::StructType(st)),
                message: "no nested structs are allowed".into(),
                ..Failure::default()
            });
            false
        }
        Some(NodeRef::ArrayType(at)) => {
            if matches!(&*at.elt, Expr::StructType(_)) {
                failures.push(Failure {
                    rule: "nested-structs",
                    pos: at.lbrack.0 as u32,
                    end: crate::failure::node_end(NodeRef::ArrayType(at)),
                    message: "no nested structs are allowed".into(),
                    ..Failure::default()
                });
            }
            false
        }
        Some(NodeRef::ChanType(_) | NodeRef::MapType(_)) => false,
        _ => true,
    });
}
