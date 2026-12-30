//! `sigchanyzer` — check misuse of unbuffered signal channels with signal.Notify.

use std::collections::HashMap;
use std::sync::OnceLock;

use guff::ast::{AssignStmt, BasicLit, CallExpr, Expr, Ident, ValueSpec};
use guff::node_mask;
use guff::position::FileSet;
use guff::printer::PrintNode;
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};
use guff_types::ObjectId;

use crate::govet_util::{
    declared_in_own_file, imports_package, is_builtin_named, object_pkg_path,
};

fn is_signal_notify<'a>(pass: &'a Pass<'_>, decls: &mut Decls<'a>, call: &CallExpr) -> bool {
    match call.fun.as_ref() {
        Expr::SelectorExpr(sel) => is_notify(pass, &sel.sel),
        // `f := signal.Notify; f(c)`
        Expr::Ident(id) => {
            matches!(decls.find(pass, id), Some(Expr::SelectorExpr(sel)) if is_notify(pass, &sel.sel))
        }
        _ => false,
    }
}

fn is_notify(pass: &Pass<'_>, id: &Ident) -> bool {
    id.name == "Notify"
        && pass
            .types_info()
            .and_then(|info| info.uses.get(&id.id).copied())
            .and_then(|obj| object_pkg_path(pass, obj))
            .as_deref()
            == Some("os/signal")
}

/// Upstream `findDecl`: the right-hand side that declares a variable.
///
/// Upstream goes through `ast.Object` (`id.Obj.Decl`), which go/parser fills
/// from the declarations of one file, so a variable that another file of the
/// package declares has none. The type checker's object of a variable of the
/// same file is declared by the same node.
///
/// The table is built once, on the first identifier looked up: every call of a
/// plain function asks.
#[derive(Default)]
struct Decls<'a>(Option<HashMap<ObjectId, &'a Expr>>);

impl<'a> Decls<'a> {
    fn find(&mut self, pass: &'a Pass<'_>, id: &Ident) -> Option<&'a Expr> {
        let target = pass.types_info()?.uses.get(&id.id).copied()?;
        let decls = self.0.get_or_insert_with(|| Self::collect(pass));
        let value = decls.get(&target).copied()?;
        declared_in_own_file(pass, id).then_some(value)
    }

    fn collect(pass: &'a Pass<'_>) -> HashMap<ObjectId, &'a Expr> {
        let mut decls = HashMap::new();
        let Some(info) = pass.types_info() else {
            return decls;
        };
        let mut declare = |name: &Ident, value: &'a Expr| {
            if let Some(obj) = info.defs.get(&name.id).copied().flatten() {
                decls.insert(obj, value);
            }
        };
        for file in pass.files() {
            walk::preorder(NodeRef::File(file), |n| {
                match n {
                    NodeRef::AssignStmt(AssignStmt { lhs, rhs, .. }) if lhs.len() == rhs.len() => {
                        for (l, r) in lhs.iter().zip(rhs) {
                            if let Expr::Ident(l) = l {
                                declare(l, r);
                            }
                        }
                    }
                    NodeRef::ValueSpec(ValueSpec { names, values, .. })
                        if names.len() == values.len() =>
                    {
                        for (name, value) in names.iter().zip(values) {
                            declare(name, value);
                        }
                    }
                    _ => {}
                }
                true
            });
        }
        decls
    }
}

/// Upstream `isBuiltinMake`, which does not look through parentheses.
fn is_builtin_make(pass: &Pass<'_>, call: &CallExpr) -> bool {
    matches!(call.fun.as_ref(), Expr::Ident(_)) && is_builtin_named(pass, &call.fun, "make")
}

/// The call with a buffer size of one added, as upstream prints it: a copy
/// through `format.Node` and an empty file set, which keeps no line breaks.
fn with_buffer(call: &CallExpr) -> Option<String> {
    let mut call = call.clone();
    call.args.push(Expr::BasicLit(BasicLit {
        kind: Some(Token::INT),
        value: "1".into(),
        ..BasicLit::default()
    }));
    let mut buf: Vec<u8> = Vec::new();
    let node = PrintNode::Expr(&Expr::CallExpr(call));
    guff::format::node(&mut buf, &FileSet::new(), node).ok()?;
    String::from_utf8(buf).ok()
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    if !imports_package(pass, "os/signal") {
        return Ok(None);
    }
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "sigchanyzer requires inspect analyzer".to_string())?
        .clone();
    let mut decls = Decls::default();
    // (report pos, report end, message, decl pos, decl end, replacement)
    let mut pending: Vec<(u32, u32, String, u32, u32, String)> = Vec::new();
    inspect.preorder_typed(node_mask!(CallExpr), pass.files(), |n| {
        let NodeRef::CallExpr(call) = n else {
            return;
        };
        if !is_signal_notify(pass, &mut decls, call) {
            return;
        }
        let chan_decl = match call.args.first() {
            Some(Expr::Ident(id)) => match decls.find(pass, id) {
                Some(Expr::CallExpr(c)) => Some(c),
                _ => None,
            },
            // Only `signal.Notify(make(chan os.Signal), os.Interrupt)` is
            // exempt: upstream takes every other call as not safe
            // (golang/go#45043).
            Some(Expr::CallExpr(c)) if !is_builtin_make(pass, c) => Some(c),
            _ => None,
        };
        let Some(chan_decl) = chan_decl else {
            return;
        };
        if chan_decl.args.len() != 1 {
            return;
        }
        let Some(buffered) = with_buffer(chan_decl) else {
            return;
        };
        pending.push((
            call.pos().0 as u32,
            call.end().0 as u32,
            "misuse of unbuffered os.Signal channel as argument to signal.Notify".into(),
            chan_decl.pos().0 as u32,
            chan_decl.end().0 as u32,
            buffered,
        ));
    });
    for (pos, end, message, decl_pos, decl_end, buffered) in pending {
        pass.report(Diagnostic {
            pos,
            end,
            message,
            suggested_fixes: vec![SuggestedFix {
                message: "Change to buffer channel".into(),
                text_edits: vec![TextEdit {
                    pos: decl_pos,
                    end: decl_end,
                    new_text: buffered,
                    empty_non_nil: false,
                }],
            }],
            ..Diagnostic::default()
        });
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "sigchanyzer",
        doc: "check for misuse of unbuffered os.Signal channels with signal.Notify",
        url: "https://pkg.go.dev/golang.org/x/tools/go/analysis/passes/sigchanyzer",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}
