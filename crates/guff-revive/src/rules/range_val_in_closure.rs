//! `range-val-in-closure` — warn when loop variables are captured by goroutine/defer closures.

use guff::ast::{Expr, File, ForStmt, Stmt};
use guff::walk::{self, expr_ref, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;
use crate::util::{go_version_at_least, parser_obj};

/// Upstream bails out on `file.Pkg.IsAtLeastGoVersion(lint.Go122)`: since Go
/// 1.22 each iteration gets its own copy of the loop variable, so capturing it
/// is no longer a bug.
pub fn applies(pass: &Pass<'_>) -> bool {
    !go_version_at_least(pass, 1, 22)
}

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
        match n {
            NodeRef::RangeStmt(r) => {
                let vars = [&r.key, &r.value].into_iter().flatten().collect();
                self.check_loop(r.body.list.last(), vars);
            }
            NodeRef::ForStmt(f) => {
                self.check_loop(f.body.list.last(), post_vars(f));
            }
            _ => {}
        }
    }

    fn check_loop(&mut self, last: Option<&Stmt>, vars: Vec<&Expr>) {
        let call = match last {
            Some(Stmt::GoStmt(g)) => &g.call,
            Some(Stmt::DeferStmt(d)) => &d.call,
            _ => return,
        };
        let Expr::FuncLit(lit) = &*call.fun else {
            return;
        };
        let pos = lit.body.lbrace.0;
        let mut files = self.pass.files().iter();
        let Some(file) = files.find(|f| (f.file_start.0..f.file_end.0).contains(&pos)) else {
            return;
        };
        let vars: Vec<i64> = vars
            .into_iter()
            .filter_map(|e| match e {
                Expr::Ident(id) => parser_obj(self.pass, file, id),
                _ => None,
            })
            .collect();
        if vars.is_empty() {
            return;
        }
        let body = NodeRef::BlockStmt(&lit.body);
        inspect_body(self.pass, file, body, &vars, &mut self.failures);
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    if !applies(pass) {
        return Vec::new();
    }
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

/// The variables a `for` loop's post statement changes.
fn post_vars(f: &ForStmt) -> Vec<&Expr> {
    match f.post.as_deref() {
        Some(Stmt::AssignStmt(a)) => a.lhs.iter().collect(),
        Some(Stmt::IncDecStmt(i)) => vec![&i.x],
        _ => Vec::new(),
    }
}

/// `id.Obj` is what upstream compares, so a shadowing declaration or a field
/// of the same name is not the loop variable.
fn inspect_body(
    pass: &Pass<'_>,
    file: &File,
    node: NodeRef<'_>,
    vars: &[i64],
    failures: &mut Vec<Failure>,
) {
    walk::inspect(node, |n| {
        match n {
            // The key of a composite literal's element is not checked.
            Some(NodeRef::KeyValueExpr(kv)) => {
                inspect_body(pass, file, expr_ref(&kv.value), vars, failures);
                return false;
            }
            Some(NodeRef::Ident(id))
                if parser_obj(pass, file, id).is_some_and(|o| vars.contains(&o)) =>
            {
                failures.push(Failure {
                    rule: "range-val-in-closure",
                    pos: id.name_pos.0 as u32,
                    message: format!("loop variable {} captured by func literal", id.name),
                    ..Failure::default()
                });
            }
            _ => {}
        }
        true
    });
}
