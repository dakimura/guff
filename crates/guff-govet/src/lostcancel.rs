//! `lostcancel` — check for missing calls to context cancel functions.
//!
//! Port of [`lostcancel`](https://pkg.go.dev/golang.org/x/tools/go/analysis/passes/lostcancel)
//! (x/tools v0.52.0, the version golangci-lint 2.15.0 pins).
//!
//! Two reports, both matching upstream's positions:
//!
//! - `ctx, _ := context.WithCancel(…)` — the cancel func is discarded. Reported
//!   on sight, at the `_` (upstream's `ReportRangef(id, …)`).
//! - a `return` is reachable from the `context.With*` call without any
//!   reference to the cancel variable in between. Reported twice: at the
//!   defining `AssignStmt` / `ValueSpec`, and at the return statement (the
//!   closing brace for the return `go/cfg` synthesizes there).
//!
//! **Any** reference to the variable counts as a use, even inside a nested
//! function literal — upstream searches for a path with no reference at all,
//! not for a call.
//!
//! The search is upstream's `lostCancelPath`, line for line, over the
//! [`guff_analysis::cfg`] graph (the `go/cfg` port) built with `ctrlflow`'s
//! `callMayReturn` as `mayReturn` — so `goto`, labeled `break`/`continue`,
//! `fallthrough` and calls that never return (`t.FailNow`, a local
//! `func die() { panic(…) }`, another package's `Exit`) bound the search the
//! way they do upstream, including upstream's cycle-breaking answer for a
//! callee still being built (see `CtrlFlowResult::call_may_return`). An
//! earlier statement-tree walk did not follow branch edges and knew "no
//! return" only by name.
//!
//! DEFERRED: the no-return facts themselves come from `ctrlflow`'s structural
//! walk, whose own DEFERRED list applies here — a no-return helper containing
//! a `goto` is not classified, and standard-library aborts outside the
//! intrinsic table rely on facts from packages guff did not analyze. Either
//! can make guff report a return upstream considers unreachable.

use std::collections::HashMap;
use std::sync::OnceLock;

use guff::ast::{AssignStmt, BlockStmt, CallExpr, Expr, FuncType, Ident, Stmt, ValueSpec};
use guff::position::Pos;
use guff::walk::{self, NodeRef};
use guff_analysis::cfg::{self, Cfg, CfgNode, ReturnRef};
use guff_analysis::passes::facts::ctrlflow::{self, CtrlFlowResult};
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_types::arena::ObjectData;
use guff_types::{Info, ObjectId};

use crate::govet_util::imports_package;

/// `isContextWithCancel`: the qualified identifiers `context.With*`. The
/// package is checked by path when `X` resolves to a package name, and by the
/// local name `context` otherwise (upstream's "import failed" heuristic — which
/// also accepts a local variable named `context`).
fn is_context_with_cancel(pass: &Pass<'_>, info: &Info, n: NodeRef<'_>) -> Option<String> {
    let NodeRef::SelectorExpr(sel) = n else {
        return None;
    };
    match sel.sel.name.as_str() {
        "WithCancel" | "WithCancelCause" | "WithTimeout" | "WithTimeoutCause" | "WithDeadline"
        | "WithDeadlineCause" => {}
        _ => return None,
    }
    let Expr::Ident(x) = sel.x.as_ref() else {
        return None;
    };
    if let (Some(obj), Some(artifacts)) = (info.uses.get(&x.id).copied(), pass.pkg().type_artifacts.as_ref()) {
        if let ObjectData::PkgName(pn) = artifacts.objects.get(obj) {
            return (artifacts.packages.get(pn.imported()).path() == "context")
                .then(|| sel.sel.name.clone());
        }
    }
    (x.name == "context").then(|| sel.sel.name.clone())
}

/// The statement that defines a cancel variable — upstream's `stmt`, compared
/// by identity against the nodes of the CFG.
#[derive(Clone, Copy)]
enum DefNode<'a> {
    Assign(&'a AssignStmt),
    Spec(&'a ValueSpec),
}

impl DefNode<'_> {
    /// `stmt.Pos()`: the first LHS expression / the first name.
    fn pos(self) -> Pos {
        match self {
            DefNode::Assign(a) => a.lhs.first().map_or(a.tok_pos, |e| e.pos()),
            DefNode::Spec(v) => v.names.first().map_or(Pos(0), |n| n.pos()),
        }
    }

    fn is(self, n: &CfgNode<'_>) -> bool {
        match (self, n) {
            (DefNode::Assign(a), CfgNode::Stmt(Stmt::AssignStmt(b))) => std::ptr::eq(a, b),
            (DefNode::Spec(a), CfgNode::ValueSpec(b)) => std::ptr::eq(a, *b),
            _ => false,
        }
    }
}

/// `funcScope.Contains(v.Pos())`: the function's scope spans its type and body.
fn in_func_scope(pass: &Pass<'_>, ty: &FuncType, body: &BlockStmt, obj: ObjectId) -> bool {
    let Some(a) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let pos = obj.pos(&a.objects) as i64;
    let lo = ty.pos().0;
    // Scope.Contains: pos <= p < end, where the end is past the closing brace.
    lo <= pos && pos < body.rbrace.0 + 1
}

/// `runFunc` for one `FuncDecl` / `FuncLit`.
fn run_func<'a>(
    pass: &Pass<'_>,
    info: &Info,
    flow: Option<&CtrlFlowResult>,
    ty: &'a FuncType,
    body: &'a BlockStmt,
    search_paths: bool,
    out: &mut Vec<(u32, String)>,
) {
    // Find the set of cancel vars to analyze, in source order (upstream keys
    // a map; the reports are sorted afterwards either way).
    let mut cancelvars: Vec<(ObjectId, String, DefNode<'a>)> = Vec::new();
    let mut stack: Vec<NodeRef<'a>> = Vec::new();
    walk::inspect(NodeRef::BlockStmt(body), |n| {
        let Some(n) = n else {
            stack.pop();
            return true;
        };
        // Don't stray into nested functions.
        if matches!(n, NodeRef::FuncLit(_)) {
            return false;
        }
        visit(pass, info, ty, body, n, &stack, &mut cancelvars, out);
        stack.push(n);
        true
    });
    if cancelvars.is_empty() || !search_paths {
        return;
    }

    let mut may_return = |call: &'a CallExpr| flow.is_none_or(|f| f.call_may_return(info, body, call));
    let g = cfg::new(body, &mut may_return);

    let named_results = named_results(info, ty);
    for (v, name, stmt) in cancelvars {
        let is_named_result = named_results.contains(&v);
        if let Some(ret) = lost_cancel_path(info, &g, v, stmt, is_named_result) {
            let def_pos = stmt.pos();
            let lineno = pass.fset().position(def_pos).line;
            out.push((
                def_pos.0 as u32,
                format!("the {name} function is not used on all paths (possible context leak)"),
            ));
            out.push((
                ret.pos.0 as u32,
                format!(
                    "this return statement may be reached without using the {name} var defined on line {lineno}"
                ),
            ));
        }
    }
}

/// One node of `runFunc`'s `ast.PreorderStack`: `n` is a `context.With*`
/// selector beneath `[{AssignStmt,ValueSpec} CallExpr]`.
#[allow(clippy::too_many_arguments)]
fn visit<'a>(
    pass: &Pass<'_>,
    info: &Info,
    ty: &FuncType,
    body: &BlockStmt,
    n: NodeRef<'a>,
    stack: &[NodeRef<'a>],
    cancelvars: &mut Vec<(ObjectId, String, DefNode<'a>)>,
    out: &mut Vec<(u32, String)>,
) {
    let Some(with_name) = is_context_with_cancel(pass, info, n) else {
        return;
    };
    let [.., parent, NodeRef::CallExpr(_)] = stack else {
        return;
    };
    let (id, stmt): (&Ident, DefNode<'a>) = match *parent {
        NodeRef::ValueSpec(vs) if vs.names.len() > 1 => (&vs.names[1], DefNode::Spec(vs)),
        NodeRef::AssignStmt(a) if a.lhs.len() > 1 => match &a.lhs[1] {
            Expr::Ident(id) => (id, DefNode::Assign(a)),
            _ => return,
        },
        _ => return,
    };
    if id.name == "_" {
        out.push((
            id.pos().0 as u32,
            format!(
                "the cancel function returned by context.{with_name} should be called, not discarded, to avoid a context leak"
            ),
        ));
        return;
    }
    let Some(a) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    let is_var = |obj: ObjectId| matches!(a.objects.get(obj), ObjectData::Var(_));
    let v = if let Some(obj) = info.uses.get(&id.id).copied().filter(|&o| is_var(o)) {
        // If the cancel variable is defined outside function scope, do not
        // analyze it.
        if !in_func_scope(pass, ty, body, obj) {
            return;
        }
        obj
    } else if let Some(Some(obj)) = info.defs.get(&id.id).copied() {
        if !is_var(obj) {
            return;
        }
        obj
    } else {
        return;
    };
    // `cancelvars[v] = stmt`: the last definition wins.
    if let Some(e) = cancelvars.iter_mut().find(|e| e.0 == v) {
        e.2 = stmt;
    } else {
        cancelvars.push((v, id.name.clone(), stmt));
    }
}

/// `tupleContains(sig.Results(), v)`.
fn named_results(info: &Info, ty: &FuncType) -> Vec<ObjectId> {
    let mut out = Vec::new();
    if let Some(results) = ty.results.as_ref() {
        for field in &results.list {
            for name in &field.names {
                if let Some(Some(obj)) = info.defs.get(&name.id) {
                    out.push(*obj);
                }
            }
        }
    }
    out
}

/// `lostCancelPath`: a path through the CFG, from `stmt` (which defines the
/// cancel variable `v`) to a return statement, that doesn't "use" `v`.
fn lost_cancel_path<'a>(
    info: &Info,
    g: &Cfg<'a>,
    v: ObjectId,
    stmt: DefNode<'_>,
    v_is_named_result: bool,
) -> Option<ReturnRef<'a>> {
    // uses reports whether stmts contain a "use" of variable v.
    let uses = |stmts: &[CfgNode<'_>]| -> bool {
        stmts.iter().any(|n| match n.node_ref() {
            Some(root) => node_uses(info, v, v_is_named_result, root),
            // The synthesized `&ast.ReturnStmt{Return: …}` has nil Results:
            // a naked return, so a use of a named result.
            None => v_is_named_result,
        })
    };

    // Find the var's defining block in the CFG, plus the rest of the
    // statements of that block.
    let (defblock, rest) = g.blocks.iter().find_map(|b| {
        b.nodes
            .iter()
            .position(|n| stmt.is(n))
            .map(|i| (b, &b.nodes[i + 1..]))
    })?;

    // Is v "used" in the remainder of its defining block?
    if uses(rest) {
        return None;
    }

    // Does the defining block return without using v?
    if let Some(ret) = defblock.return_stmt() {
        return Some(ret);
    }

    // Search the CFG depth-first for a path, from defblock to a return block,
    // in which v is never "used". Upstream's recursive `search`, with an
    // explicit stack so a long chain of blocks cannot overflow a worker's
    // stack: each frame is a successor list and the next index into it, and
    // the visiting order is the recursion's.
    let mut memo: HashMap<usize, bool> = HashMap::new();
    let mut seen = vec![false; g.blocks.len()];
    let mut frames: Vec<(&[usize], usize)> = vec![(&defblock.succs, 0)];
    while let Some((blocks, i)) = frames.last_mut() {
        let Some(&bi) = blocks.get(*i) else {
            frames.pop();
            continue;
        };
        *i += 1;
        if seen[bi] {
            continue;
        }
        seen[bi] = true;
        let b = &g.blocks[bi];

        // Prune the search if the block uses v.
        if *memo.entry(bi).or_insert_with(|| uses(&b.nodes)) {
            continue;
        }

        // Found path to return statement?
        if let Some(ret) = b.return_stmt() {
            return Some(ret);
        }

        // Recur
        frames.push((&b.succs, 0));
    }
    None
}

/// `ast.Inspect` of one CFG node: an ident resolving to `v`, or a naked
/// return when `v` is a named result.
fn node_uses(info: &Info, v: ObjectId, v_is_named_result: bool, root: NodeRef<'_>) -> bool {
    let mut found = false;
    walk::inspect(root, |n| {
        if found {
            return false;
        }
        match n {
            Some(NodeRef::Ident(id)) => {
                if info.uses.get(&id.id) == Some(&v) {
                    found = true;
                }
            }
            Some(NodeRef::ReturnStmt(r)) => {
                if r.results.is_empty() && v_is_named_result {
                    found = true;
                }
            }
            _ => {}
        }
        !found
    });
    found
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    // Fast path: bypass check if file doesn't use context.WithCancel.
    if !imports_package(pass, "context") {
        return Ok(None);
    }
    let Some(info) = pass.types_info() else {
        return Ok(None);
    };
    let flow = pass.result_of::<CtrlFlowResult>(ctrlflow::analyzer());
    let in_main = pass.pkg().name == "main";
    let mut pending: Vec<(u32, String)> = Vec::new();
    for file in pass.files() {
        // Call runFunc for each Func{Decl,Lit}, in preorder.
        walk::inspect(NodeRef::File(file), |n| {
            match n {
                Some(NodeRef::FuncDecl(f)) => {
                    if let Some(body) = &f.body {
                        // Returning from main.main terminates the process, so
                        // there's no need to cancel contexts. (Discarded cancel
                        // funcs are still reported there.)
                        let is_main = in_main && f.recv.is_none() && f.name.name == "main";
                        run_func(pass, info, flow, &f.ty, body, !is_main, &mut pending);
                    }
                }
                Some(NodeRef::FuncLit(lit)) => {
                    run_func(pass, info, flow, &lit.ty, &lit.body, true, &mut pending);
                }
                _ => {}
            }
            true
        });
    }
    for (pos, message) in pending {
        pass.reportf(pos, message);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "lostcancel",
        doc: "check for missing calls to context cancel functions",
        url: "https://pkg.go.dev/golang.org/x/tools/go/analysis/passes/lostcancel",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![ctrlflow::analyzer()],
        fact_types: vec![],
    })
}
