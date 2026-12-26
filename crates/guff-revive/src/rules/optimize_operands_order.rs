//! `optimize-operands-order` — suggest swapping boolean operands for cheaper evaluation.

use guff::ast::{BinaryExpr, Expr, File};
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::astfmt::expr_gofmt;
use crate::failure::Failure;

pub struct Checker<'a> {
    pass: &'a Pass<'a>,
    /// The file being walked, for `ident.Obj`.
    file: Option<&'a File>,
    failures: Vec<Failure>,
}

impl<'a> Checker<'a> {
    pub fn new(pass: &'a Pass<'a>) -> Self {
        Self {
            pass,
            file: None,
            failures: Vec::new(),
        }
    }

    pub fn visit(&mut self, n: NodeRef<'a>) {
        let bin = match n {
            NodeRef::File(file) => {
                self.file = Some(file);
                return;
            }
            NodeRef::BinaryExpr(bin) if matches!(bin.op, Token::LAND | Token::LOR) => bin,
            _ => return,
        };
        if !self.has_call(&bin.x) || self.has_call(&bin.y) {
            return;
        }
        let swapped = Expr::BinaryExpr(BinaryExpr {
            x: bin.y.clone(),
            op_pos: bin.op_pos,
            op: bin.op,
            y: bin.x.clone(),
            id: bin.id,
        });
        self.failures.push(Failure {
            rule: "optimize-operands-order",
            pos: bin.x.pos().0 as u32,
            end: crate::failure::node_end(n),
            message: format!(
                "for better performance '{}' might be rewritten as '{}'",
                expr_gofmt(&Expr::BinaryExpr(bin.clone())),
                expr_gofmt(&swapped)
            ),
            ..Failure::default()
        });
    }

    /// `astutils.SeekNode(expr, isCaller)`: any call anywhere below `expr`,
    /// function literals included, except the built-in `len` — which is
    /// `ident.Obj == nil`, so also a `len` declared in another file.
    fn has_call(&self, expr: &Expr) -> bool {
        let mut found = false;
        walk::preorder(walk::expr_ref(expr), |n| {
            if let NodeRef::CallExpr(call) = n {
                found = match &*call.fun {
                    Expr::Ident(id) if id.name == "len" => self
                        .file
                        .is_some_and(|file| crate::util::parser_obj(self.pass, file, id).is_some()),
                    _ => true,
                };
            }
            !found
        });
        found
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut failures = Vec::new();
    for file in pass.files() {
        let mut c = Checker::new(pass);
        walk::inspect(NodeRef::File(file), |n| {
            if let Some(n) = n {
                c.visit(n);
            }
            true
        });
        failures.extend(c.into_failures());
    }
    failures
}
