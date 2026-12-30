//! Shared helpers for govet analyzers.

use std::collections::HashMap;

use guff::ast::{CallExpr, Expr, Field, FieldList, Ident, SelectorExpr};
use guff::position::Pos;
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::code;
use guff_analysis::comments::{self, Reparsed};
use guff_analysis::{refactor, Pass};
use guff_types::arena::{ObjectData, TypeData};
use guff_types::basic::BasicKind;
use guff_types::named::named_obj;
use guff_types::selection::SelectionKind;
use guff_types::signature::{signature_params, signature_recv, signature_results};
use guff_types::tuple::{tuple_at, tuple_len};
use guff_types::TypeId;

use crate::expreq::unparen;

pub fn imports_package(pass: &Pass<'_>, path: &str) -> bool {
    pass.pkg().imports.contains_key(path) || package_imports_path(pass, path)
}

fn package_imports_path(pass: &Pass<'_>, path: &str) -> bool {
    for file in pass.files() {
        for decl in &file.decls {
            let guff::ast::Decl::GenDecl(gd) = decl else {
                continue;
            };
            if gd.tok != Some(Token::IMPORT) {
                continue;
            }
            for spec in &gd.specs {
                let guff::ast::Spec::ImportSpec(is) = spec else {
                    continue;
                };
                if guff_types::resolver::validated_import_path(&is.path.value).is_ok_and(|p| p == path) {
                    return true;
                }
            }
        }
    }
    false
}

pub fn is_type_named(pass: &Pass<'_>, typ: TypeId, pkg_path: &str, name: &str) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    // Named-ness lives on the type itself (after unalias). `underlying()` is the
    // struct/interface/etc. and is never `TypeData::Named` for a completed type —
    // checking it made every `is_type_named` call fail (e.g. slog.Attr FPs).
    let typ = guff_types::alias::unalias_readonly(&artifacts.types, typ);
    let TypeData::Named(_) = artifacts.types.get(typ) else {
        return false;
    };
    let obj = named_obj(&artifacts.types, typ);
    if obj.name(&artifacts.objects) != name {
        return false;
    }
    match obj.pkg(&artifacts.objects) {
        Some(pkg) => artifacts.packages.get(pkg).path() == pkg_path,
        None => false,
    }
}

pub fn receiver_named_type(
    pass: &Pass<'_>,
    typ: TypeId,
) -> Option<(TypeId, guff_types::ObjectId)> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let u = guff_types::alias::unalias_readonly(&artifacts.types, typ);
    let elem = match artifacts.types.get(u) {
        TypeData::Pointer(p) => {
            guff_types::alias::unalias_readonly(&artifacts.types, p.elem())
        }
        TypeData::Named(_) => u,
        _ => return None,
    };
    let TypeData::Named(_) = artifacts.types.get(elem) else {
        return None;
    };
    Some((elem, named_obj(&artifacts.types, elem)))
}

pub fn is_method_named(
    pass: &Pass<'_>,
    call: &CallExpr,
    pkg_path: &str,
    recv_type: &str,
    method: &str,
) -> bool {
    let Some(obj) = static_callee(pass, call) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let ObjectData::Func(_) = artifacts.objects.get(obj) else {
        return false;
    };
    if !method.is_empty() && obj.name(&artifacts.objects) != method {
        return false;
    }
    let Some(sig) = obj.typ(&artifacts.objects) else {
        return false;
    };
    let Some(recv) = signature_recv(&artifacts.types, sig) else {
        return false;
    };
    let Some(recv_typ) = recv.typ(&artifacts.objects) else {
        return false;
    };
    // `typesinternal.IsMethodNamed` asks `ReceiverNamed`, which strips one
    // pointer: `(*testing.B).Loop`, `(*errgroup.Group).Go` and every method of
    // `*testing.F` have pointer receivers, and none of them matched.
    let u = guff_types::alias::unalias_readonly(&artifacts.types, recv_typ);
    let recv_typ = match artifacts.types.get(u) {
        TypeData::Pointer(p) => p.elem(),
        _ => recv_typ,
    };
    is_type_named(pass, recv_typ, pkg_path, recv_type)
}

pub fn is_function_named(pass: &Pass<'_>, call: &CallExpr, pkg_path: &str, name: &str) -> bool {
    let Some(obj) = static_callee(pass, call) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let ObjectData::Func(_) = artifacts.objects.get(obj) else {
        return false;
    };
    if obj.name(&artifacts.objects) != name {
        return false;
    }
    code::object_pkg_path(pass, obj).as_deref() == Some(pkg_path)
}

pub fn static_callee(pass: &Pass<'_>, call: &CallExpr) -> Option<guff_types::ObjectId> {
    code::call_target_object(pass, &call.fun)
}

pub fn is_builtin_named(pass: &Pass<'_>, expr: &Expr, name: &str) -> bool {
    let Expr::Ident(id) = unparen(expr) else {
        return false;
    };
    let Some(info) = pass.types_info() else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(obj) = info.uses.get(&id.id).copied() else {
        return false;
    };
    match artifacts.objects.get(obj) {
        ObjectData::Builtin(b) => b.name() == name,
        _ => false,
    }
}

/// Render an expression the way upstream diagnostics do.
///
/// Every `x/tools` pass that names an expression in its message builds the
/// string with `analysisutil.Format`, i.e. `go/printer` over the real fileset.
/// Matching a couple of node kinds and using a fixed word for the rest reads as
/// harmless and is not: `shift` used the literal `"x"`, so **every** shift whose
/// operand was not a bare identifier reported the letter x — `s.f << 10` and
/// `a[0] << 10` and `(i) << 10` all rendered identically, and none of them
/// matched upstream. `printf` had already hit this and fixed it locally
/// (`describe_arg`); this is that fix, shared.
pub fn format_expr(pass: &Pass<'_>, expr: &Expr) -> String {
    let mut buf: Vec<u8> = Vec::new();
    if guff::printer::fprint(&mut buf, pass.fset(), guff::printer::PrintNode::Expr(expr)).is_ok() {
        if let Ok(text) = String::from_utf8(buf) {
            return text;
        }
    }
    // Only reached if the printer or UTF-8 conversion fails.
    match expr {
        Expr::BasicLit(lit) => lit.value.clone(),
        Expr::Ident(id) => id.name.clone(),
        _ => String::new(),
    }
}

/// [`format_expr`], with the comments go/printer writes.
///
/// go/printer drops the comments of a lone node except the ones the parser hung
/// on a struct field, an interface method or a declaration, which it finds
/// through the node. The analysis AST has none, so an expression that holds
/// such a node and a comment is printed from a re-parse of its file, done at
/// most once per file.
#[derive(Default)]
pub struct ExprFormatter {
    /// Keyed on the package clause's position, which no two files share.
    reparsed: HashMap<Pos, Option<Reparsed>>,
}

impl ExprFormatter {
    pub fn format(&mut self, pass: &Pass<'_>, expr: &Expr) -> String {
        self.with_comments(pass, expr)
            .unwrap_or_else(|| format_expr(pass, expr))
    }

    fn with_comments(&mut self, pass: &Pass<'_>, expr: &Expr) -> Option<String> {
        let mut commentable = false;
        walk::preorder(walk::expr_ref(expr), |n| {
            commentable |= matches!(
                n,
                NodeRef::FuncLit(_) | NodeRef::StructType(_) | NodeRef::InterfaceType(_)
            );
            !commentable
        });
        if !commentable {
            return None;
        }
        let (pos, end) = (expr.pos(), expr.end());
        let src = comments::source_between(pass, pos, end)?;
        if !src.windows(2).any(|w| w == b"//" || w == b"/*") {
            return None;
        }
        let file = pass
            .files()
            .iter()
            .filter(|f| f.package <= pos)
            .max_by_key(|f| f.package)?;
        let rep = self
            .reparsed
            .entry(file.package)
            .or_insert_with(|| comments::reparse_with_comments(pass, file))
            .as_ref()?;
        let kind = walk::expr_ref(expr).kind();
        let decl = rep
            .file
            .decls
            .iter()
            .find(|d| rep.rebase(d.pos()) <= pos && end <= rep.rebase(d.end()))?;
        let mut twin = None;
        walk::preorder(walk::decl_ref(decl), |n| {
            if twin.is_none() && n.kind() == kind {
                twin = owned_expr(n)
                    .filter(|e| rep.rebase(e.pos()) == pos && rep.rebase(e.end()) == end);
            }
            twin.is_none()
        });
        let mut buf: Vec<u8> = Vec::new();
        guff::printer::fprint(&mut buf, &rep.fset, guff::printer::PrintNode::Expr(&twin?)).ok()?;
        String::from_utf8(buf).ok()
    }
}

/// `astutil.Format(x) == astutil.Format(y)`: whether go/printer writes the two
/// expressions the same way.
pub fn same_format(pass: &Pass<'_>, fmt: &mut ExprFormatter, x: &Expr, y: &Expr) -> bool {
    may_format_alike(x, y) && fmt.format(pass, x) == fmt.format(pass, y)
}

/// `false` only when the two texts must differ. Nearly every pair an assignment
/// holds does, and is settled here without printing it.
fn may_format_alike(x: &Expr, y: &Expr) -> bool {
    match (unparen(x), unparen(y)) {
        (Expr::Ident(a), Expr::Ident(b)) => a.name == b.name,
        (Expr::SelectorExpr(a), Expr::SelectorExpr(b)) => {
            a.sel.name == b.sel.name && may_format_alike(&a.x, &b.x)
        }
        (Expr::IndexExpr(a), Expr::IndexExpr(b)) => {
            may_format_alike(&a.x, &b.x) && may_format_alike(&a.index, &b.index)
        }
        (Expr::StarExpr(a), Expr::StarExpr(b)) => may_format_alike(&a.x, &b.x),
        (Expr::BasicLit(a), Expr::BasicLit(b)) => a.value == b.value,
        (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

/// Whether the file `id` is in declares the object it uses: go/parser's
/// `id.Obj != nil`, which only ever sees the declarations of one file.
pub fn declared_in_own_file(pass: &Pass<'_>, id: &Ident) -> bool {
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return false;
    };
    let obj = info
        .uses
        .get(&id.id)
        .copied()
        .or_else(|| info.defs.get(&id.id).copied().flatten());
    let Some(obj) = obj else {
        return false;
    };
    let pos = obj.pos(&artifacts.objects);
    pos != 0
        && refactor::enclosing_file(pass, id.pos().0 as u32)
            .is_some_and(|f| f.file_start.0 as u32 <= pos && pos < f.file_end.0 as u32)
}

/// The expression `n` refers to, for the kinds that can hold a function
/// literal, a struct type or an interface type.
fn owned_expr(n: NodeRef<'_>) -> Option<Expr> {
    Some(match n {
        NodeRef::FuncLit(x) => Expr::FuncLit(Box::new(x.clone())),
        NodeRef::CompositeLit(x) => Expr::CompositeLit(x.clone()),
        NodeRef::ParenExpr(x) => Expr::ParenExpr(x.clone()),
        NodeRef::SelectorExpr(x) => Expr::SelectorExpr(x.clone()),
        NodeRef::IndexExpr(x) => Expr::IndexExpr(x.clone()),
        NodeRef::IndexListExpr(x) => Expr::IndexListExpr(x.clone()),
        NodeRef::SliceExpr(x) => Expr::SliceExpr(x.clone()),
        NodeRef::TypeAssertExpr(x) => Expr::TypeAssertExpr(x.clone()),
        NodeRef::CallExpr(x) => Expr::CallExpr(x.clone()),
        NodeRef::StarExpr(x) => Expr::StarExpr(x.clone()),
        NodeRef::UnaryExpr(x) => Expr::UnaryExpr(x.clone()),
        NodeRef::BinaryExpr(x) => Expr::BinaryExpr(x.clone()),
        NodeRef::ArrayType(x) => Expr::ArrayType(x.clone()),
        NodeRef::StructType(x) => Expr::StructType(x.clone()),
        NodeRef::FuncType(x) => Expr::FuncType(Box::new(x.clone())),
        NodeRef::InterfaceType(x) => Expr::InterfaceType(x.clone()),
        NodeRef::MapType(x) => Expr::MapType(x.clone()),
        NodeRef::ChanType(x) => Expr::ChanType(x.clone()),
        _ => return None,
    })
}

/// Port of `typesinternal.NoEffects`: can this expression be evaluated without
/// observable side effects?
///
/// Upstream `assign` consults it before calling `x = x` a self-assignment, so
/// `a[f()] = a[f()]` is left alone — the two calls are two separate calls, and
/// deleting the statement would delete them. guff had no equivalent and
/// reported it.
pub fn no_effects(pass: &Pass<'_>, expr: &Expr) -> bool {
    use guff::walk::inspect;

    let mut ok = true;
    inspect(guff::walk::expr_ref(expr), |n| {
        let Some(n) = n else {
            return true; // post-order visit
        };
        match n {
            NodeRef::Ident(_)
            | NodeRef::BasicLit(_)
            | NodeRef::BinaryExpr(_)
            | NodeRef::ParenExpr(_)
            | NodeRef::SelectorExpr(_)
            | NodeRef::IndexExpr(_)
            | NodeRef::IndexListExpr(_)
            | NodeRef::SliceExpr(_)
            | NodeRef::TypeAssertExpr(_)
            | NodeRef::StarExpr(_)
            | NodeRef::CompositeLit(_)
            | NodeRef::KeyValueExpr(_)
            | NodeRef::FieldList(_)
            | NodeRef::Field(_)
            | NodeRef::Ellipsis(_) => {}

            // Type syntax: no effects, and no need to descend.
            NodeRef::ArrayType(_)
            | NodeRef::StructType(_)
            | NodeRef::ChanType(_)
            | NodeRef::FuncType(_)
            | NodeRef::MapType(_)
            | NodeRef::InterfaceType(_) => return false,

            // A receive `<-ch` has an effect; the other unary operators do not.
            NodeRef::UnaryExpr(u) => {
                if u.op == Token::ARROW {
                    ok = false;
                }
            }

            // A conversion `T(x)` has no effects; a call generally does, except
            // for the pure builtins.
            NodeRef::CallExpr(call) => {
                let is_conversion = pass
                    .types_info()
                    .and_then(|i| i.types.get(&call.fun.id()))
                    .map(|tv| tv.mode == guff_types::operand::OperandMode::TypeExpr)
                    .unwrap_or(false);
                if !is_conversion && !calls_pure_builtin(pass, call) {
                    ok = false;
                }
            }

            // A func literal is a value, not a call — but do not descend into
            // the effects in its body.
            NodeRef::FuncLit(_) => return false,

            _ => ok = false,
        }
        ok
    });
    ok
}

/// Port of `typesinternal.CallsPureBuiltin`. The excluded names matter as much
/// as the included ones: `append` and `copy` mutate, `panic` diverges.
fn calls_pure_builtin(pass: &Pass<'_>, call: &CallExpr) -> bool {
    const PURE: [&str; 9] = [
        "len", "cap", "complex", "imag", "real", "make", "new", "max", "min",
    ];
    PURE.iter().any(|n| is_builtin_named(pass, &call.fun, n))
}

pub fn expr_type(pass: &Pass<'_>, expr: &Expr) -> Option<TypeId> {
    let info = pass.types_info()?;
    info.types.get(&expr.id()).map(|tv| tv.typ)
}

pub fn expr_string_const(pass: &Pass<'_>, expr: &Expr) -> Option<String> {
    code::expr_to_string(pass, expr)
}

pub fn has_basic_kind(pass: &Pass<'_>, expr: &Expr, kind: BasicKind) -> bool {
    let Some(typ) = expr_type(pass, expr) else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    matches!(
        artifacts.types.get(typ.underlying(&artifacts.types)),
        TypeData::Basic(b) if b.kind() == kind
    )
}

pub fn is_unsafe_pointer_type(pass: &Pass<'_>, expr: &Expr) -> bool {
    has_basic_kind(pass, expr, BasicKind::UnsafePointer)
}

pub fn is_uintptr_type(pass: &Pass<'_>, expr: &Expr) -> bool {
    has_basic_kind(pass, expr, BasicKind::Uintptr)
}

pub fn root_ident<'a>(expr: &'a Expr) -> Option<&'a Ident> {
    match unparen(expr) {
        Expr::SelectorExpr(sel) => root_ident(&sel.x),
        Expr::Ident(id) => Some(id),
        _ => None,
    }
}

pub fn selection_kind(pass: &Pass<'_>, sel: &SelectorExpr) -> Option<SelectionKind> {
    let info = pass.types_info()?;
    info.selections.get(&sel.id).map(|s| s.kind())
}

pub fn method_expr_call(pass: &Pass<'_>, call: &CallExpr) -> bool {
    let Expr::SelectorExpr(sel) = unparen(&call.fun) else {
        return false;
    };
    selection_kind(pass, sel) == Some(SelectionKind::MethodExpr)
}

pub fn tuple_type_at(pass: &Pass<'_>, tuple: Option<TypeId>, i: usize) -> Option<TypeId> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let tuple = tuple?;
    let param = tuple_at(&artifacts.types, tuple, i);
    param.typ(&artifacts.objects)
}

pub fn tuple_len_of(pass: &Pass<'_>, tuple: Option<TypeId>) -> usize {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return 0;
    };
    tuple_len(&artifacts.types, tuple)
}

pub fn is_testing_type(pass: &Pass<'_>, typ: TypeId, name: &str) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let u = typ.underlying(&artifacts.types);
    let TypeData::Pointer(p) = artifacts.types.get(u) else {
        return false;
    };
    is_type_named(pass, p.elem(), "testing", name)
}

pub fn field_idents(field: &Field) -> &[Ident] {
    &field.names
}

pub fn is_in_test_file(pass: &Pass<'_>, pos: u32) -> bool {
    code::is_in_test_at(pass, pos)
}

pub fn is_main_package(pass: &Pass<'_>) -> bool {
    code::is_main(pass)
}

pub fn ident_def(pass: &Pass<'_>, id: &Ident) -> Option<guff_types::ObjectId> {
    let info = pass.types_info()?;
    info.defs.get(&id.id).and_then(|o| *o)
}

pub fn func_result_tuple(pass: &Pass<'_>, obj: guff_types::ObjectId) -> Option<TypeId> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let sig = obj.typ(&artifacts.objects)?;
    signature_results(&artifacts.types, sig)
}

pub fn func_param_tuple(pass: &Pass<'_>, obj: guff_types::ObjectId) -> Option<TypeId> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let sig = obj.typ(&artifacts.objects)?;
    signature_params(&artifacts.types, sig)
}

pub fn is_empty_interface(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let u = typ.underlying(&artifacts.types);
    if let TypeData::Interface(i) = artifacts.types.get(u) {
        i.num_explicit_methods() == 0 && i.num_embeddeds() == 0
    } else {
        false
    }
}

pub fn is_interface_type(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    matches!(
        artifacts.types.get(typ.underlying(&artifacts.types)),
        TypeData::Interface(_)
    )
}

pub fn object_pkg_path(pass: &Pass<'_>, obj: guff_types::ObjectId) -> Option<String> {
    code::object_pkg_path(pass, obj)
}

pub fn first_field_type(ft: &FieldList) -> Option<&Expr> {
    ft.list.first().and_then(|f| f.ty.as_ref())
}
