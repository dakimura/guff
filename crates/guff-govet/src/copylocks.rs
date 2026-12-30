//! `copylocks` — check for locks erroneously passed by value.

use std::sync::OnceLock;

use guff::ast::{
    AssignStmt, CallExpr, CompositeLit, Expr, FieldList, ForStmt, FuncType, GenDecl, RangeStmt,
    ReturnStmt, Spec, Stmt, ValueSpec,
};
use guff::node_mask;
use guff::token::Token;
use guff::walk::{NodeMask, NodeRef};
use guff_analysis::code;
use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, RunError, RunFn, Pass};

use guff_types::operand::OperandMode;

use crate::expreq::unparen;
use crate::lockpath::{lock_path_display, LockChecker};

fn lock_path_expr(
    pass: &Pass<'_>,
    checker: &mut LockChecker,
    e: &Expr,
) -> Option<crate::lockpath::LockPath> {
    let e = unparen(e);
    if matches!(e, Expr::CompositeLit(_) | Expr::CallExpr(_)) {
        return None;
    }
    if let Expr::StarExpr(star) = e {
        if matches!(unparen(&star.x), Expr::CallExpr(_)) {
            return None;
        }
    }
    let info = pass.types_info()?;
    let tv = info.types.get(&e.id())?;
    // `tv.IsValue()`. The value of a map index, receive or type assertion is
    // its own mode; in a comma-ok context its type is the tuple `(T, bool)`.
    match tv.mode {
        OperandMode::Constant
        | OperandMode::Variable
        | OperandMode::MapIndex
        | OperandMode::Value
        | OperandMode::NilValue
        | OperandMode::CommaOk
        | OperandMode::CommaErr
        | OperandMode::CgoFunc => {}
        OperandMode::Invalid
        | OperandMode::NoValue
        | OperandMode::Builtin
        | OperandMode::TypeExpr => return None,
    }
    checker.lock_path(pass, tv.typ)
}

/// Upstream `checkCopyLocksAssign`. `for_init` is true when `assign` is the
/// `Init` of its parent `*ast.ForStmt` (upstream's `parent(stack)` test).
fn collect_assign(
    pass: &Pass<'_>,
    checker: &mut LockChecker,
    assign: &AssignStmt,
    for_init: bool,
) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    for (i, rhs) in assign.rhs.iter().enumerate() {
        let Some(path) = lock_path_expr(pass, checker, rhs) else {
            continue;
        };
        let lhs = assign
            .lhs
            .get(i)
            .map(|e| checker.fmt.format(pass, e))
            .unwrap_or_else(|| "_".into());
        out.push((
            rhs.pos().0 as u32,
            format!("assignment copies lock value to {lhs}: {}", lock_path_display(&path)),
        ));
    }
    // Upstream sets `lhs = nil` once any rhs is reported ("we prefer the
    // assignment warning and do not report twice"), so the loop-variable
    // check below only runs when nothing above fired.
    if !out.is_empty() || !for_init || assign.tok != Some(Token::DEFINE) {
        return out;
    }
    // After go1.22 each iteration copies the loop variables. The version is
    // the effective file version (`versions.FileVersion`); `AtLeast("")` is
    // true upstream, and `effective_file_go_version` never returns "" for a
    // package with a module or a types package.
    let v = code::effective_file_go_version(pass, assign.tok_pos.0 as u32);
    if !v.is_empty() && code::version_compare(&v, "go1.22") < 0 {
        return out;
    }
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return out;
    };
    for l in &assign.lhs {
        let Expr::Ident(id) = l else {
            continue;
        };
        if id.name == "_" {
            continue;
        }
        let Some(obj) = info.defs.get(&id.id).and_then(|o| *o) else {
            continue;
        };
        let Some(t) = obj.typ(&artifacts.objects) else {
            continue;
        };
        if let Some(path) = checker.lock_path(pass, t) {
            out.push((
                l.pos().0 as u32,
                format!(
                    "for loop iteration copies lock value to {}: {}",
                    id.name,
                    lock_path_display(&path)
                ),
            ));
        }
    }
    out
}

/// The `Init` assignment of a `for` statement, if it is one.
fn for_init_assign(f: &ForStmt) -> Option<&AssignStmt> {
    match f.init.as_deref() {
        Some(Stmt::AssignStmt(a)) => Some(a),
        _ => None,
    }
}

fn collect_gendecl(
    pass: &Pass<'_>,
    checker: &mut LockChecker,
    gd: &GenDecl,
) -> Vec<(u32, String)> {
    if gd.tok != Some(Token::VAR) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for spec in &gd.specs {
        let Spec::ValueSpec(ValueSpec { names, values, .. }) = spec else {
            continue;
        };
        for (i, rhs) in values.iter().enumerate() {
            let Some(path) = lock_path_expr(pass, checker, rhs) else {
                continue;
            };
            let name = names
                .get(i)
                .map(|id| id.name.clone())
                .unwrap_or_else(|| "_".into());
            out.push((
                rhs.pos().0 as u32,
                format!(
                    "variable declaration copies lock value to {name}: {}",
                    lock_path_display(&path)
                ),
            ));
        }
    }
    out
}

fn collect_composite_lit(
    pass: &Pass<'_>,
    checker: &mut LockChecker,
    cl: &CompositeLit,
) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    for elt in &cl.elts {
        let value = match elt {
            Expr::KeyValueExpr(kv) => &kv.value,
            other => other,
        };
        let Some(path) = lock_path_expr(pass, checker, value) else {
            continue;
        };
        out.push((
            value.pos().0 as u32,
            format!(
                "literal copies lock value from {}: {}",
                checker.fmt.format(pass, value),
                lock_path_display(&path)
            ),
        ));
    }
    out
}

fn collect_return(
    pass: &Pass<'_>,
    checker: &mut LockChecker,
    ret: &ReturnStmt,
) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    for r in &ret.results {
        let Some(path) = lock_path_expr(pass, checker, r) else {
            continue;
        };
        out.push((
            r.pos().0 as u32,
            format!("return copies lock value: {}", lock_path_display(&path)),
        ));
    }
    out
}

fn collect_call(
    pass: &Pass<'_>,
    checker: &mut LockChecker,
    call: &CallExpr,
) -> Vec<(u32, String)> {
    if is_sizeof_family(pass, &call.fun) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for arg in &call.args {
        let Some(path) = lock_path_expr(pass, checker, arg) else {
            continue;
        };
        out.push((
            arg.pos().0 as u32,
            format!(
                "call of {} copies lock value: {}",
                checker.fmt.format(pass, &call.fun),
                lock_path_display(&path)
            ),
        ));
    }
    out
}

/// The builtins whose argument is used only for its type, so nothing is copied.
///
/// ```go
/// if fun, ok := pass.TypesInfo.Uses[id].(*types.Builtin); ok {
///     switch fun.Name() {
///     case "len", "cap", "Sizeof", "Offsetof", "Alignof":
///         return
/// ```
///
/// `fun.Name()` is the *builtin's* name — `Sizeof`, never `unsafe.Sizeof`.
/// Spelling the qualified form here matched nothing, so the three `unsafe`
/// entries were dead and `unsafe.Sizeof(*lc)` on a struct holding a
/// `sync.Mutex` or an `atomic.Uint64` was a finding (VictoriaMetrics
/// `lib/promutil/labelscompressor.go:26`). Asking the object rather than the
/// spelling also keeps a package function of the same name out of it.
fn is_sizeof_family(pass: &Pass<'_>, fun: &Expr) -> bool {
    // Not unparenthesized upstream: `(len)(arr)` is reported.
    let id = match fun {
        Expr::Ident(id) => id,
        Expr::SelectorExpr(sel) => &sel.sel,
        _ => return false,
    };
    let Some(info) = pass.types_info() else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(&obj) = info.uses.get(&id.id) else {
        return false;
    };
    let guff_types::arena::ObjectData::Builtin(b) = artifacts.objects.get(obj) else {
        return false;
    };
    matches!(
        b.name(),
        "len" | "cap" | "Sizeof" | "Offsetof" | "Alignof"
    )
}

fn collect_func_type(
    pass: &Pass<'_>,
    checker: &mut LockChecker,
    name: &str,
    recv: Option<&FieldList>,
    typ: &FuncType,
) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    if let Some(recv) = recv {
        if let Some(field) = recv.list.first() {
            if let Some(ty_expr) = &field.ty {
                out.extend(collect_field(pass, checker, name, "passes lock by value", ty_expr));
            }
        }
    }
    if let Some(params) = &typ.params {
        for field in &params.list {
            if let Some(ty_expr) = &field.ty {
                out.extend(collect_field(pass, checker, name, "passes lock by value", ty_expr));
            }
        }
    }
    out
}

fn collect_field(
    pass: &Pass<'_>,
    checker: &mut LockChecker,
    name: &str,
    msg: &str,
    expr: &Expr,
) -> Vec<(u32, String)> {
    let info = match pass.types_info() {
        Some(i) => i,
        None => return Vec::new(),
    };
    let Some(tv) = info.types.get(&expr.id()) else {
        return Vec::new();
    };
    let Some(path) = checker.lock_path(pass, tv.typ) else {
        return Vec::new();
    };
    vec![(
        expr.pos().0 as u32,
        format!("{name} {msg}: {}", lock_path_display(&path)),
    )]
}

fn collect_range(
    pass: &Pass<'_>,
    checker: &mut LockChecker,
    r: &RangeStmt,
) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    if let Some(key) = &r.key {
        out.extend(collect_range_var(pass, checker, r.tok, key));
    }
    if let Some(v) = &r.value {
        out.extend(collect_range_var(pass, checker, r.tok, v));
    }
    out
}

fn collect_range_var(
    pass: &Pass<'_>,
    checker: &mut LockChecker,
    tok: Option<Token>,
    e: &Expr,
) -> Vec<(u32, String)> {
    let id = match e {
        Expr::Ident(id) if id.name == "_" => return Vec::new(),
        Expr::Ident(id) => Some(id),
        _ => None,
    };
    let Some(info) = pass.types_info() else {
        return Vec::new();
    };
    let typ = if tok == Some(Token::DEFINE) {
        let (Some(id), Some(artifacts)) = (id, pass.pkg().type_artifacts.as_ref()) else {
            return Vec::new();
        };
        info.defs
            .get(&id.id)
            .and_then(|o| *o)
            .and_then(|obj| obj.typ(&artifacts.objects))
    } else {
        info.types.get(&e.id()).map(|tv| tv.typ)
    };
    let Some(typ) = typ else {
        return Vec::new();
    };
    let Some(path) = checker.lock_path(pass, typ) else {
        return Vec::new();
    };
    vec![(
        e.pos().0 as u32,
        format!(
            "range var {} copies lock: {}",
            checker.fmt.format(pass, e),
            lock_path_display(&path)
        ),
    )]
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "copylocks requires inspect analyzer".to_string())?
        .clone();

    let mut pending = Vec::new();
    let mut checker = LockChecker::new();
    const WANTED: NodeMask = node_mask!(
        AssignStmt,
        GenDecl,
        CompositeLit,
        ReturnStmt,
        CallExpr,
        FuncDecl,
        FuncLit,
        RangeStmt,
        ForStmt,
    );
    // `ForStmt` is visited before its `Init`, so remembering the init's
    // address is enough to recognise it when the `AssignStmt` arrives.
    let mut for_init: Option<*const AssignStmt> = None;
    inspect.preorder_typed(WANTED, pass.files(), |n| {
        match n {
            NodeRef::ForStmt(f) => {
                if let Some(a) = for_init_assign(f) {
                    for_init = Some(a as *const AssignStmt);
                }
            }
            NodeRef::AssignStmt(s) => {
                let is_init = for_init == Some(s as *const AssignStmt);
                pending.extend(collect_assign(pass, &mut checker, s, is_init))
            }
            NodeRef::GenDecl(g) => pending.extend(collect_gendecl(pass, &mut checker, g)),
            NodeRef::CompositeLit(c) => {
                pending.extend(collect_composite_lit(pass, &mut checker, c))
            }
            NodeRef::ReturnStmt(r) => pending.extend(collect_return(pass, &mut checker, r)),
            NodeRef::CallExpr(c) => pending.extend(collect_call(pass, &mut checker, c)),
            NodeRef::FuncDecl(f) => pending.extend(collect_func_type(
                pass,
                &mut checker,
                &f.name.name,
                f.recv.as_ref(),
                &f.ty,
            )),
            NodeRef::FuncLit(fl) => {
                pending.extend(collect_func_type(pass, &mut checker, "func", None, &fl.ty))
            }
            NodeRef::RangeStmt(r) => pending.extend(collect_range(pass, &mut checker, r)),
            _ => {}
        }
    });
    for (pos, message) in pending {
        pass.reportf(pos, message);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "copylocks",
        doc: "check for locks erroneously passed by value",
        url: "https://pkg.go.dev/golang.org/x/tools/go/analysis/passes/copylock",
        run: run as RunFn,
        run_despite_errors: true,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}
