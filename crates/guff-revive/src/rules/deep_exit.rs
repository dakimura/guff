//! `deep-exit` — disallow program exit calls outside `main` / `init`.

use guff::ast::{CallExpr, Expr, FuncDecl};
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;
use crate::util::{file_is_test, is_pkg_dot_name};

pub struct Checker {
    is_test: bool,
    /// End of the last function whose calls are allowed.
    ignored: i64,
    failures: Vec<Failure>,
}

impl Checker {
    pub fn new(_pass: &Pass<'_>) -> Self {
        Self {
            is_test: false,
            ignored: 0,
            failures: Vec::new(),
        }
    }

    /// `must_ignore` consults `file.IsTest()`, which is a filename check — so
    /// the TestMain/Example exemption applies to `foo_test.go` in `package foo`
    /// too, and not to the package's other files.
    pub fn on_file(&mut self, file_is_test: bool) {
        self.is_test = file_is_test;
        self.ignored = 0;
    }

    pub fn visit(&mut self, n: NodeRef<'_>) {
        match n {
            NodeRef::FuncDecl(f) if must_ignore(f, self.is_test) => {
                self.ignored = f.body.as_ref().map(|b| b.rbrace.0).unwrap_or(0);
            }
            // Wherever it is: the function of a package variable exits too.
            NodeRef::ExprStmt(stmt) if stmt.x.pos().0 > self.ignored => {
                if let Expr::CallExpr(call) = &stmt.x {
                    self.check(call);
                }
            }
            _ => {}
        }
    }

    fn check(&mut self, call: &CallExpr) {
        if let Some((pkg, name)) = exit_call(call) {
            let msg = if pkg == "flag" && name == "Parse" {
                // revive v1.17.0 points at the alternative.
                "calls to flag.Parse only in main() or init() functions; move the call or \
                 refactor to use flag.NewFlagSet with flag.ContinueOnError"
                    .into()
            } else if pkg == "flag"
                && name == "NewFlagSet"
                && call.args.len() == 2
                && is_pkg_dot_name(&call.args[1], "flag", "ExitOnError")
            {
                "calls to flag.NewFlagSet with flag.ExitOnError only in main() or init() functions"
                    .into()
            } else {
                format!("calls to {pkg}.{name} only in main() or init() functions")
            };
            self.failures.push(Failure {
                rule: "deep-exit",
                pos: call.fun.pos().0 as u32,
                end: crate::failure::node_end(NodeRef::CallExpr(call)),
                message: msg,
                ..Failure::default()
            });
        }
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut c = Checker::new(pass);
    for file in pass.files() {
        c.on_file(file_is_test(pass, file));
        walk::inspect(NodeRef::File(file), |n| {
            if let Some(n) = n {
                c.visit(n);
            }
            true
        });
    }
    c.into_failures()
}

fn must_ignore(f: &FuncDecl, is_test: bool) -> bool {
    let name = &f.name.name;
    if name == "init" || name == "main" {
        return true;
    }
    if is_test && name == "TestMain" {
        return true;
    }
    if is_test && is_test_example(name, f) {
        return true;
    }
    false
}

fn is_test_example(name: &str, f: &FuncDecl) -> bool {
    const PREFIX: &str = "Example";
    if !name.starts_with(PREFIX) {
        return false;
    }
    if name.len() == PREFIX.len() {
        return f.ty.params.as_ref().is_none_or(|p| p.list.is_empty());
    }
    let rest = &name[PREFIX.len()..];
    // `Example_suffix` and `Example1` are examples as well.
    !rest.starts_with(char::is_lowercase)
        && f.ty.params.as_ref().is_none_or(|p| p.list.is_empty())
}

fn exit_call(call: &CallExpr) -> Option<(&str, &str)> {
    let Expr::SelectorExpr(sel) = &*call.fun else {
        return None;
    };
    let Expr::Ident(id) = &*sel.x else {
        return None;
    };
    let pkg = id.name.as_str();
    let name = sel.sel.name.as_str();
    if is_call_to_exit_function(pkg, name, call) {
        Some((pkg, name))
    } else {
        None
    }
}

pub(super) fn is_call_to_exit_function(pkg: &str, name: &str, call: &CallExpr) -> bool {
    match (pkg, name) {
        ("os", "Exit") | ("syscall", "Exit") => true,
        ("log", "Fatal" | "Fatalf" | "Fatalln" | "Panic" | "Panicf" | "Panicln") => true,
        ("flag", "Parse") => true,
        ("flag", "NewFlagSet") => {
            call.args.len() == 2 && is_pkg_dot_name(&call.args[1], "flag", "ExitOnError")
        }
        _ => false,
    }
}
