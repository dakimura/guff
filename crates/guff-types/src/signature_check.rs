//! Checker portion of `signature.go` — building a `Signature` type from a
//! `FuncType` AST node (`go/ast`-shaped).
//!
//! **Chunk 24**: [`Checker::func_type`] (`Checker.funcType`), plus the helpers
//! `collect_params` (`collectParams`) and `collect_recv` (a simplified
//! `collectRecv`). Kept in its own `check_*`-style module so `signature.rs`
//! stays a pure data-structure port.
//!
//! ## Deferrals (chunk-24, see §8)
//!
//! - **Scopes**: the function scope is only open while the signature is built;
//!   the `Signature` struct has no `scope` field. `func_body` declares the
//!   parameters in the scope of the body. A name declared twice is reported
//!   here (`report_redeclared_params`). → D20.
//! - **Generics**: function/method type parameters (`collectTypeParams`) and
//!   receiver type parameters (`rparams`, `collectRecv`'s unpacking of
//!   `T[P]`) are deferred; a method with a type-parameter list still reports
//!   `InvalidMethodTypeParams`.
//! - `recordImplicit`/`recordTypeAndValue` are no-ops.
//! - `varType`'s constraint-interface rejection is not applied (we call `typ`).

use guff::ast::{Expr, Field, FieldList, FuncType, Ident};
use guff_types_errors::Code;

use crate::arena::{ObjectData, TypeData};
use crate::basic::BasicKind;
use crate::check::Checker;
use crate::instantiate::instantiate;
use crate::object::var::{new_param, VarKind};
use crate::operand::OperandMode;
use crate::pointer::new_pointer;
use crate::predicates::is_valid;
use crate::signature::{
    new_generic_signature_type,
};
use crate::slice::new_slice;
use crate::stmt::unparen;
use crate::subst::{make_subst_map, subst};
use crate::tuple::new_tuple;
use crate::typelists::bind_tparams;
use crate::typeparam::{set_constraint, type_param_constraint};
use crate::{ObjectId, TypeId, TypeParamList};

/// What [`Checker::instantiated_recv_base`] found on a receiver's alias chain.
enum RecvAliasChain {
    /// No instance and no cycle.
    Ok,
    /// An instance of a generic type (`cannot define new methods on
    /// instantiated type`).
    Instantiated(TypeId),
    /// An alias that refers to itself (invalid in go/types).
    Cyclic,
}

impl Checker {
    /// Build a `Signature` type from an optional receiver field list and a
    /// function-type AST node.
    ///
    /// Equivalent to `Checker.funcType` (acyclic, non-generic subset). Returns
    /// the new `Signature`'s `TypeId`.
    pub fn func_type(&mut self, recv_par: Option<&FieldList>, ftyp: &FuncType) -> TypeId {
        // Open a function scope so type parameters (and, in the body, the named
        // parameters) resolve without leaking into the enclosing (file) scope.
        // The signature carries no scope field (D20), so this scope is used
        // only transiently for resolving parameter types; `func_body` opens a
        // fresh scope and re-declares the parameters and type parameters.
        self.open_scope(ftyp.func.0 as u32, 0, "function");

        // Collect the method receiver, if any.
        let mut recv: Option<ObjectId> = None;
        let mut rparams: Option<TypeParamList> = None;
        if let Some(rp) = recv_par {
            if !rp.list.is_empty() {
                if rp.list.len() > 1 {
                    let at = rp.list[rp.list.len() - 1].pos().0 as u32;
                    self.error(at, Code::InvalidRecv, "method has multiple receivers");
                    // continue with the first one
                }
                let (r, rp_list) = self.collect_recv(&rp.list[0]);
                recv = r;
                rparams = rp_list;
            }
        }

        // Collect and declare function type parameters (chunk 35c). Since
        // Go 1.27 methods may declare their own as well; the version check is
        // in the resolver.
        let mut tparams: Option<crate::TypeParamList> = None;
        if let Some(tp) = ftyp.type_params.as_ref().filter(|fl| !fl.list.is_empty()) {
            let (ids, field_of) = self.declare_type_params(tp);
            if !ids.is_empty() {
                let tlist = bind_tparams(&mut self.types, ids.clone())
                    .expect("non-empty type-parameter list");
                // A function bound cannot reference the function itself, so the
                // order relative to bound resolution is immaterial here.
                self.resolve_type_param_bounds(tp, &ids, &field_of);
                tparams = Some(tlist);
            }
        }
        // DEFERRED: receiver type parameters (`rparams` from a `T[P]` receiver).

        // Collect ordinary parameters and results (type parameters now in scope).
        let (params, variadic) = self.collect_params(VarKind::Param, ftyp.params.as_ref());
        let (results, _) = self.collect_params(VarKind::Result, ftyp.results.as_ref());

        self.report_redeclared_params(recv, &params, &results);

        self.close_scope();

        let params_tuple = new_tuple(&mut self.types, &params);
        let results_tuple = new_tuple(&mut self.types, &results);
        new_generic_signature_type(
            &mut self.types,
            recv,
            rparams,
            tparams,
            params_tuple,
            results_tuple,
            variadic,
        )
    }

    /// Report a named receiver, parameter or result whose name is already taken
    /// by a type parameter of the function or by one before it.
    ///
    /// This is what `declare` / `declareParams` report at the end of
    /// `Checker.funcType`. The names are not inserted into the scope: it is
    /// transient here, and [`Checker::func_body`] declares them in the scope
    /// that becomes their parent.
    fn report_redeclared_params(&mut self, recv: Option<ObjectId>, params: &[ObjectId], results: &[ObjectId]) {
        let named = || {
            let all = recv.iter().chain(params).chain(results).copied();
            all.filter(|v| !matches!(v.name(&self.objects), "" | "_"))
        };
        let scope = self.scopes.get(self.env.scope.expect("function scope is open in func_type"));
        let clashes: Vec<(ObjectId, ObjectId)> = named()
            .enumerate()
            .filter_map(|(i, v)| {
                let name = v.name(&self.objects);
                let alt = scope
                    .lookup_local(name)
                    .or_else(|| named().take(i).find(|w| w.name(&self.objects) == name))?;
                Some((v, alt))
            })
            .collect();
        for (v, alt) in clashes {
            let msg = format!("{} redeclared in this block", v.name(&self.objects));
            self.error_with_alt_decl(v.pos(&self.objects), Code::DuplicateDecl, msg, alt);
        }
    }

    /// Collect the parameters (or results) described by `list`, returning the
    /// `Var`s and whether the list is variadic.
    ///
    /// Equivalent to `Checker.collectParams`. The variadic last parameter's
    /// type is wrapped as `[]T` here (Go wraps it after the loop).
    fn collect_params(&mut self, kind: VarKind, list: Option<&FieldList>) -> (Vec<ObjectId>, bool) {
        let list = match list {
            Some(l) => l,
            None => return (Vec::new(), false),
        };

        let mut params: Vec<ObjectId> = Vec::new();
        let mut variadic = false;
        let mut named = false;
        let mut anonymous = false;
        let n = list.list.len();

        for (i, field) in list.list.iter().enumerate() {
            // Unwrap a trailing `...T` (Ellipsis); detect variadic.
            let mut is_variadic_field = false;
            let ftype: Option<Expr> = match &field.ty {
                Some(Expr::Ellipsis(el)) => {
                    if kind == VarKind::Param && i == n - 1 && field.names.len() <= 1 {
                        variadic = true;
                        is_variadic_field = true;
                    } else {
                        let at = el.ellipsis.0 as u32;
                        self.error(at, Code::InvalidSyntaxTree, "invalid use of ...");
                    }
                    el.elt.as_deref().cloned()
                }
                other => other.clone(),
            };

            let base = match &ftype {
                Some(e) => self.var_type(e),
                None => self.invalid_type(),
            };
            // For the variadic parameter, the Var's type is `[]base`.
            let typ = if is_variadic_field {
                new_slice(&mut self.types, base)
            } else {
                base
            };

            if !field.names.is_empty() {
                for name in &field.names {
                    if name.name.is_empty() {
                        self.error(
                            name.pos().0 as u32,
                            Code::InvalidSyntaxTree,
                            "anonymous parameter",
                        );
                    }
                    let par =
                        self.new_param_var(name.name.clone(), typ, kind, name.pos().0 as u32);
                    // Record the parameter/result definition (Go's declareParams
                    // → declare → recordDef). Recorded for `_` too.
                    self.record_def(name, Some(par));
                    params.push(par);
                }
                named = true;
            } else {
                let par = self.new_param_var(String::new(), typ, kind, field.pos().0 as u32);
                // Record the anonymous parameter/result's implicit Var on its
                // field node (Go `recordImplicit(field, par)`).
                self.record_implicit(field.id, par);
                params.push(par);
                anonymous = true;
            }
        }

        if named && anonymous {
            self.error(
                list.pos().0 as u32,
                Code::InvalidSyntaxTree,
                "list contains both named and anonymous parameters",
            );
        }

        (params, variadic)
    }

    /// Collect a method receiver `Var` and, for a parameterized receiver
    /// (`func (r T[P]) M()`), its receiver type-parameter list.
    ///
    /// Simplified `Checker.collectRecv`. For a non-generic receiver the type is
    /// resolved via `typ` (which handles `*T`). For a parameterized receiver
    /// the base generic type is resolved, the receiver type parameters are
    /// declared in the (already-open) function scope with bounds copied from
    /// the base type's parameters, and the base is instantiated with them.
    ///
    /// Like go/types, the receiver is validated by a delayed action
    /// ([`Checker::valid_recv`], `check.later`) at the receiver base type
    /// expression; a receiver naming an instance through an alias, or a
    /// parameterized receiver on a generic alias, is reported here and left
    /// invalid.
    ///
    /// **Deferred**: `mono.recordCanon`.
    fn collect_recv(&mut self, field: &Field) -> (Option<ObjectId>, Option<TypeParamList>) {
        let rtyp = match field.ty.as_ref() {
            Some(t) => t.clone(),
            None => return (None, None),
        };
        let (ptr, base, rtparam_names) = self.unpack_recv(&rtyp);
        let name = field
            .names
            .first()
            .map(|n| n.name.clone())
            .unwrap_or_default();

        if rtparam_names.is_empty() {
            // No receiver type parameters: typecheck the receiver type directly.
            let mut typ = self.var_type(&rtyp);
            // Defining new methods on instantiated (alias or defined) types is
            // not permitted: follow the literal pointer/alias chain.
            match self.instantiated_recv_base(typ) {
                RecvAliasChain::Instantiated(g) => {
                    let gs = self.type_str(g);
                    self.error(
                        base.pos().0 as u32,
                        Code::InvalidRecv,
                        format!("cannot define new methods on instantiated type {gs}"),
                    );
                    typ = self.invalid_type(); // avoid follow-on errors by valid_recv
                }
                // go/types invalidates such an alias when it declares it, so
                // the receiver is invalid and nothing more is reported here.
                RecvAliasChain::Cyclic => typ = self.invalid_type(),
                RecvAliasChain::Ok => {}
            }
            self.check_single_recv_name(field);
            let recv = self.new_param_var(name, typ, VarKind::Recv, field.pos().0 as u32);
            // Record the receiver definition (Go declares a named receiver via
            // `check.declare(.., recvPar.Name, recv, ..)` → recordDef). An
            // anonymous receiver has no ident, so record it as implicit instead
            // (Go `recordImplicit(rparam, recv)`).
            if let Some(id) = field.names.first() {
                self.record_def(id, Some(recv));
            } else {
                self.record_implicit(field.id, recv);
            }
            self.later_valid_recv(base.pos().0 as u32, recv);
            return (Some(recv), None);
        }

        // Parameterized receiver: rbase must denote a generic base type.
        // Resolve it *before* declaring the receiver type parameters (which may
        // share its name — go.dev/issue/52038).
        let (base_typ, cause) = self.generic_type(&base);
        if let Some(cause) = cause {
            // go/types reports the cause bare, at rbase (`InvalidRecv`).
            self.error(base.pos().0 as u32, Code::InvalidRecv, cause);
        }
        let base_named = if matches!(self.types.get(base_typ), TypeData::Named(_)) {
            Some(base_typ)
        } else if matches!(self.types.get(base_typ), TypeData::Alias(_)) {
            // Methods on generic aliases are not permitted (only reported
            // for a valid alias); the receiver type stays invalid
            // (go.dev/issue/70417).
            if is_valid(&self.types, base_typ) {
                let ts = self.type_str(base_typ);
                self.error(
                    base.pos().0 as u32,
                    Code::InvalidRecv,
                    format!("cannot define new methods on generic alias type {ts}"),
                );
            }
            None
        } else {
            // Alias / invalid base: leave the receiver type invalid (but still
            // declare the type parameters below for scope hygiene).
            None
        };

        // Declare the receiver type parameters in the current scope.
        let scope = self.env.scope.expect("function scope is open in func_type");
        let scope_pos = base.pos().0 as u32;
        let recv_tparams: Vec<TypeId> = rtparam_names
            .iter()
            .map(|n| self.declare_type_param(n, scope, scope_pos))
            .collect();
        let rparams_list = bind_tparams(&mut self.types, recv_tparams.clone());

        let mut recv_type = self.invalid_type();
        if let Some(base_named) = base_named {
            // Copy the bounds from the base type's parameters, substituting the
            // base parameters with the receiver's (so cross-references resolve).
            let base_tparams: Vec<TypeId> = match self.types.get(base_named) {
                TypeData::Named(n) => n
                    .type_params()
                    .map(|l| l.list().to_vec())
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            if base_tparams.len() == recv_tparams.len() {
                let smap = make_subst_map(&base_tparams, &recv_tparams);
                for (i, &recv_tp) in recv_tparams.iter().enumerate() {
                    self.mono.record_canon(recv_tp, base_tparams[i]);
                    if let Some(b) = type_param_constraint(&self.types, base_tparams[i]) {
                        let nb = subst(
                            &mut self.types,
                            &mut self.objects,
                            &smap,
                            None,
                            &mut self.ctxt,
                            b,
                        );
                        set_constraint(&mut self.types, recv_tp, nb);
                    }
                }

                // The receiver type parameters also serve as the type arguments
                // of the receiver type: instantiate the base.
                recv_type = instantiate(
                    &mut self.types,
                    &mut self.objects,
                    &mut self.ctxt,
                    base_named,
                    recv_tparams.clone(),
                );
                self.record_instance(&base, recv_tparams.clone(), recv_type);
                if ptr && is_valid(&self.types, recv_type) {
                    recv_type = new_pointer(&mut self.types, recv_type);
                }

                self.record_parenthesized_recv_type(&rtyp, recv_type);
            } else {
                // `measure`: "1 type parameter", "2 type parameters".
                let n = recv_tparams.len();
                let got = format!("{n} type parameter{}", if n == 1 { "" } else { "s" });
                self.error(
                    base.pos().0 as u32,
                    Code::BadRecv,
                    format!(
                        "receiver declares {got}, but receiver base type declares {}",
                        base_tparams.len()
                    ),
                );
            }
            self.verify_versionf(
                base.pos().0 as u32,
                &crate::version::go1_18(),
                "type instantiation",
            );
        }

        self.check_single_recv_name(field);

        let recv = self.new_param_var(name, recv_type, VarKind::Recv, field.pos().0 as u32);
        if let Some(id) = field.names.first() {
            self.record_def(id, Some(recv));
        } else {
            self.record_implicit(field.id, recv);
        }
        self.later_valid_recv(base.pos().0 as u32, recv);
        (Some(recv), rparams_list)
    }

    /// Make sure the receiver has no more than one name (`func (a, b T) m()`
    /// reports `method has multiple receivers` at the last name).
    fn check_single_recv_name(&mut self, field: &Field) {
        if field.names.len() > 1 {
            let at = field.names[field.names.len() - 1].pos().0 as u32;
            self.error(at, Code::InvalidRecv, "method has multiple receivers");
        }
    }

    /// Follow the literal pointer/alias chain of a non-parameterized receiver
    /// type and report the generic type (an instance of a generic defined
    /// type or alias) it reaches, if any.
    ///
    /// The loop of `collectRecv` that reports `cannot define new methods on
    /// instantiated type`. Like go/types it follows `fromRHS` without
    /// unaliasing, so `type IA = G[int]` and `type P = *IA` are both caught.
    ///
    /// go/types never meets a cyclic alias here (`type A = *A`): `objDecl`'s
    /// `validCycle` makes it invalid, and so does guff-types' `obj_decl`.
    /// The check stays as a guard: an alias that still reaches itself is
    /// reported as [`RecvAliasChain::Cyclic`] instead of looping forever.
    fn instantiated_recv_base(&self, recv_type: TypeId) -> RecvAliasChain {
        let mut a = self.unpointer(recv_type);
        while let TypeData::Alias(alias) = self.types.get(a) {
            let Some(rhs) = alias.rhs() else {
                return RecvAliasChain::Ok;
            };
            if self.alias_reaches_itself(a) {
                return RecvAliasChain::Cyclic;
            }
            let base = self.unpointer(rhs);
            let generic = match self.types.get(base) {
                TypeData::Named(_) => {
                    let o = crate::named::named_origin(&self.types, base);
                    matches!(self.types.get(o), TypeData::Named(n) if n.type_params().is_some())
                }
                TypeData::Alias(_) => {
                    let o = crate::alias::alias_origin(&self.types, base);
                    matches!(self.types.get(o), TypeData::Alias(n) if n.type_params().is_some())
                }
                _ => false,
            };
            if generic {
                return RecvAliasChain::Instantiated(base);
            }
            a = base;
        }
        RecvAliasChain::Ok
    }

    /// Whether alias `start` reaches itself through its RHS without passing
    /// a defined type: through aliases and pointer, slice, array, map and
    /// channel literals (`type A = *A`, `type B = *C; type C = B`,
    /// `type D = []D`). Such a cycle is invalid in go/types.
    fn alias_reaches_itself(&self, start: TypeId) -> bool {
        let mut seen: crate::hash::HashSet<TypeId> = Default::default();
        let mut stack: Vec<TypeId> = Vec::new();
        let push_rhs = |t: TypeId, stack: &mut Vec<TypeId>| match self.types.get(t) {
            TypeData::Alias(a) => stack.extend(a.rhs()),
            TypeData::Pointer(p) => stack.push(p.elem()),
            TypeData::Slice(x) => stack.push(x.elem()),
            TypeData::Array(x) => stack.push(x.elem()),
            TypeData::Chan(x) => stack.push(x.elem()),
            TypeData::Map(m) => stack.extend([m.key(), m.elem()]),
            _ => {}
        };
        push_rhs(start, &mut stack);
        while let Some(t) = stack.pop() {
            if t == start {
                return true;
            }
            if seen.insert(t) {
                push_rhs(t, &mut stack);
            }
        }
        false
    }

    /// Strip all (literal, not aliased) pointer indirections. Equivalent to
    /// `unpointer`.
    fn unpointer(&self, mut t: TypeId) -> TypeId {
        while let TypeData::Pointer(p) = self.types.get(t) {
            t = p.elem();
        }
        t
    }

    /// Queue [`Checker::valid_recv`] for `recv` (go/types delays it because it
    /// may prematurely expand the types the receiver depends on,
    /// go.dev/issue/51232).
    fn later_valid_recv(&mut self, pos: u32, recv: ObjectId) {
        self.later(move |check| check.valid_recv(pos, recv));
    }

    /// Verify that the receiver satisfies the spec ("The receiver type must
    /// be of the form T or *T where T is a type name … it must not be a
    /// pointer or interface type and it must be declared in the same package
    /// as the method") and report an error at `pos` (the receiver base type
    /// expression) otherwise.
    ///
    /// Equivalent to `Checker.validRecv`. `isCGoTypeObj` is ported for the
    /// `_Ctype_` name prefix only: guff-types has no file names, so a type
    /// declared in a `_cgo_*` file under another name is treated as local.
    fn valid_recv(&mut self, pos: u32, recv: ObjectId) {
        let Some(recv_typ) = recv.typ(&self.objects) else {
            return;
        };
        let (rtyp, _) = crate::lookup::deref(&self.types, recv_typ);
        let atyp = crate::alias::unalias_readonly(&self.types, rtyp);
        if !is_valid(&self.types, atyp) {
            return; // error was reported before
        }
        let msg = match self.types.get(atyp) {
            TypeData::Named(n) => {
                let obj = n.obj();
                let local = obj.pkg(&self.objects) == Some(self.pkg)
                    && !obj.name(&self.objects).starts_with("_Ctype_");
                if !local {
                    Some(format!(
                        "cannot define new methods on non-local type {}",
                        self.type_str(rtyp)
                    ))
                } else {
                    // An instance's underlying has the kind of its origin's
                    // (it cannot be a type parameter), which is complete here.
                    let origin = crate::named::named_origin(&self.types, atyp);
                    let cause = match self.types.get(origin.underlying(&self.types)) {
                        TypeData::Basic(b) if b.kind() == BasicKind::UnsafePointer => {
                            Some("unsafe.Pointer")
                        }
                        TypeData::Pointer(_) | TypeData::Interface(_) => {
                            Some("pointer or interface type")
                        }
                        _ => None,
                    };
                    cause.map(|c| format!("invalid receiver type {} ({c})", self.type_str(rtyp)))
                }
            }
            TypeData::Basic(_) => Some(format!(
                "cannot define new methods on non-local type {}",
                self.type_str(rtyp)
            )),
            _ => Some(format!("invalid receiver type {}", self.type_str(recv_typ))),
        };
        if let Some(msg) = msg {
            self.error(pos, Code::InvalidRecv, msg);
        }
    }

    /// Record the type of a parameterized receiver type expression and of
    /// each expression it parenthesizes or dereferences (`*B[P]` → `*B[P]`,
    /// then `B[P]`).
    ///
    /// Equivalent to `Checker.recordParenthesizedRecvType`.
    fn record_parenthesized_recv_type(&mut self, rtyp: &Expr, mut typ: TypeId) {
        let mut rtyp = rtyp;
        loop {
            self.record_type_and_value(rtyp, OperandMode::TypeExpr, typ, None);
            match rtyp {
                Expr::ParenExpr(p) => rtyp = &p.x,
                Expr::StarExpr(p) => {
                    rtyp = &p.x;
                    // typ must be a pointer type
                    match self.types.get(typ) {
                        TypeData::Pointer(ptr) => typ = ptr.elem(),
                        _ => return,
                    }
                }
                _ => return,
            }
        }
    }

    /// Unpack a receiver type expression `[*]B[P...]` into its pointer flag,
    /// base type expression `B`, and receiver type-parameter name idents.
    ///
    /// Equivalent to `Checker.unpackRecv` (go/ast-shaped: `*B` is a `StarExpr`,
    /// `B[P]` an `IndexExpr`, `B[P, Q]` an `IndexListExpr`).
    fn unpack_recv(&mut self, rtyp: &Expr) -> (bool, Expr, Vec<Ident>) {
        // Unwrap parentheses and a single leading `*`.
        let mut base = unparen(rtyp);
        let mut ptr = false;
        if let Expr::StarExpr(s) = base {
            ptr = true;
            base = unparen(&s.x);
        }

        let mut tparams: Vec<Ident> = Vec::new();
        let new_base = match base {
            Expr::IndexExpr(ix) => {
                tparams.push(self.recv_tparam_ident(&ix.index));
                (*ix.x).clone()
            }
            Expr::IndexListExpr(ix) => {
                for arg in &ix.indices {
                    tparams.push(self.recv_tparam_ident(arg));
                }
                (*ix.x).clone()
            }
            other => other.clone(),
        };
        (ptr, new_base, tparams)
    }

    /// A receiver type parameter must be an identifier; anything else is a
    /// `BadDecl`, replaced with a blank `_` to keep parameter counts aligned.
    fn recv_tparam_ident(&mut self, arg: &Expr) -> Ident {
        match arg {
            Expr::Ident(id) => id.clone(),
            // error already reported by the parser
            Expr::BadExpr(_) => Ident::new_ident("_"),
            other => {
                self.error(
                    other.pos().0 as u32,
                    Code::BadDecl,
                    format!(
                        "receiver type parameter {} must be an identifier",
                        crate::exprstring::expr_string(other)
                    ),
                );
                Ident::new_ident("_")
            }
        }
    }

    /// Allocate a parameter/result/receiver `Var` of the given `kind`, with
    /// the checker's package set.
    fn new_param_var(&mut self, name: String, typ: TypeId, kind: VarKind, pos: u32) -> ObjectId {
        let par = new_param(&mut self.objects, name, typ);
        par.set_pkg(&mut self.objects, self.pkg);
        par.set_pos(&mut self.objects, pos);
        if let ObjectData::Var(v) = self.objects.get_mut(par) {
            v.set_kind(kind);
        }
        par
    }
}
