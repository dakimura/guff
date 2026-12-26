//! `unexported-naming` — warn when local symbols use exported (uppercase) names.

use guff::ast::{BlockStmt, Decl, Expr, File, FuncType, Ident, Spec};
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;
use crate::util::is_exported_ident;

pub struct Checker {
    failures: Vec<Failure>,
}

impl Checker {
    pub fn new() -> Self {
        Self {
            failures: Vec::new(),
        }
    }

    pub fn on_file(&mut self, file: &File) {
        self.walk(NodeRef::File(file));
    }

    fn walk(&mut self, node: NodeRef<'_>) {
        walk::inspect(node, |n| n.is_none_or(|n| self.visit(n)));
    }

    fn visit(&mut self, n: NodeRef<'_>) -> bool {
        match n {
            NodeRef::FuncDecl(f) => self.function(&f.ty, f.body.as_ref()),
            NodeRef::FuncLit(f) => self.function(&f.ty, Some(&f.body)),
            // An assignment that declares nothing is not looked into: a
            // function literal on its right-hand side is out of sight.
            NodeRef::AssignStmt(a) => {
                if a.tok != Some(Token::DEFINE) {
                    return false;
                }
                for lhs in &a.lhs {
                    if let Expr::Ident(id) = lhs {
                        lint_ident(id, &mut self.failures);
                    }
                }
                true
            }
            // Upstream only reaches value declarations through `*ast.DeclStmt`,
            // i.e. `var`/`const` *inside a function body*: package-level ones are
            // the exported API and are none of this rule's business. It also looks
            // at `gd.Specs[0]` alone, so `var ( A = 1; B = 2 )` in a body reports A
            // and stays quiet about B.
            NodeRef::DeclStmt(ds) => {
                let Decl::GenDecl(gd) = &ds.decl else {
                    return false;
                };
                let Some(Spec::ValueSpec(vs)) = gd.specs.first() else {
                    return false;
                };
                for id in &vs.names {
                    lint_ident(id, &mut self.failures);
                }
                true
            }
            _ => true,
        }
    }

    /// `lintFunction`: the names of the signature, then the body and nothing
    /// else of the function.
    fn function(&mut self, ty: &FuncType, body: Option<&BlockStmt>) -> bool {
        lint_fields(&ty.params, &mut self.failures);
        lint_fields(&ty.results, &mut self.failures);
        if let Some(body) = body {
            self.walk(NodeRef::BlockStmt(body));
        }
        false
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut c = Checker::new();
    for file in pass.files() {
        c.on_file(file);
    }
    c.into_failures()
}

fn lint_fields(fields: &Option<guff::ast::FieldList>, failures: &mut Vec<Failure>) {
    let Some(fields) = fields else {
        return;
    };
    for field in &fields.list {
        for id in &field.names {
            lint_ident(id, failures);
        }
    }
}

fn lint_ident(id: &Ident, failures: &mut Vec<Failure>) {
    if is_exported_ident(&id.name) {
        failures.push(Failure {
            rule: "unexported-naming",
            pos: id.name_pos.0 as u32,
            message: format!(
                "the symbol {} is local, its name should start with a lowercase letter",
                id.name
            ),
            ..Failure::default()
        });
    }
}
