//! `get-return` — warn on getter-like functions that return nothing.

use guff::ast::{Expr, FuncType};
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
        let NodeRef::FuncDecl(f) = n else {
            return;
        };
        if !is_getter(&f.name.name) {
            return;
        }
        if has_results(&f.ty) {
            return;
        }
        if is_http_handler(&f.ty) {
            return;
        }
        self.failures.push(Failure {
            rule: "get-return",
            pos: f.ty.func.0 as u32,
            end: crate::failure::node_end(NodeRef::FuncDecl(f)),
            message: format!(
                "function '{}' seems to be a getter but it does not return any result",
                f.name.name
            ),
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

/// The prefix is compared case-insensitively (`getBar`, `GETBar`), and what
/// follows it only has to not be a lowercase ASCII letter: `Get_x` is a getter.
fn is_getter(name: &str) -> bool {
    let Some(prefix) = name.get(..3) else {
        return false;
    };
    prefix.eq_ignore_ascii_case("get")
        && name.as_bytes().get(3).is_some_and(|c| !c.is_ascii_lowercase())
}

fn has_results(ty: &FuncType) -> bool {
    ty.results.as_ref().is_some_and(|r| !r.list.is_empty())
}

fn is_http_handler(ty: &FuncType) -> bool {
    let Some(params) = &ty.params else {
        return false;
    };
    let types = param_type_names(params);
    types.len() >= 2 && types[0] == "http.ResponseWriter" && types[1] == "*http.Request"
}

fn param_type_names(params: &guff::ast::FieldList) -> Vec<String> {
    let mut out = Vec::new();
    for field in &params.list {
        let Some(ty) = &field.ty else {
            continue;
        };
        let n = field.names.len().max(1);
        let name = type_name(ty);
        for _ in 0..n {
            out.push(name.clone());
        }
    }
    out
}

fn type_name(expr: &Expr) -> String {
    match expr {
        Expr::Ident(id) => id.name.clone(),
        Expr::SelectorExpr(sel) => format!("{}.{}", type_name(&sel.x), sel.sel.name),
        Expr::StarExpr(star) => format!("*{}", type_name(&star.x)),
        _ => String::new(),
    }
}
