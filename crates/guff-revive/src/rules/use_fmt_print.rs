//! `use-fmt-print` — suggest `fmt.Fprint*` instead of built-in `print`/`println`.
//!
//! Port of revive v1.17.1 `rule/use_fmt_print.go`. Its visitor returns nil for
//! every call other than a built-in `print`/`println`, so what is inside such a
//! call — an argument, or the body of `func() { … }()` — is never visited. A
//! node-at-a-time visitor cannot prune, so the rule walks the file itself.

use guff::ast::{CallExpr, Decl, Expr, File};
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::astfmt::expr_gofmt;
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

    pub fn on_file(&mut self, file: &File) {
        check_file(file, &mut self.failures);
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

fn check_file(file: &File, failures: &mut Vec<Failure>) {
    // `analyzeRedefinitions(file.AST.Decls)`: this file's functions only.
    let redefines = |name: &str| {
        file.decls.iter().any(|decl| {
            matches!(decl, Decl::FuncDecl(f) if f.recv.is_none() && f.name.name == name)
        })
    };
    let redefines_print = redefines("print");
    let redefines_println = redefines("println");
    walk::inspect(NodeRef::File(file), |n| {
        let Some(NodeRef::CallExpr(call)) = n else {
            return true;
        };
        // `ce.Fun.(*ast.Ident)`: `(println)(x)` is not a match.
        let Expr::Ident(id) = &*call.fun else {
            return false;
        };
        match id.name.as_str() {
            "print" if !redefines_print => {}
            "println" if !redefines_println => {}
            _ => return false,
        }
        failures.push(failure(call, &id.name));
        true
    });
}

fn failure(call: &CallExpr, builtin: &str) -> Failure {
    let args = call.args.iter().map(expr_gofmt).collect::<Vec<_>>().join(", ");
    Failure {
        rule: "use-fmt-print",
        pos: call.fun.pos().0 as u32,
        end: crate::failure::node_end(NodeRef::CallExpr(call)),
        message: format!(
            "avoid using built-in function \"{builtin}\", replace it by \"fmt.F{builtin}(os.Stderr, {args})\""
        ),
        ..Failure::default()
    }
}
