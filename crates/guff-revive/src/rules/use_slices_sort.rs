//! `use-slices-sort` — suggest `slices` package over `sort` helpers.

use guff::ast::{Expr, Ident, SelectorExpr};
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;
use crate::util::go_version_at_least;

/// `slices` came with Go 1.21.
pub fn applies(pass: &Pass<'_>) -> bool {
    go_version_at_least(pass, 1, 21)
}

pub struct Checker {
    /// Span of the last reported call, whose sub-tree is skipped.
    skip: (i64, i64),
    failures: Vec<Failure>,
}

impl Checker {
    pub fn new() -> Self {
        Self {
            skip: (0, 0),
            failures: Vec::new(),
        }
    }

    pub fn visit(&mut self, n: NodeRef<'_>) {
        let NodeRef::CallExpr(call) = n else {
            return;
        };
        let pos = call.fun.pos().0;
        if self.skip.0 <= pos && pos < self.skip.1 {
            return;
        }
        if let Some((sort_method, slices_method)) = sort_replacement(&call.fun) {
            self.failures.push(Failure {
                rule: "use-slices-sort",
                pos: pos as u32,
                end: crate::failure::node_end(n),
                message: format!("replace sort.{sort_method} by slices.{slices_method}"),
                ..Failure::default()
            });
            // "return nil": a sort inside the less function is not reported.
            self.skip = (pos, call.end().0);
        }
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    if !applies(pass) {
        return Vec::new();
    }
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


fn sort_replacement(fun: &Expr) -> Option<(&str, &'static str)> {
    let Expr::SelectorExpr(SelectorExpr { x, sel, .. }) = fun else {
        return None;
    };
    if !matches!(&**x, Expr::Ident(Ident { name, .. }) if name == "sort") {
        return None;
    }
    let method = sel.name.as_str();
    match method {
        "Float64s" | "Ints" | "Strings" => Some((method, "Sort")),
        "Slice" | "Sort" => Some((method, "SortFunc")),
        "SliceStable" | "Stable" => Some((method, "SortStableFunc")),
        "Float64sAreSorted" | "IntsAreSorted" | "StringsAreSorted" => Some((method, "IsSorted")),
        "IsSorted" | "SliceIsSorted" => Some((method, "IsSortedFunc")),
        _ => None,
    }
}
