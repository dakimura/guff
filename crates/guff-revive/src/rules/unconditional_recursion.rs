//! `unconditional-recursion` — warn on recursive calls not guarded by control flow.
//!
//! Port of revive v1.17.1 `rule/unconditional_recursion.go`. The visitor goes
//! everywhere except into conditional statements, which only tell it whether
//! control may leave the function there; that is one flag for the whole
//! function, never reset.

use guff::ast::{BlockStmt, Decl, Expr, FuncDecl};
use guff::walk::{self, expr_ref, stmt_ref, NodeRef};
use guff_analysis::Pass;

use super::deep_exit::is_call_to_exit_function;
use crate::failure::Failure;
use crate::util::is_ident;

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut failures = Vec::new();
    for file in pass.files() {
        for decl in &file.decls {
            if let Decl::FuncDecl(f) = decl {
                check_func_decl(f, &mut failures);
            }
        }
    }
    failures
}

fn check_func_decl(f: &FuncDecl, failures: &mut Vec<Failure>) {
    let Some(body) = &f.body else {
        return;
    };
    // Upstream distinguishes **three** cases, not two:
    //
    //     case n.Recv == nil:                    rec = nil
    //     case … len(n.Recv.List[0].Names) < 1:  rec = &ast.Ident{Name: "_"}
    //     default:                               rec = n.Recv.List[0].Names[0]
    //
    // and `funcDesc.equal` treats nil and non-nil as different. guff collapsed
    // the middle case into `None`, so a method with an **unnamed receiver**
    // looked like a free function and a bare call to the package function of
    // the same name became "unconditional recursion". telegraf's
    // `func (*configurationOriginal) normalizeInputDatatype(…)` ends with
    // `return normalizeInputDatatype(dataType)` — the free function, not
    // itself — three times over.
    let receiver = f.recv.as_ref().map(|recv| {
        recv.list
            .first()
            .and_then(|field| field.names.first().map(|id| id.name.clone()))
            .unwrap_or_else(|| "_".to_string())
    });
    let mut v = Visitor {
        receiver,
        name: &f.name.name,
        seen_conditional_exit: false,
        in_go: false,
        failures,
    };
    v.walk(NodeRef::BlockStmt(body));
}

struct Visitor<'a> {
    receiver: Option<String>,
    name: &'a str,
    seen_conditional_exit: bool,
    in_go: bool,
    failures: &'a mut Vec<Failure>,
}

impl Visitor<'_> {
    fn walk(&mut self, node: NodeRef<'_>) {
        walk::inspect(node, |n| n.is_none_or(|n| self.visit(n)));
    }

    fn visit(&mut self, n: NodeRef<'_>) -> bool {
        match n {
            NodeRef::CallExpr(call) => {
                for arg in &call.args {
                    self.walk(expr_ref(arg));
                }
                let (receiver, name) = match &*call.fun {
                    Expr::Ident(id) => (None, &id.name),
                    Expr::SelectorExpr(sel) => match &*sel.x {
                        Expr::Ident(id) => (Some(&id.name), &sel.sel.name),
                        _ => return false,
                    },
                    Expr::FuncLit(lit) => {
                        self.walk(NodeRef::BlockStmt(&lit.body));
                        return false;
                    }
                    _ => return true,
                };
                if !self.seen_conditional_exit
                    && self.name == name
                    && self.receiver.as_ref() == receiver
                {
                    self.failures.push(Failure {
                        rule: "unconditional-recursion",
                        pos: call.fun.pos().0 as u32,
                        end: crate::failure::node_end(n),
                        message: "unconditional recursive call".into(),
                        ..Failure::default()
                    });
                }
                false
            }
            NodeRef::IfStmt(s) => {
                self.update(&s.body);
                if let Some(e) = &s.else_ {
                    self.update_with(stmt_ref(e));
                }
                false
            }
            NodeRef::SelectStmt(s) => self.update(&s.body),
            NodeRef::RangeStmt(s) => self.update(&s.body),
            NodeRef::TypeSwitchStmt(s) => self.update(&s.body),
            NodeRef::SwitchStmt(s) => self.update(&s.body),
            NodeRef::GoStmt(g) => {
                self.in_go = true;
                self.walk(NodeRef::CallExpr(&g.call));
                self.in_go = false;
                false
            }
            // An unconditional loop is walked, a conditional one is not even
            // searched for an exit.
            NodeRef::ForStmt(s) => s.cond.is_none(),
            NodeRef::FuncLit(_) => self.in_go,
            _ => true,
        }
    }

    fn update(&mut self, body: &BlockStmt) -> bool {
        self.update_with(NodeRef::BlockStmt(body));
        false
    }

    fn update_with(&mut self, node: NodeRef<'_>) {
        if !self.seen_conditional_exit {
            self.seen_conditional_exit = has_control_exit(node);
        }
    }
}

/// Whether anything below `node` is an exit, function literals included. A
/// `break` or a `goto` is not one.
fn has_control_exit(node: NodeRef<'_>) -> bool {
    let mut found = false;
    walk::inspect(node, |n| {
        if let Some(n) = n {
            found = found || is_exit(n);
        }
        !found
    });
    found
}

fn is_exit(n: NodeRef<'_>) -> bool {
    match n {
        NodeRef::ReturnStmt(_) => true,
        NodeRef::CallExpr(call) => {
            if is_ident(&call.fun, "panic") {
                return true;
            }
            let Expr::SelectorExpr(sel) = &*call.fun else {
                return false;
            };
            let Expr::Ident(pkg) = &*sel.x else {
                return false;
            };
            is_call_to_exit_function(&pkg.name, &sel.sel.name, call)
        }
        _ => false,
    }
}
