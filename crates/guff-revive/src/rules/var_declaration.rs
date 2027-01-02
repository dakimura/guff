//! `var-declaration` — drop redundant type or zero-value from var declarations.

use guff::ast::{Expr, Spec, ValueSpec};
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;
use guff_types::arena::TypeData;
use guff_types::basic::BasicKind;
use guff_types::predicates::is_untyped;
use guff_types::TypeId;

use crate::failure::Failure;
use crate::util::{is_blank, is_ident, is_interface_type_expr, type_of, unparen};

/// This rule cannot ride `shared_walk` (which never prunes): upstream's
/// visitor returns `nil` from **every** path of its `*ast.ValueSpec` case, so
/// the walk never descends into a declaration's value. A `var` inside a
/// function literal that initializes another `var` is therefore invisible to
/// upstream — which is most of a ginkgo suite, where everything lives under
/// `var _ = Describe("…", func() { … })`. The non-var/non-const `GenDecl` case
/// returns `nil` as well; here that falls out of pruning at every `GenDecl`,
/// since guff reads a var declaration's specs inline instead of walking into
/// them.
pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut failures = Vec::new();
    for file in pass.files() {
        walk::inspect(NodeRef::File(file), |n| {
            let Some(NodeRef::GenDecl(g)) = n else {
                return true;
            };
            if g.tok == Some(Token::VAR) {
                for spec in &g.specs {
                    if let Spec::ValueSpec(vs) = spec {
                        check_value_spec(pass, vs, &mut failures);
                    }
                }
            }
            false
        });
    }
    failures
}


/// `types.Identical` — structural, not id equality. See the gate in
/// [`check_value_spec`].
fn types_identical(pass: &Pass<'_>, a: TypeId, b: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let mut types = artifacts.types.clone();
    guff_types::predicates::identical(&mut types, &artifacts.objects, &artifacts.packages, a, b)
}

fn valid_type(pass: &Pass<'_>, t: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    if matches!(artifacts.types.get(t), TypeData::Basic(b) if b.kind() == BasicKind::Invalid) {
        return false;
    }
    !crate::util::type_string(pass, t).contains("invalid type")
}

fn check_value_spec(pass: &Pass<'_>, vs: &ValueSpec, failures: &mut Vec<Failure>) {
    if vs.names.len() != 1 || vs.ty.is_none() || vs.values.is_empty() {
        return;
    }
    let name = &vs.names[0];
    if is_blank(name) {
        return;
    }
    let ty = vs.ty.as_ref().expect("checked");
    let rhs = &vs.values[0];
    if is_zero_rhs(rhs, ty) {
        failures.push(Failure {
            end: Some(rhs.end().0 as u32),
            ..Failure::new(
            "var-declaration",
            rhs.pos().0 as u32,
            format!(
                "should drop = {} from declaration of var {}; it is the zero value",
                expr_lit(rhs),
                name.name
            )
            )
        });
        return;
    }
    if is_interface_type_expr(ty) {
        return;
    }
    let Some(lhs_typ) = type_of(pass, ty) else {
        return;
    };
    let Some(rhs_typ) = type_of(pass, rhs) else {
        return;
    };
    // Upstream's gate is `!types.Identical(lhsTyp, rhsTyp)` — *structural*
    // identity. A raw id comparison agrees only where the checker happens to
    // intern the two spellings to the same entry, so every anonymous composite
    // type was a silent miss: `var c chan struct{} = make(chan struct{})` went
    // unreported while `var m map[string]int = map[string]int{}` did not.
    //
    // `validType` comes first upstream: "type checking failed (often due to
    // missing imports)". revive resolves only the standard library, so that is
    // no rare case; it is decided by replaying the rule on revive's own type
    // information ([`crate::revive_types`]), where these types are invalid. An
    // alias of such a type is valid there: `type a = qual.Case` prints as `a`.
    if !valid_type(pass, lhs_typ) || !valid_type(pass, rhs_typ) {
        return;
    }
    if !types_identical(pass, lhs_typ, rhs_typ) {
        return;
    }
    // Upstream has exactly one gate here: `IsUntypedConst(rhs)` re-evaluates the
    // right-hand side *outside* assignment context, and the finding is dropped
    // only when the declared type is not the constant's default type. So
    // `var b int = 1` is reported and `var e int64 = 1` is not.
    //
    // guff used to carry a second gate — "the RHS names an untyped const but its
    // `Types` entry is typed, so skip" — which has no upstream counterpart and
    // fired on *every* literal, because a literal's `Types` entry always carries
    // the type the assignment gave it. That silenced the rule's entire common
    // case: `var a string = "x"`, `var b int = 1`, `var c float64 = 1.5`,
    // `var d bool = true` were all missed, and only a non-constant right-hand
    // side was ever reported. Found by `compat/fuzz.py`'s `littype` mutation,
    // which writes exactly this form from a `:=` (COMPAT-HARDENING §4,
    // 2026-08-13).
    if let Some(def) = untyped_const_default_name(pass, rhs) {
        if !is_ident(ty, def) {
            return;
        }
    }
    failures.push(Failure {
        end: Some(ty.end().0 as u32),
        ..Failure::new(
        "var-declaration",
        ty.pos().0 as u32,
        format!(
            "should omit type {} from declaration of var {}; it will be inferred from the right-hand side",
            crate::util::render_node(pass, ty),
            name.name
        )
        )
    });
}

/// Approximate revive's `File.IsUntypedConst`: detect RHS expressions that are
/// untyped constants (literals, named untyped consts, or ops over them) and
/// return their default type name (`"int"`, `"float64"`, …).
fn untyped_const_default_name(pass: &Pass<'_>, expr: &Expr) -> Option<&'static str> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;

    // Syntax and objects first, `Types` only as a fallback. Reading `Types`
    // first cannot answer this question: assignment context has already given
    // the operand the declared type, so `1` in `var e int64 = 1` comes back
    // `int64` and the comparison against the *default* type (`int`) can no
    // longer be made. Upstream sidesteps it by re-evaluating the expression in
    // a fresh context; here the answer is read off the literal's token kind and
    // the constant object's own type, which is the same information.
    match unparen(expr) {
        Expr::BasicLit(lit) => match lit.kind {
            Some(Token::INT) => Some("int"),
            Some(Token::FLOAT) => Some("float64"),
            Some(Token::IMAG) => Some("complex128"),
            Some(Token::CHAR) => Some("rune"),
            Some(Token::STRING) => Some("string"),
            _ => None,
        },
        Expr::Ident(id) if id.name == "true" || id.name == "false" => Some("bool"),
        Expr::Ident(id) => const_ident_default(pass, id.id()),
        Expr::SelectorExpr(sel) => const_ident_default(pass, sel.sel.id()),
        Expr::UnaryExpr(u) if matches!(u.op, Token::ADD | Token::SUB | Token::XOR) => {
            untyped_const_default_name(pass, &u.x)
        }
        // A shift has the type of its left operand, whatever the right one is
        // (the spec; `types.Eval` of `1 << shift` out of context is untyped
        // int). nerdctl's `var val byte = 1 << shift` is therefore an untyped
        // constant whose default, `int`, is not `byte`: silent upstream. guff
        // required both operands to be untyped constants, found `shift` was
        // not, and reported.
        Expr::BinaryExpr(b) if matches!(b.op, Token::SHL | Token::SHR) => {
            untyped_const_default_name(pass, &b.x)
        }
        Expr::BinaryExpr(b)
            if matches!(
                b.op,
                Token::ADD
                    | Token::SUB
                    | Token::MUL
                    | Token::QUO
                    | Token::REM
                    | Token::AND
                    | Token::OR
                    | Token::XOR
            ) =>
        {
            let l = untyped_const_default_name(pass, &b.x)?;
            let r = untyped_const_default_name(pass, &b.y)?;
            Some(max_default_name(l, r))
        }
        // A comparison is an untyped bool, constant or not; so is a logical
        // operation on untyped bools.
        Expr::BinaryExpr(b)
            if matches!(
                b.op,
                Token::EQL | Token::NEQ | Token::LSS | Token::LEQ | Token::GTR | Token::GEQ
            ) =>
        {
            Some("bool")
        }
        Expr::BinaryExpr(b) if matches!(b.op, Token::LAND | Token::LOR) => {
            untyped_const_default_name(pass, &b.x)?;
            untyped_const_default_name(pass, &b.y)
        }
        Expr::UnaryExpr(u) if u.op == Token::NOT => untyped_const_default_name(pass, &u.x),
        Expr::ParenExpr(p) => untyped_const_default_name(pass, &p.x),
        // `complex(2, 3)` is an untyped complex constant, `real`/`imag` of one
        // are untyped floats, and `min`/`max` of untyped constants are untyped
        // — the spec says so and `go/types` agrees, but the `Types` fallback
        // below cannot: assignment context has already retyped the call as the
        // declared type. Without this, `var c complex64 = complex(2, 3)`
        // compared `complex64` against nothing and the type read as redundant.
        // fiber's `state_test.go:339` is that line.
        Expr::CallExpr(call) => builtin_const_default_name(pass, call),
        // Not syntactically a constant: fall back to whatever the type checker
        // recorded, in case it is still untyped there.
        _ => {
            let info = pass.types_info()?;
            let tv = info.types.get(&expr.id())?;
            untyped_basic_default(&artifacts.types, tv.typ)
        }
    }
}

fn untyped_basic_default(
    arena: &guff_types::arena::TypeArena,
    typ: guff_types::TypeId,
) -> Option<&'static str> {
    if !is_untyped(arena, typ) {
        return None;
    }
    match arena.get(typ) {
        TypeData::Basic(b) => match b.kind() {
            BasicKind::UntypedBool => Some("bool"),
            BasicKind::UntypedInt => Some("int"),
            BasicKind::UntypedRune => Some("rune"),
            BasicKind::UntypedFloat => Some("float64"),
            BasicKind::UntypedComplex => Some("complex128"),
            BasicKind::UntypedString => Some("string"),
            _ => None,
        },
        _ => None,
    }
}

fn const_ident_default(pass: &Pass<'_>, node_id: u32) -> Option<&'static str> {
    use guff_types::arena::ObjectData;

    let info = pass.types_info()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let &obj = info.uses.get(&node_id)?;
    let ObjectData::Const(c) = artifacts.objects.get(obj) else {
        return None;
    };
    untyped_basic_default(&artifacts.types, c.typ())
}

/// The default type of a call to one of the constant builtins, when every
/// argument is itself an untyped constant. `len`/`cap` are deliberately absent:
/// the spec makes their result a *typed* `int`.
fn builtin_const_default_name(
    pass: &Pass<'_>,
    call: &guff::ast::CallExpr,
) -> Option<&'static str> {
    let Expr::Ident(name) = unparen(&call.fun) else {
        return None;
    };
    // A package-level `func complex(...)` of the user's own is not the builtin.
    let info = pass.types_info()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let &obj = info.uses.get(&name.id())?;
    if !matches!(
        artifacts.objects.get(obj),
        guff_types::arena::ObjectData::Builtin(_)
    ) {
        return None;
    }
    let args: Vec<&'static str> = call
        .args
        .iter()
        .map(|a| untyped_const_default_name(pass, a))
        .collect::<Option<Vec<_>>>()?;
    match name.name.as_str() {
        "complex" if args.len() == 2 => Some("complex128"),
        "real" | "imag" if args.len() == 1 => Some("float64"),
        "min" | "max" if !args.is_empty() => {
            Some(args.iter().copied().reduce(max_default_name).unwrap_or("int"))
        }
        _ => None,
    }
}

fn max_default_name(a: &'static str, b: &'static str) -> &'static str {
    const ORDER: &[&str] = &["int", "rune", "float64", "complex128", "bool", "string"];
    let ai = ORDER.iter().position(|&x| x == a).unwrap_or(0);
    let bi = ORDER.iter().position(|&x| x == b).unwrap_or(0);
    if ai >= bi {
        a
    } else {
        b
    }
}

/// A literal by `isZeroValue`, or `nil` whatever the declared type is. An
/// interface has no zero but nil: `var x any = 0` is not one.
fn is_zero_rhs(rhs: &Expr, ty: &Expr) -> bool {
    let lit = match rhs {
        Expr::Ident(id) => return id.name == "nil",
        Expr::BasicLit(lit) => lit,
        _ => return false,
    };
    !(is_ident(ty, "any") || is_interface_type_expr(ty))
        && matches!(
            lit.value.as_str(),
            "\"\"" | "``" | "0" | "0." | "0.0" | "0i" | "'\\x00'" | "'\\000'"
        )
}

fn expr_lit(expr: &Expr) -> &str {
    match expr {
        Expr::BasicLit(l) => &l.value,
        Expr::Ident(id) => &id.name,
        _ => unreachable!("is_zero_rhs accepts nothing else"),
    }
}
