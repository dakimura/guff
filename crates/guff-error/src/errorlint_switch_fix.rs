//! errorlint's suggested fixes for the two switch findings (go-errorlint v1.9.1
//! `lint.go`): the value switch (`switch err { case ErrX: }` →
//! `switch { case errors.Is(err, ErrX): }`) and the type switch
//! (`switch e := err.(type) { case *T: }` →
//! `{ var e *T; switch { case errors.As(err, &e): } }`).
//!
//! Both build a new AST out of fresh nodes and the *original* case types, case
//! bodies and switched expression, and render it with
//! `printer.Fprint(&buf, token.NewFileSet(), node)`. The empty `FileSet` is the
//! point: none of the original positions resolve, every line is 0, so the
//! source's line breaks and blank lines inside the switch are not carried over
//! (unlike a fix printed with the pass's own `FileSet`) and no comment is
//! printed. Rendering through guff's `go/printer` port with an empty
//! [`FileSet`] reproduces exactly that.

use guff::ast::{
    BinaryExpr, BlockStmt, CallExpr, CaseClause, Decl, DeclStmt, Expr, FieldList, GenDecl,
    Ident, SelectorExpr, Spec, Stmt, SwitchStmt, TypeSwitchStmt, UnaryExpr, ValueSpec,
};
use guff::position::FileSet;
use guff::printer::{fprint, PrintNode};
use guff::token::Token;
use guff_analysis::{Pass, SuggestedFix, TextEdit};

use crate::util::expr_string;

/// `isNil`: the identifier `nil`, by name.
fn is_nil(e: &Expr) -> bool {
    matches!(e, Expr::Ident(Ident { name, .. }) if name == "nil")
}

fn errors_call(func: &str, args: Vec<Expr>) -> Expr {
    Expr::CallExpr(CallExpr {
        fun: Box::new(Expr::SelectorExpr(SelectorExpr {
            x: Box::new(Expr::Ident(Ident::new_ident("errors"))),
            sel: Ident::new_ident(func),
            id: 0,
        })),
        lparen: Default::default(),
        args,
        ellipsis: Default::default(),
        rparen: Default::default(),
        id: 0,
    })
}

fn eq_nil(x: &Expr, nil: &Expr) -> Expr {
    Expr::BinaryExpr(BinaryExpr {
        x: Box::new(x.clone()),
        op_pos: Default::default(),
        op: Token::EQL,
        y: Box::new(nil.clone()),
        id: 0,
    })
}

/// `printer.Fprint(&buf, token.NewFileSet(), node)`.
fn print_detached(stmt: &Stmt) -> Option<String> {
    let fset = FileSet::new();
    let mut buf = Vec::new();
    fprint(&mut buf, &fset, PrintNode::Stmt(stmt)).ok()?;
    String::from_utf8(buf).ok()
}

/// The value-switch fix (`LintErrorComparisons`, the `SwitchStmt` loop).
/// Every case expression becomes `errors.Is(tag, x)`, a `nil` one `tag == nil`;
/// the init statement is kept and the tag dropped.
pub(crate) fn value_switch_fix(sw: &SwitchStmt) -> Option<SuggestedFix> {
    let tag = sw.tag.as_ref()?;
    let list = sw
        .body
        .list
        .iter()
        .map(|stmt| {
            let Stmt::CaseClause(cc) = stmt else {
                return stmt.clone();
            };
            let new_list = cc
                .list
                .iter()
                .map(|e| {
                    if is_nil(e) {
                        eq_nil(tag, e)
                    } else {
                        errors_call("Is", vec![tag.clone(), e.clone()])
                    }
                })
                .collect();
            Stmt::CaseClause(CaseClause {
                list: new_list,
                body: cc.body.clone(),
                ..CaseClause::default()
            })
        })
        .collect();
    let new_switch = Stmt::SwitchStmt(SwitchStmt {
        switch: Default::default(),
        init: sw.init.clone(),
        tag: None,
        body: BlockStmt {
            list,
            ..BlockStmt::default()
        },
        id: 0,
    });
    let text = print_detached(&new_switch)?;
    Some(SuggestedFix {
        message: "Convert to errors.Is() for error comparisons".into(),
        text_edits: vec![TextEdit {
            pos: sw.switch.0 as u32,
            end: (sw.body.rbrace.0 + 1) as u32,
            new_text: text,
            empty_non_nil: false,
        }],
    })
}

/// The type-switch fix (`LintErrorTypeAssertions`, the `TypeSwitchStmt` loop).
///
/// `err_expr` is the switched expression (`typeAssert.X`). Returns `None` where
/// upstream sets `canFix = false`: `switch err := err.(type)`, whose rewrite
/// would read `errors.As(err, &err)`.
pub(crate) fn type_switch_fix(
    pass: &Pass<'_>,
    ts: &TypeSwitchStmt,
    err_expr: &Expr,
) -> Option<SuggestedFix> {
    // `switch e := err.(type)`: the binding, reused as the variable name.
    let mut assign_ident: Option<&Ident> = None;
    if let Stmt::AssignStmt(a) = &*ts.assign {
        if a.lhs.len() == 1 {
            if let Expr::Ident(id) = &a.lhs[0] {
                if expr_string(err_expr) == id.name {
                    return None;
                }
                assign_ident = Some(id);
            }
        }
    }

    // Every non-nil case type, in source order, keyed by (clause, index in
    // the clause's list) — upstream's `typeToVar` is keyed on the expression.
    let mut case_types: Vec<((usize, usize), &Expr)> = Vec::new();
    for (ci, stmt) in ts.body.list.iter().enumerate() {
        let Stmt::CaseClause(cc) = stmt else { continue };
        for (j, e) in cc.list.iter().enumerate() {
            if !is_nil(e) {
                case_types.push(((ci, j), e));
            }
        }
    }

    let mut names: Vec<String> = Vec::with_capacity(case_types.len());
    let mut stmts: Vec<Stmt> = Vec::with_capacity(case_types.len() + 1);
    for (i, (_, ty)) in case_types.iter().enumerate() {
        let mut var = match assign_ident {
            // `useShadowVar` is set whenever there is a binding, so every
            // variable starts from the binding's name.
            Some(id) => id.name.clone(),
            None => format!("errCase{i}"),
        };
        if names[..i].iter().any(|n| *n == var) {
            var = format!("{var}{i}");
        }
        names.push(var.clone());
        stmts.push(Stmt::DeclStmt(Box::new(DeclStmt {
            decl: Decl::GenDecl(GenDecl {
                tok: Some(Token::VAR),
                specs: vec![Spec::ValueSpec(ValueSpec {
                    names: vec![Ident::new_ident(var)],
                    ty: Some((*ty).clone()),
                    ..ValueSpec::default()
                })],
                ..GenDecl::default()
            }),
        })));
    }
    // `typeToVar[typeExpr]`; a `nil` case was never stored and reads `""`.
    let var_of = |key: (usize, usize)| -> String {
        case_types
            .iter()
            .position(|(k, _)| *k == key)
            .map(|i| names[i].clone())
            .unwrap_or_default()
    };

    let info = pass.types_info();
    let mut clauses = Vec::with_capacity(ts.body.list.len());
    for (ci, stmt) in ts.body.list.iter().enumerate() {
        let Stmt::CaseClause(cc) = stmt else {
            clauses.push(stmt.clone());
            continue;
        };
        if cc.list.is_empty() {
            clauses.push(Stmt::CaseClause(CaseClause {
                body: cc.body.clone(),
                ..CaseClause::default()
            }));
            continue;
        }
        let list = cc
            .list
            .iter()
            .enumerate()
            .map(|(j, e)| {
                if is_nil(e) {
                    eq_nil(err_expr, e)
                } else {
                    errors_call(
                        "As",
                        vec![
                            err_expr.clone(),
                            Expr::UnaryExpr(UnaryExpr {
                                op_pos: Default::default(),
                                op: Token::AND,
                                x: Box::new(Expr::Ident(Ident::new_ident(var_of((ci, j))))),
                                id: 0,
                            }),
                        ],
                    )
                }
            })
            .collect();
        let mut body = cc.body.clone();
        if let Some(old) = assign_ident {
            // The first type of the clause names the variable, even when the
            // clause lists several.
            let new_name = var_of((ci, 0));
            if old.name != new_name {
                // Rename only the identifiers that *use* the variable the type
                // switch declares for this clause (`Info.Implicits[clause]`):
                // a field key `errHolder{e: e}` or a selector `h.e` keeps its
                // name. The copy keeps the source identifiers' ids, which is
                // what `Info.Uses` is keyed on.
                if let Some((info, implicit)) = info
                    .and_then(|info| info.implicits.get(&cc.id).map(|obj| (info, *obj)))
                {
                    for s in &mut body {
                        idents_in_stmt(s, &mut |id: &mut Ident| {
                            if id.id != 0 && info.uses.get(&id.id) == Some(&implicit) {
                                id.name = new_name.clone();
                            }
                        });
                    }
                }
            }
        }
        clauses.push(Stmt::CaseClause(CaseClause {
            list,
            body,
            ..CaseClause::default()
        }));
    }

    stmts.push(Stmt::SwitchStmt(SwitchStmt {
        switch: Default::default(),
        init: None,
        tag: None,
        body: BlockStmt {
            list: clauses,
            ..BlockStmt::default()
        },
        id: 0,
    }));
    let block = Stmt::BlockStmt(BlockStmt {
        list: stmts,
        ..BlockStmt::default()
    });
    let text = print_detached(&block)?;
    Some(SuggestedFix {
        message: "Convert type switch to use errors.As".into(),
        text_edits: vec![TextEdit {
            pos: ts.switch.0 as u32,
            end: (ts.body.rbrace.0 + 1) as u32,
            new_text: text,
            empty_non_nil: false,
        }],
    })
}

// ---------------------------------------------------------------------------
// Mutable walk over every identifier in an expression position.
//
// A variable can only be *used* through an `Expr::Ident` (never a selector's
// `Sel`, a label or a declared name), so that is all this visits. The shape
// follows `guff::stamp`.
// ---------------------------------------------------------------------------

type IdentFn<'f> = dyn FnMut(&mut Ident) + 'f;

fn idents_in_stmt(s: &mut Stmt, f: &mut IdentFn<'_>) {
    match s {
        Stmt::BadStmt(_) | Stmt::EmptyStmt(_) | Stmt::BranchStmt(_) => {}
        Stmt::DeclStmt(s) => idents_in_decl(&mut s.decl, f),
        Stmt::LabeledStmt(s) => idents_in_stmt(&mut s.stmt, f),
        Stmt::ExprStmt(s) => idents_in_expr(&mut s.x, f),
        Stmt::SendStmt(s) => {
            idents_in_expr(&mut s.chan_, f);
            idents_in_expr(&mut s.value, f);
        }
        Stmt::IncDecStmt(s) => idents_in_expr(&mut s.x, f),
        Stmt::AssignStmt(s) => {
            for e in s.lhs.iter_mut().chain(s.rhs.iter_mut()) {
                idents_in_expr(e, f);
            }
        }
        Stmt::GoStmt(s) => idents_in_call(&mut s.call, f),
        Stmt::DeferStmt(s) => idents_in_call(&mut s.call, f),
        Stmt::ReturnStmt(s) => {
            for e in &mut s.results {
                idents_in_expr(e, f);
            }
        }
        Stmt::BlockStmt(b) => idents_in_block(b, f),
        Stmt::IfStmt(s) => {
            if let Some(init) = &mut s.init {
                idents_in_stmt(init, f);
            }
            idents_in_expr(&mut s.cond, f);
            idents_in_block(&mut s.body, f);
            if let Some(e) = &mut s.else_ {
                idents_in_stmt(e, f);
            }
        }
        Stmt::CaseClause(s) => {
            for e in &mut s.list {
                idents_in_expr(e, f);
            }
            for st in &mut s.body {
                idents_in_stmt(st, f);
            }
        }
        Stmt::SwitchStmt(s) => {
            if let Some(init) = &mut s.init {
                idents_in_stmt(init, f);
            }
            if let Some(t) = &mut s.tag {
                idents_in_expr(t, f);
            }
            idents_in_block(&mut s.body, f);
        }
        Stmt::TypeSwitchStmt(s) => {
            if let Some(init) = &mut s.init {
                idents_in_stmt(init, f);
            }
            idents_in_stmt(&mut s.assign, f);
            idents_in_block(&mut s.body, f);
        }
        Stmt::CommClause(s) => {
            if let Some(c) = &mut s.comm {
                idents_in_stmt(c, f);
            }
            for st in &mut s.body {
                idents_in_stmt(st, f);
            }
        }
        Stmt::SelectStmt(s) => idents_in_block(&mut s.body, f),
        Stmt::ForStmt(s) => {
            if let Some(init) = &mut s.init {
                idents_in_stmt(init, f);
            }
            if let Some(c) = &mut s.cond {
                idents_in_expr(c, f);
            }
            if let Some(p) = &mut s.post {
                idents_in_stmt(p, f);
            }
            idents_in_block(&mut s.body, f);
        }
        Stmt::RangeStmt(s) => {
            if let Some(k) = &mut s.key {
                idents_in_expr(k, f);
            }
            if let Some(v) = &mut s.value {
                idents_in_expr(v, f);
            }
            idents_in_expr(&mut s.x, f);
            idents_in_block(&mut s.body, f);
        }
    }
}

fn idents_in_block(b: &mut BlockStmt, f: &mut IdentFn<'_>) {
    for s in &mut b.list {
        idents_in_stmt(s, f);
    }
}

fn idents_in_call(c: &mut CallExpr, f: &mut IdentFn<'_>) {
    idents_in_expr(&mut c.fun, f);
    for a in &mut c.args {
        idents_in_expr(a, f);
    }
}

fn idents_in_fields(fl: &mut FieldList, f: &mut IdentFn<'_>) {
    for field in &mut fl.list {
        if let Some(t) = &mut field.ty {
            idents_in_expr(t, f);
        }
    }
}

fn idents_in_decl(d: &mut Decl, f: &mut IdentFn<'_>) {
    let Decl::GenDecl(d) = d else { return };
    for sp in &mut d.specs {
        match sp {
            Spec::ValueSpec(sp) => {
                if let Some(t) = &mut sp.ty {
                    idents_in_expr(t, f);
                }
                for v in &mut sp.values {
                    idents_in_expr(v, f);
                }
            }
            Spec::TypeSpec(sp) => {
                if let Some(tp) = &mut sp.type_params {
                    idents_in_fields(tp, f);
                }
                idents_in_expr(&mut sp.ty, f);
            }
            Spec::ImportSpec(_) => {}
        }
    }
}

fn idents_in_expr(e: &mut Expr, f: &mut IdentFn<'_>) {
    match e {
        Expr::Ident(id) => f(id),
        Expr::BadExpr(_) | Expr::BasicLit(_) => {}
        Expr::Ellipsis(x) => {
            if let Some(elt) = &mut x.elt {
                idents_in_expr(elt, f);
            }
        }
        Expr::FuncLit(x) => {
            if let Some(p) = &mut x.ty.params {
                idents_in_fields(p, f);
            }
            if let Some(r) = &mut x.ty.results {
                idents_in_fields(r, f);
            }
            idents_in_block(&mut x.body, f);
        }
        Expr::CompositeLit(x) => {
            if let Some(t) = &mut x.ty {
                idents_in_expr(t, f);
            }
            for elt in &mut x.elts {
                idents_in_expr(elt, f);
            }
        }
        Expr::ParenExpr(x) => idents_in_expr(&mut x.x, f),
        Expr::SelectorExpr(x) => idents_in_expr(&mut x.x, f),
        Expr::IndexExpr(x) => {
            idents_in_expr(&mut x.x, f);
            idents_in_expr(&mut x.index, f);
        }
        Expr::IndexListExpr(x) => {
            idents_in_expr(&mut x.x, f);
            for i in &mut x.indices {
                idents_in_expr(i, f);
            }
        }
        Expr::SliceExpr(x) => {
            idents_in_expr(&mut x.x, f);
            for p in [&mut x.low, &mut x.high, &mut x.max].into_iter().flatten() {
                idents_in_expr(p, f);
            }
        }
        Expr::TypeAssertExpr(x) => {
            idents_in_expr(&mut x.x, f);
            if let Some(t) = &mut x.ty {
                idents_in_expr(t, f);
            }
        }
        Expr::CallExpr(x) => idents_in_call(x, f),
        Expr::StarExpr(x) => idents_in_expr(&mut x.x, f),
        Expr::UnaryExpr(x) => idents_in_expr(&mut x.x, f),
        Expr::BinaryExpr(x) => {
            idents_in_expr(&mut x.x, f);
            idents_in_expr(&mut x.y, f);
        }
        Expr::KeyValueExpr(x) => {
            idents_in_expr(&mut x.key, f);
            idents_in_expr(&mut x.value, f);
        }
        Expr::ArrayType(x) => {
            if let Some(l) = &mut x.len {
                idents_in_expr(l, f);
            }
            idents_in_expr(&mut x.elt, f);
        }
        Expr::StructType(x) => idents_in_fields(&mut x.fields, f),
        Expr::FuncType(x) => {
            if let Some(p) = &mut x.params {
                idents_in_fields(p, f);
            }
            if let Some(r) = &mut x.results {
                idents_in_fields(r, f);
            }
        }
        Expr::InterfaceType(x) => idents_in_fields(&mut x.methods, f),
        Expr::MapType(x) => {
            idents_in_expr(&mut x.key, f);
            idents_in_expr(&mut x.value, f);
        }
        Expr::ChanType(x) => idents_in_expr(&mut x.value, f),
    }
}
