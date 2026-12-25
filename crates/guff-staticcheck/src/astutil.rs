//! `honnef.co/go/tools/go/ast/astutil`, `pattern.matchAST`, and the synthetic
//! nodes the checks hand to go/printer.
//!
//! Upstream never assembles a replacement out of strings: it builds an AST
//! whose leaves are the original nodes and prints that. The difference shows
//! wherever the printer has a say — it parenthesizes `*p` under a selector and
//! `a || b` under `&&`, picks the blanks around a binary operator from its
//! depth, and keeps the line breaks between the original leaves.

use guff::ast::{
    AssignStmt, BinaryExpr, CallExpr, Expr, Field, FieldList, FuncType, Ident, ParenExpr,
    SelectorExpr, SliceExpr, StarExpr, Stmt, UnaryExpr,
};
use guff::token::Token;
use guff::walk::{expr_ref, preorder_prune, NodeRef};
pub(crate) use guff_analysis::code::unparen;
use guff_analysis::Pass;
use guff_types::arena::{TypeData, TypeId};
use guff_types::basic::Basic;

use crate::render::render_expr;

/// `astutil.NegateDeMorgan`: the negation as a new tree whose leaves are the
/// original nodes, positions and all. Synthetic nodes carry no position, as
/// upstream's `&ast.BinaryExpr{}` / `&ast.UnaryExpr{}` do, so go/printer lays
/// them out from the leaves.
pub(crate) fn negate_de_morgan(expr: &Expr, recursive: bool) -> Expr {
    match expr {
        Expr::BinaryExpr(b) => {
            let (op, x, y) = match b.op {
                Token::EQL => (Token::NEQ, (*b.x).clone(), (*b.y).clone()),
                Token::LSS => (Token::GEQ, (*b.x).clone(), (*b.y).clone()),
                Token::GTR => (Token::LEQ, (*b.x).clone(), (*b.y).clone()),
                Token::NEQ => (Token::EQL, (*b.x).clone(), (*b.y).clone()),
                Token::LEQ => (Token::GTR, (*b.x).clone(), (*b.y).clone()),
                Token::GEQ => (Token::LSS, (*b.x).clone(), (*b.y).clone()),
                Token::LAND => (
                    Token::LOR,
                    negate_de_morgan(&b.x, recursive),
                    negate_de_morgan(&b.y, recursive),
                ),
                Token::LOR => (
                    Token::LAND,
                    negate_de_morgan(&b.x, recursive),
                    negate_de_morgan(&b.y, recursive),
                ),
                // Upstream leaves `out` zero-valued here; a boolean binary
                // expression under `!` has no other operator.
                _ => return not(expr.clone()),
            };
            Expr::BinaryExpr(BinaryExpr {
                x: Box::new(x),
                op_pos: Default::default(),
                op,
                y: Box::new(y),
                id: 0,
            })
        }
        Expr::ParenExpr(p) => {
            if recursive {
                paren(negate_de_morgan(&p.x, recursive))
            } else {
                not(expr.clone())
            }
        }
        Expr::UnaryExpr(u) if u.op == Token::NOT => (*u.x).clone(),
        _ => not(expr.clone()),
    }
}

pub(crate) fn not(x: Expr) -> Expr {
    Expr::UnaryExpr(UnaryExpr {
        op_pos: Default::default(),
        op: Token::NOT,
        x: Box::new(x),
        id: 0,
    })
}

pub(crate) fn paren(x: Expr) -> Expr {
    Expr::ParenExpr(ParenExpr {
        lparen: Default::default(),
        x: Box::new(x),
        rparen: Default::default(),
        id: 0,
    })
}

/// `astutil.CopyExpr` fails on a `*ast.FuncLit` or `*ast.FuncType` anywhere it
/// descends — everywhere but inside struct and interface types, which it
/// copies shallowly — and the check then reports nothing at all.
pub(crate) fn copyable(expr: &Expr) -> bool {
    let mut ok = true;
    preorder_prune(expr_ref(expr), |node| {
        if !ok {
            return false;
        }
        match node {
            NodeRef::FuncLit(_) | NodeRef::FuncType(_) => {
                ok = false;
                false
            }
            NodeRef::StructType(_) | NodeRef::InterfaceType(_) => false,
            _ => true,
        }
    });
    ok
}

/// Every expression directly below `e`, in the places `astutil.Apply` visits.
///
/// Struct and interface types are not entered: their field types are not
/// rewritten here. Upstream strips parentheses there too, and — because
/// `CopyExpr` copies those types and an IndexListExpr's `Indices` shallowly —
/// does so in the original tree, so even its unsimplified renders lose them.
/// That side effect is not reproduced.
pub(crate) fn for_each_child_mut(e: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
    match e {
        Expr::CompositeLit(c) => {
            if let Some(t) = c.ty.as_deref_mut() {
                f(t);
            }
            c.elts.iter_mut().for_each(|x| f(x));
        }
        Expr::ParenExpr(p) => f(&mut p.x),
        Expr::SelectorExpr(s) => f(&mut s.x),
        Expr::IndexExpr(i) => {
            f(&mut i.x);
            f(&mut i.index);
        }
        Expr::IndexListExpr(i) => {
            f(&mut i.x);
            i.indices.iter_mut().for_each(|x| f(x));
        }
        Expr::SliceExpr(s) => {
            f(&mut s.x);
            for x in [&mut s.low, &mut s.high, &mut s.max].into_iter().flatten() {
                f(x);
            }
        }
        Expr::TypeAssertExpr(t) => {
            f(&mut t.x);
            if let Some(ty) = t.ty.as_deref_mut() {
                f(ty);
            }
        }
        Expr::CallExpr(c) => {
            f(&mut c.fun);
            c.args.iter_mut().for_each(|x| f(x));
        }
        Expr::StarExpr(s) => f(&mut s.x),
        Expr::UnaryExpr(u) => f(&mut u.x),
        Expr::BinaryExpr(b) => {
            f(&mut b.x);
            f(&mut b.y);
        }
        Expr::KeyValueExpr(kv) => {
            f(&mut kv.key);
            f(&mut kv.value);
        }
        Expr::ArrayType(a) => {
            if let Some(l) = a.len.as_deref_mut() {
                f(l);
            }
            f(&mut a.elt);
        }
        Expr::MapType(m) => {
            f(&mut m.key);
            f(&mut m.value);
        }
        Expr::ChanType(c) => f(&mut c.value),
        Expr::Ellipsis(el) => {
            if let Some(x) = el.elt.as_deref_mut() {
                f(x);
            }
        }
        Expr::BadExpr(_)
        | Expr::Ident(_)
        | Expr::BasicLit(_)
        | Expr::FuncLit(_)
        | Expr::StructType(_)
        | Expr::FuncType(_)
        | Expr::InterfaceType(_) => {}
    }
}

fn placeholder() -> Expr {
    Expr::Ident(Ident::new_ident("_"))
}

/// One `astutil.Apply` pass of `SimplifyParentheses`'s `post`: bottom-up, drop
/// every `ParenExpr`, and turn `x op (y op z)` into `(x op y) op z` — for any
/// operator, associative or not, as upstream does. Returns whether anything
/// changed.
fn simplify_pass(e: &mut Expr) -> bool {
    let mut changed = false;
    for_each_child_mut(e, &mut |c| changed |= simplify_pass(c));
    if let Expr::ParenExpr(p) = e {
        let x = std::mem::replace(&mut *p.x, placeholder());
        *e = x;
        changed = true;
    }
    let rotate = matches!(e, Expr::BinaryExpr(b) if matches!(&*b.y, Expr::BinaryExpr(r) if r.op == b.op));
    if rotate {
        let Expr::BinaryExpr(mut root) = std::mem::replace(e, placeholder()) else {
            unreachable!()
        };
        let Expr::BinaryExpr(mut pivot) = std::mem::replace(&mut *root.y, placeholder()) else {
            unreachable!()
        };
        root.y = std::mem::replace(&mut pivot.x, Box::new(placeholder()));
        pivot.x = Box::new(Expr::BinaryExpr(root));
        *e = Expr::BinaryExpr(pivot);
        changed = true;
    }
    changed
}

/// `astutil.SimplifyParentheses`. go/printer puts back the parentheses the
/// operator precedences need.
pub(crate) fn simplify_parentheses(mut e: Expr) -> Expr {
    while simplify_pass(&mut e) {}
    e
}

// Synthetic nodes: no positions, as upstream's `&ast.X{…}` literals have none.

pub(crate) fn ident(name: &str) -> Expr {
    Expr::Ident(Ident::new_ident(name))
}

pub(crate) fn selector(x: Expr, sel: &str) -> Expr {
    Expr::SelectorExpr(SelectorExpr {
        x: Box::new(x),
        sel: Ident::new_ident(sel),
        id: 0,
    })
}

pub(crate) fn call(fun: Expr, args: Vec<Expr>) -> Expr {
    Expr::CallExpr(CallExpr {
        fun: Box::new(fun),
        lparen: Default::default(),
        args,
        ellipsis: Default::default(),
        rparen: Default::default(),
        id: 0,
    })
}

pub(crate) fn unary(op: Token, x: Expr) -> Expr {
    Expr::UnaryExpr(UnaryExpr {
        op_pos: Default::default(),
        op,
        x: Box::new(x),
        id: 0,
    })
}

pub(crate) fn binary(x: Expr, op: Token, y: Expr) -> Expr {
    Expr::BinaryExpr(BinaryExpr {
        x: Box::new(x),
        op_pos: Default::default(),
        op,
        y: Box::new(y),
        id: 0,
    })
}

pub(crate) fn star(x: Expr) -> Expr {
    Expr::StarExpr(StarExpr {
        star: Default::default(),
        x: Box::new(x),
        id: 0,
    })
}

/// `x[:]`
pub(crate) fn slice_all(x: Expr) -> Expr {
    Expr::SliceExpr(SliceExpr {
        x: Box::new(x),
        lbrack: Default::default(),
        low: None,
        high: None,
        max: None,
        slice3: false,
        rbrack: Default::default(),
        id: 0,
    })
}

/// `lhs = rhs`
pub(crate) fn assign(lhs: Expr, rhs: Expr) -> Stmt {
    Stmt::AssignStmt(AssignStmt {
        lhs: vec![lhs],
        tok_pos: Default::default(),
        tok: Some(Token::ASSIGN),
        rhs: vec![rhs],
    })
}

fn opt(a: Option<&Expr>, b: Option<&Expr>, eq: fn(&Expr, &Expr) -> bool) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => eq(a, b),
        _ => false,
    }
}

fn all(a: &[Expr], b: &[Expr], eq: impl Fn(&Expr, &Expr) -> bool) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| eq(a, b))
}

/// `untagged` is the answer for two fields that both have no tag.
fn fields(
    a: &FieldList,
    b: &FieldList,
    untagged: bool,
    eq: impl Fn(&Expr, &Expr) -> bool,
) -> bool {
    let field = |a: &Field, b: &Field| {
        a.names.len() == b.names.len()
            && a.names.iter().zip(&b.names).all(|(a, b)| a.name == b.name)
            && match (&a.ty, &b.ty) {
                (None, None) => true,
                (Some(a), Some(b)) => eq(a, b),
                _ => false,
            }
            && match (&a.tag, &b.tag) {
                (None, None) => untagged,
                (Some(a), Some(b)) => a.kind == b.kind && a.value == b.value,
                _ => false,
            }
    };
    a.list.len() == b.list.len() && a.list.iter().zip(&b.list).all(|(a, b)| field(a, b))
}

/// `astutil.Equal`, quirks included.
///
/// Not paren-insensitive: a `ParenExpr` equals only another `ParenExpr`, so
/// `if x == 1 … else if (x) == 3` is a chain upstream refuses to call a tagged
/// switch. Two composite literals of one type and length are equal whatever
/// their elements are (upstream's loop compares `b.Elts[i]` with itself), a
/// channel type's element and a call's ellipsis position do not count, and
/// upstream panics on a `FuncType`, which answers `false` here.
pub(crate) fn equal(a: &Expr, b: &Expr) -> bool {
    use Expr as E;
    match (a, b) {
        (E::BasicLit(a), E::BasicLit(b)) => a.kind == b.kind && a.value == b.value,
        (E::BinaryExpr(a), E::BinaryExpr(b)) => {
            a.op == b.op && equal(&a.x, &b.x) && equal(&a.y, &b.y)
        }
        (E::CallExpr(a), E::CallExpr(b)) => {
            all(&a.args, &b.args, equal)
                && equal(&a.fun, &b.fun)
                && a.ellipsis.is_valid() == b.ellipsis.is_valid()
        }
        (E::CompositeLit(a), E::CompositeLit(b)) => {
            a.elts.len() == b.elts.len()
                && opt(a.ty.as_deref(), b.ty.as_deref(), equal)
                && a.incomplete == b.incomplete
        }
        (E::Ident(a), E::Ident(b)) => a.name == b.name,
        (E::IndexExpr(a), E::IndexExpr(b)) => equal(&a.x, &b.x) && equal(&a.index, &b.index),
        (E::IndexListExpr(a), E::IndexListExpr(b)) => {
            all(&a.indices, &b.indices, equal) && equal(&a.x, &b.x)
        }
        (E::KeyValueExpr(a), E::KeyValueExpr(b)) => {
            equal(&a.key, &b.key) && equal(&a.value, &b.value)
        }
        (E::ParenExpr(a), E::ParenExpr(b)) => equal(&a.x, &b.x),
        (E::SelectorExpr(a), E::SelectorExpr(b)) => {
            a.sel.name == b.sel.name && equal(&a.x, &b.x)
        }
        (E::SliceExpr(a), E::SliceExpr(b)) => {
            equal(&a.x, &b.x)
                && opt(a.low.as_deref(), b.low.as_deref(), equal)
                && opt(a.high.as_deref(), b.high.as_deref(), equal)
                && opt(a.max.as_deref(), b.max.as_deref(), equal)
                && a.slice3 == b.slice3
        }
        (E::StarExpr(a), E::StarExpr(b)) => equal(&a.x, &b.x),
        (E::TypeAssertExpr(a), E::TypeAssertExpr(b)) => {
            equal(&a.x, &b.x) && opt(a.ty.as_deref(), b.ty.as_deref(), equal)
        }
        (E::UnaryExpr(a), E::UnaryExpr(b)) => a.op == b.op && equal(&a.x, &b.x),
        (E::MapType(a), E::MapType(b)) => equal(&a.key, &b.key) && equal(&a.value, &b.value),
        (E::ArrayType(a), E::ArrayType(b)) => {
            opt(a.len.as_deref(), b.len.as_deref(), equal) && equal(&a.elt, &b.elt)
        }
        (E::Ellipsis(a), E::Ellipsis(b)) => opt(a.elt.as_deref(), b.elt.as_deref(), equal),
        (E::InterfaceType(a), E::InterfaceType(b)) => {
            a.incomplete == b.incomplete && fields(&a.methods, &b.methods, true, equal)
        }
        (E::StructType(a), E::StructType(b)) => {
            a.incomplete == b.incomplete && fields(&a.fields, &b.fields, true, equal)
        }
        (E::ChanType(a), E::ChanType(b)) => {
            a.dir == b.dir && a.arrow.is_valid() == b.arrow.is_valid()
        }
        _ => false,
    }
}

/// `pattern.matchAST`: what a recalled binding asks of its second occurrence.
/// Field by field, skipping positions, objects and comments, and looking
/// through a `ParenExpr` on either side at every level.
///
/// Two fields without a tag never match: upstream compares the nil
/// `*ast.BasicLit`s as `ast.Node`s, which are not nil interfaces, and finds
/// no case for them. So `func() int { … }` does not match itself.
pub(crate) fn match_ast(pass: &Pass<'_>, a: &Expr, b: &Expr) -> bool {
    use Expr as E;
    let eq = |a: &Expr, b: &Expr| match_ast(pass, a, b);
    let opt = |a: Option<&Expr>, b: Option<&Expr>| match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => match_ast(pass, a, b),
        _ => false,
    };
    let func = |a: &FuncType, b: &FuncType| {
        [
            (&a.type_params, &b.type_params),
            (&a.params, &b.params),
            (&a.results, &b.results),
        ]
        .into_iter()
        .all(|(a, b)| match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => fields(a, b, false, eq),
            _ => false,
        })
    };
    match (unparen(a), unparen(b)) {
        (E::Ident(a), E::Ident(b)) => a.name == b.name,
        (E::BasicLit(a), E::BasicLit(b)) => a.kind == b.kind && a.value == b.value,
        (E::Ellipsis(a), E::Ellipsis(b)) => opt(a.elt.as_deref(), b.elt.as_deref()),
        // The statements are compared as text.
        (x @ E::FuncLit(a), y @ E::FuncLit(b)) => {
            func(&a.ty, &b.ty) && render_expr(pass, x) == render_expr(pass, y)
        }
        (E::CompositeLit(a), E::CompositeLit(b)) => {
            a.incomplete == b.incomplete
                && opt(a.ty.as_deref(), b.ty.as_deref())
                && all(&a.elts, &b.elts, eq)
        }
        (E::SelectorExpr(a), E::SelectorExpr(b)) => a.sel.name == b.sel.name && eq(&a.x, &b.x),
        (E::IndexExpr(a), E::IndexExpr(b)) => eq(&a.x, &b.x) && eq(&a.index, &b.index),
        (E::IndexListExpr(a), E::IndexListExpr(b)) => {
            eq(&a.x, &b.x) && all(&a.indices, &b.indices, eq)
        }
        (E::SliceExpr(a), E::SliceExpr(b)) => {
            a.slice3 == b.slice3
                && eq(&a.x, &b.x)
                && opt(a.low.as_deref(), b.low.as_deref())
                && opt(a.high.as_deref(), b.high.as_deref())
                && opt(a.max.as_deref(), b.max.as_deref())
        }
        (E::TypeAssertExpr(a), E::TypeAssertExpr(b)) => {
            eq(&a.x, &b.x) && opt(a.ty.as_deref(), b.ty.as_deref())
        }
        (E::CallExpr(a), E::CallExpr(b)) => eq(&a.fun, &b.fun) && all(&a.args, &b.args, eq),
        (E::StarExpr(a), E::StarExpr(b)) => eq(&a.x, &b.x),
        (E::UnaryExpr(a), E::UnaryExpr(b)) => a.op == b.op && eq(&a.x, &b.x),
        (E::BinaryExpr(a), E::BinaryExpr(b)) => {
            a.op == b.op && eq(&a.x, &b.x) && eq(&a.y, &b.y)
        }
        (E::KeyValueExpr(a), E::KeyValueExpr(b)) => eq(&a.key, &b.key) && eq(&a.value, &b.value),
        (E::ArrayType(a), E::ArrayType(b)) => {
            opt(a.len.as_deref(), b.len.as_deref()) && eq(&a.elt, &b.elt)
        }
        (E::StructType(a), E::StructType(b)) => {
            a.incomplete == b.incomplete && fields(&a.fields, &b.fields, false, eq)
        }
        (E::FuncType(a), E::FuncType(b)) => func(a, b),
        (E::InterfaceType(a), E::InterfaceType(b)) => {
            a.incomplete == b.incomplete && fields(&a.methods, &b.methods, false, eq)
        }
        (E::MapType(a), E::MapType(b)) => eq(&a.key, &b.key) && eq(&a.value, &b.value),
        (E::ChanType(a), E::ChanType(b)) => a.dir == b.dir && eq(&a.value, &b.value),
        _ => false,
    }
}


/// The terms of `typeutil.NewTypeSet(typ)`: a type parameter's are its
/// constraint's, an interface's are its own — none, for an interface a
/// variable can have — and every other type is its single term. Empty when the
/// type set is empty or unconstrained.
pub(crate) fn type_terms(pass: &Pass<'_>, typ: TypeId) -> Vec<TypeId> {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return Vec::new();
    };
    let arena = &artifacts.types;
    let bound = match arena.get(guff_types::unalias_readonly(arena, typ)) {
        TypeData::TypeParam(tp) => match tp.constraint() {
            Some(bound) => bound,
            None => return Vec::new(),
        },
        _ => typ,
    };
    let TypeData::Interface(iface) = arena.get(bound.underlying(arena)) else {
        return vec![bound];
    };
    let mut terms = Vec::new();
    if let Some(tset) = iface.cached_typeset() {
        tset.is(|_tilde, term| {
            terms.extend(term);
            true
        });
    }
    terms
}

/// `typeutil.All` over the basic types of the terms of expression `id`'s type: every term's
/// underlying type is basic and satisfies `f`, and there is at least one.
pub(crate) fn all_terms_basic(pass: &Pass<'_>, id: u32, f: impl Fn(&Basic) -> bool) -> bool {
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return false;
    };
    let Some(tav) = info.types.get(&id) else {
        return false;
    };
    let arena = &artifacts.types;
    let terms = type_terms(pass, tav.typ);
    !terms.is_empty()
        && terms.iter().all(|t| {
            matches!(arena.get(t.underlying(arena)), TypeData::Basic(b) if f(b))
        })
}
