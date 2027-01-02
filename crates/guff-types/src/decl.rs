//! Port of declaration type-checking from `go/types/decl.go`
//! (`cmd/compile/internal/types2/decl.go`).
//!
//! **Chunk 23a**: the [`Checker::obj_decl`] dispatcher (simplified state
//! machine), [`Checker::type_decl`] for defined types and simple aliases, and
//! [`Checker::collect_methods`] (attaching collected methods to a named type).
//! As the AST crate is `go/ast`-shaped, the port follows `go/types/decl.go`.
//!
//! ## Deferrals (chunk-23a, see §8)
//!
//! - **const / var declarations** (`constDecl`/`varDecl`) need `Checker.expr`
//!   (chunk 25) to evaluate initializers and `initConst`/`initVar` (the
//!   Checker side of `assignments.go`). The resolver (chunk 22) already gave
//!   every package-level `Const`/`Var` a `Typ[Invalid]` placeholder (D18), so
//!   `obj_decl` treats them as already-resolved (the black-state check fires)
//!   until chunk 23b. → D18.
//! - **func declarations** (`funcDecl`) build the signature via
//!   [`Checker::func_type`] (chunk 24); the body is checked later (deferred to
//!   stmt.go, chunk 30).
//! - **generics**: type-parameter lists on a `type` decl, and generic aliases,
//!   are not handled — they need `collectTypeParams`/`bound` (a later chunk).
//! - **cycle detection**: the grey branch runs `validCycle` (an object on
//!   `obj_path`; there is no `objPathIdx` map). A guard still maps a
//!   `Named`/`Alias` RHS-underlying to `Typ[Invalid]` (so a self-referential
//!   `type T T` can't panic in `set_underlying`).
//! - `validType` scheduled via `later` is omitted (the recursive-expansion
//!   safety check); recovered with the cycles chunk.
//! - `checkFieldUniqueness` (struct field-vs-method name clash) inside
//!   `collect_methods` is deferred.

use guff::ast::{BinaryExpr, Decl, Expr, Spec, TypeSpec, UnaryExpr};
use guff::token::Token;
use guff_constant::make_int64;
use guff_types_errors::Code;

use crate::alias::{alias_set_rhs, new_alias};
use crate::arena::{ObjectData, TypeData, TypeId};
use crate::check::Checker;
use crate::named::{
    add_method, named_method, named_num_methods, named_set_type_params, new_named, set_underlying,
};
use crate::object::const_::new_const;
use crate::object::type_name::{new_type_name, type_name_set_typ};
use crate::object::var::{new_var, VarKind};
use crate::objset::ObjSet;
use crate::operand::Operand;
use crate::predicates::{is_const_type, is_type_param, is_valid};
use crate::typelists::bind_tparams;
use crate::typeparam::{new_type_param, set_constraint};
use crate::version::{go1_18, go1_23, go1_9};
use crate::ObjectId;
use guff::ast::{Field, FieldList, Ident, InterfaceType};

/// Which kind of declaration `obj_decl` is dispatching.
enum DeclKind {
    Type,
    Func,
    Const,
    Var,
}

impl Checker {
    /// Type-check the declaration of `obj` in its (file) environment.
    ///
    /// Equivalent to `Checker.objDecl`. An object on the declaration path is
    /// "grey" (a cycle, checked by [`Checker::valid_cycle`]); one whose type
    /// is already set is "black" (done); otherwise its declaration is
    /// processed under the declaring file's scope.
    pub fn obj_decl(&mut self, obj: ObjectId) {
        // Grey: already on the declaration path → a (possibly invalid)
        // cycle. go/types (`objDecl`): `validCycle` reports an invalid one;
        // a Const/Var or TypeName on it becomes `Typ[Invalid]` (a Func keeps
        // its signature). A Const/Var still holds the resolver's Invalid
        // placeholder while grey, which is go/types' `obj.Type() == nil`.
        //
        // `has_var_size` pushes an instance under its origin's object; such
        // an entry is a different object in go/types and not this one.
        //
        // A grey Func never gets here in go/types: `funcDecl` sets the
        // signature first ("guard against cycles") and every objDecl call
        // site wants an object without a type or a TypeName. guff fills a
        // Func's type in only afterwards, so a Func is let through as before
        // (`func g() [unsafe.Sizeof(g)]int` is valid).
        if self.obj_path.iter().any(|&o| o == obj) {
            let is_value_or_type = matches!(
                self.objects.get(obj),
                ObjectData::Const(_) | ObjectData::Var(_) | ObjectData::TypeName(_)
            );
            // (`t` is only read for an instance.)
            let invalid_probe = self.invalid_type();
            let start = self.var_size_path_index(invalid_probe, obj, false);
            if let Some(start) = start.filter(|_| is_value_or_type) {
                let valid = self.valid_cycle(start);
                if !valid {
                    let invalid = self.invalid_type();
                    match self.objects.get_mut(obj) {
                        ObjectData::Const(c) => c.set_typ(invalid),
                        ObjectData::Var(v) => v.set_typ(invalid),
                        ObjectData::TypeName(tn) => tn.set_typ(invalid),
                        _ => {}
                    }
                }
            }
            return;
        }

        // black: already type-checked. `Const`/`Var` carry a `Typ[Invalid]`
        // placeholder from the resolver; treat that as "not yet checked" so we
        // run their declaration (chunk 23b) — unless it has run already and
        // left the type invalid.
        if self.decl_done.contains(&obj) {
            return;
        }
        let placeholder = self.invalid_type();
        match obj.typ(&self.objects) {
            Some(t) if t != placeholder => return, // genuinely black
            Some(_)
                if !matches!(
                    self.objects.get(obj),
                    ObjectData::Const(_) | ObjectData::Var(_)
                ) =>
            {
                return
            }
            _ => {}
        }

        // Classify without holding an arena borrow across the mutating calls
        // below.
        let kind = match self.objects.get(obj) {
            ObjectData::TypeName(_) => DeclKind::Type,
            ObjectData::Func(_) => DeclKind::Func,
            ObjectData::Const(_) => DeclKind::Const,
            ObjectData::Var(_) => DeclKind::Var,
            _ => return,
        };

        // grey: mark as being-checked for cycle reporting (`validCycle` above).
        self.push(obj);

        // Save/restore the environment, set it up from the declaration info.
        let (file_scope, version) = match self.obj_map.get(&obj) {
            Some(d) => (d.file_scope, d.version.clone()),
            None => {
                self.pop();
                return;
            }
        };
        let saved_scope = self.env.scope;
        let saved_version = std::mem::take(&mut self.env.version);
        let saved_decl = self.env.decl;
        // `check.environment = environment{scope: d.file, version: d.version}`
        let saved_call_or_recv = std::mem::replace(&mut self.env.has_call_or_recv, false);
        let saved_in_tparam_list = std::mem::replace(&mut self.env.in_tparam_list, false);
        // `const A = len(x)` declares `x`, which has no iota.
        let saved_iota = self.env.iota.take();
        self.env.scope = file_scope;
        self.env.version = version;

        // Const and var declarations must not have initialization cycles. We
        // track them by remembering the current declaration in `env.decl`, so
        // that identifiers in their init expressions add dependency edges via
        // `add_decl_dep` (see `expr::ident`). Functions are recursive, so their
        // dependencies are tracked from `func_body` instead, not here.
        match kind {
            DeclKind::Const | DeclKind::Var => self.env.decl = Some(obj),
            DeclKind::Type | DeclKind::Func => {}
        }

        match kind {
            DeclKind::Type => {
                if let Some(tdecl_id) = self.obj_map.get(&obj).and_then(|d| d.tdecl) {
                    let ts = self.type_spec_ref(tdecl_id) as *const TypeSpec;
                    let ts = unsafe { &*ts };
                    self.type_decl(obj, ts);
                    // methods can only be added to top-level types.
                    self.collect_methods(obj);
                }
            }
            DeclKind::Func => self.func_decl(obj),
            DeclKind::Const => {
                let (vtyp, init, inherited) = match self.obj_map.get(&obj) {
                    Some(d) => (d.vtyp, d.init, d.inherited),
                    None => (None, None, false),
                };
                self.const_decl(obj, vtyp, init, inherited);
            }
            DeclKind::Var => {
                let (vtyp, init, lhs) = match self.obj_map.get(&obj) {
                    Some(d) => (d.vtyp, d.init, d.lhs.clone()),
                    None => (None, None, Vec::new()),
                };
                self.var_decl(obj, &lhs, vtyp, init);
                // An n:1 declaration has given every variable on the left
                // its type (go/types: `objDecl` blackens a white object
                // whose type is set).
                self.decl_done.extend(lhs.iter().copied());
            }
        }
        if matches!(kind, DeclKind::Const | DeclKind::Var) {
            self.decl_done.insert(obj);
        }

        self.env.scope = saved_scope;
        self.env.version = saved_version;
        self.env.decl = saved_decl;
        self.env.has_call_or_recv = saved_call_or_recv;
        self.env.in_tparam_list = saved_in_tparam_list;
        self.env.iota = saved_iota;
        self.pop();
    }

    /// Whether the cycle `obj_path[start..]` (closed by a reference back to
    /// `obj_path[start]`) is valid; an invalid one is reported.
    ///
    /// Equivalent to `Checker.validCycle` (decl.go): a cycle through a type
    /// parameter list reaching a generic type is valid (go.dev/issue/68162);
    /// one of only constants and variables is reported later by
    /// `init_order`; one of only types (and functions) needs at least one
    /// type definition — a cycle of aliases alone would expand forever
    /// (`type A = *A`). Anything else is `cycleError(cycle, firstInSrc)`.
    pub(crate) fn valid_cycle(&mut self, start: usize) -> bool {
        let mut tpar_cycle = false;
        let mut nval = 0usize;
        let mut ndef = 0usize;
        let len = self.obj_path.len() - start;
        for &o in &self.obj_path[start..] {
            match self.objects.get(o) {
                ObjectData::Const(_) | ObjectData::Var(_) => nval += 1,
                ObjectData::TypeName(_) => {
                    // A generic type reached from inside a type parameter
                    // list: a cycle through that list.
                    let generic = o
                        .typ(&self.objects)
                        .map_or(false, |t| crate::predicates::is_generic(&self.types, t));
                    if self.env.in_tparam_list && generic {
                        tpar_cycle = true;
                        break;
                    }
                    if !self.type_name_is_alias(o) {
                        ndef += 1;
                    }
                }
                _ => {} // Func: ignored for now (as in go/types)
            }
        }
        if tpar_cycle || nval == len || (nval == 0 && ndef > 0) {
            return true;
        }
        self.var_size_cycle_error(start);
        false
    }

    /// Type-check a constant declaration.
    ///
    /// Equivalent to `Checker.constDecl`. The `iota` environment is set from
    /// the const's stored value (the resolver seeded it). `errpos` handling for
    /// inherited initializers is simplified.
    fn const_decl(
        &mut self,
        obj: ObjectId,
        typ: Option<guff::NodeId>,
        init: Option<guff::NodeId>,
        _inherited: bool,
    ) {
        // Set iota for this constant (resolver stored it as the const's value).
        let saved_iota = self.env.iota.take();
        if let ObjectData::Const(c) = self.objects.get(obj) {
            self.env.iota = Some(c.val().clone());
        }

        // Provide a valid (unknown) value under all circumstances.
        if let ObjectData::Const(c) = self.objects.get_mut(obj) {
            c.set_val(guff_constant::make_unknown());
        }

        // Determine the declared type, if any.
        // Look up AST via raw pointers so `&mut self` methods can run afterward
        // (nodes live in `self.files`, which typecheck does not mutate).
        let typ_ptr: Option<*const Expr> = typ.map(|id| self.expr_ref(id) as *const Expr);
        let init_ptr: Option<*const Expr> = init.map(|id| self.expr_ref(id) as *const Expr);
        if let Some(p) = typ_ptr {
            let te = unsafe { &*p };
            let t = self.typ(te);
            if !is_const_type(&self.types, t) {
                if is_valid(&self.types, t.underlying(&self.types)) {
                    let ts = self.type_str(t);
                    self.error(
                        te.pos().0 as u32,
                        Code::InvalidConstType,
                        format!("invalid constant type {}", ts),
                    );
                }
                let invalid = self.invalid_type();
                if let ObjectData::Const(c) = self.objects.get_mut(obj) {
                    c.set_typ(invalid);
                }
                self.env.iota = saved_iota;
                return;
            }
            if let ObjectData::Const(c) = self.objects.get_mut(obj) {
                c.set_typ(t);
            }
        }

        // Check the initialization expression.
        let mut x = Operand::invalid();
        if let Some(p) = init_ptr {
            let ie = unsafe { &*p };
            // `expr` excludes novalue|builtin|typexpr: `const _ = int` is
            // `int (type) is not an expression`, not `… is not constant`.
            self.expr(&mut x, ie);
        }
        self.init_const(obj, &mut x);

        self.env.iota = saved_iota;
    }

    /// Type-check a variable declaration. `lhs` is the full left-hand-side list
    /// for an n:1 (multiple variables, single multi-valued init) declaration,
    /// or empty/single for the ordinary case.
    ///
    /// Equivalent to `Checker.varDecl`.
    fn var_decl(
        &mut self,
        obj: ObjectId,
        lhs: &[ObjectId],
        typ: Option<guff::NodeId>,
        init: Option<guff::NodeId>,
    ) {
        let typ_ptr: Option<*const Expr> = typ.map(|id| self.expr_ref(id) as *const Expr);
        let init_ptr: Option<*const Expr> = init.map(|id| self.expr_ref(id) as *const Expr);

        // Determine the declared type, if any.
        if let Some(p) = typ_ptr {
            let te = unsafe { &*p };
            let t = self.var_type(te);
            if let ObjectData::Var(v) = self.objects.get_mut(obj) {
                v.set_typ(t);
            }
        }

        // No initializer: type must have been given (else arityMatch erred).
        let init = match init_ptr {
            Some(p) => unsafe { &*p },
            None => {
                if typ_ptr.is_none() {
                    let invalid = self.invalid_type();
                    if let ObjectData::Var(v) = self.objects.get_mut(obj) {
                        v.set_typ(invalid);
                    }
                }
                return;
            }
        };

        // Ordinary single-variable declaration.
        if lhs.len() <= 1 {
            let mut x = Operand::invalid();
            // The declared type is the assignment target, so a generic
            // function initializer is instantiated from it (go1.21 reverse
            // type inference).
            let target = self.new_target(obj.typ(&self.objects));
            self.expr_with_target(&mut x, init, target);
            self.invalidate_for(obj, typ_ptr.is_some(), &mut x);
            self.init_var(obj, &mut x, "variable declaration");
            return;
        }

        // n:1 — multiple variables share one multi-valued init expression.
        // Give every lhs variable the same declared type (if one was given),
        // otherwise each adopts its init value's type (go.dev/issue/15755).
        // `init_vars` then unpacks the tuple and checks each assignment; when
        // a sibling is processed later, `obj_decl` sees its type already set
        // and skips it, so this runs only once.
        if typ_ptr.is_some() {
            let t = obj.typ(&self.objects).unwrap_or_else(|| self.invalid_type());
            for &l in lhs {
                self.set_var_typ(l, t);
            }
        }
        self.init_vars(lhs, std::slice::from_ref(init), None, typ_ptr.is_some());
    }

    /// Type-check a local declaration statement (`const` / `var` / `type`
    /// inside a function body). Objects are created, checked, and declared into
    /// the current block scope.
    ///
    /// Equivalent to `Checker.declStmt` (`decl.go`). Local declarations are
    /// always a `GenDecl`; `import`/`func` cannot appear here.
    ///
    /// **Deferred**: the n:1 (multi-valued single rhs) `var` spread needs
    /// `initVars` (chunk 30c); generic local `type` decls; `Info` recording.
    pub fn decl_stmt(&mut self, d: &Decl) {
        let gd = match d {
            Decl::GenDecl(gd) => gd,
            _ => {
                self.error(
                    d.pos().0 as u32,
                    Code::InvalidSyntaxTree,
                    "unknown declaration in statement context",
                );
                return;
            }
        };

        let scope = match self.env.scope {
            Some(s) => s,
            None => return, // no current scope: nothing to declare into
        };

        match gd.tok {
            Some(Token::CONST) => {
                // `iota` value + inheritance of the previous spec's type/values.
                let mut last_type: Option<guff::NodeId> = None;
                let mut last_values: Vec<guff::NodeId> = Vec::new();
                let mut last_spec: Option<&guff::ast::ValueSpec> = None;
                let mut have_last = false;

                for (iota, spec) in gd.specs.iter().enumerate() {
                    let vs = match spec {
                        Spec::ValueSpec(vs) => vs,
                        _ => continue,
                    };

                    let mut inherited = true;
                    if vs.ty.is_some() || !vs.values.is_empty() {
                        if let Some(ty) = &vs.ty {
                            self.syntax.insert_expr(ty);
                        }
                        for v in &vs.values {
                            self.syntax.insert_expr(v);
                        }
                        last_type = vs
                            .ty
                            .as_ref()
                            .and_then(|e| guff::NodeId::from_u32(e.id()));
                        last_values = vs
                            .values
                            .iter()
                            .filter_map(|e| guff::NodeId::from_u32(e.id()))
                            .collect();
                        last_spec = Some(vs);
                        have_last = true;
                        inherited = false;
                    } else if !have_last {
                        last_type = None;
                        last_values = Vec::new();
                        have_last = true;
                        inherited = false;
                    }

                    if self.conf.go_types_positions {
                        self.arity_match(vs, Some(last_spec));
                    }

                    let top = self.delayed.len();
                    let iota_val = make_int64(iota as i64);
                    let mut lhs: Vec<ObjectId> = Vec::with_capacity(vs.names.len());
                    for (i, name) in vs.names.iter().enumerate() {
                        let invalid = self.invalid_type();
                        let obj = new_const(
                            &mut self.objects,
                            name.name.clone(),
                            invalid,
                            iota_val.clone(),
                        );
                        obj.set_pkg(&mut self.objects, self.pkg);
                        obj.set_pos(&mut self.objects, name.pos().0 as u32);
                        // Record the defining identifier, as the `var` arm below
                        // does and as go/types' `declare` does for both. Without
                        // it `Info.Defs` has no entry for a **local** constant —
                        // package-level ones come through `resolver.rs` — and
                        // every analyzer that starts from `Defs` simply cannot
                        // see it. varnamelen was the one that noticed: it
                        // reported `const g` at file scope and said nothing
                        // about the identical `const c` inside a function.
                        self.record_def(name, Some(obj));
                        lhs.push(obj);
                        let init = last_values.get(i).copied();
                        self.const_decl(obj, last_type, init, inherited);
                    }
                    if !self.conf.go_types_positions {
                        self.arity_match(vs, Some(last_spec));
                    }

                    // process function literals in init expressions before
                    // scope changes
                    self.process_delayed(top);

                    let scope_pos = spec.end().0 as u32;
                    for obj in lhs {
                        self.declare(scope, obj, scope_pos);
                    }
                }
            }

            Some(Token::VAR) => {
                for spec in &gd.specs {
                    let vs = match spec {
                        Spec::ValueSpec(vs) => vs,
                        _ => continue,
                    };

                    if let Some(ty) = &vs.ty {
                        self.syntax.insert_expr(ty);
                    }
                    for v in &vs.values {
                        self.syntax.insert_expr(v);
                    }
                    let vtyp = vs
                        .ty
                        .as_ref()
                        .and_then(|e| guff::NodeId::from_u32(e.id()));

                    if self.conf.go_types_positions {
                        self.arity_match(vs, None);
                    }

                    let top = self.delayed.len();
                    let n = vs.names.len();
                    let v = vs.values.len();
                    let mut lhs: Vec<ObjectId> = Vec::with_capacity(n);
                    for name in &vs.names {
                        let invalid = self.invalid_type();
                        let obj = new_var(&mut self.objects, name.name.clone(), invalid);
                        obj.set_pkg(&mut self.objects, self.pkg);
                        obj.set_pos(&mut self.objects, name.pos().0 as u32);
                        if let ObjectData::Var(var) = self.objects.get_mut(obj) {
                            var.set_kind(VarKind::Local);
                        }
                        // Record the defining identifier (Go's `declare` calls
                        // `recordDef`). SSA needs `Info.defs` to find the local's
                        // object; package-level vars are recorded in the resolver.
                        self.record_def(name, Some(obj));
                        lhs.push(obj);
                    }

                    if v == n || v != 1 {
                        // n:n — each value initializes its variable. With a
                        // wrong number of values (`arity_match` reports it)
                        // the values there are still do; without one, there
                        // is only the declared type.
                        for (i, &obj) in lhs.iter().enumerate() {
                            let init = vs
                                .values
                                .get(i)
                                .and_then(|e| guff::NodeId::from_u32(e.id()));
                            self.var_decl(obj, &[], vtyp, init);
                        }
                    } else {
                        // n:1 multi-valued spread (`var a, b = f()`) — apply a
                        // declared type to each lhs, then let `init_vars` unpack
                        // the tuple (or report the mismatch).
                        if let Some(te) = vs.ty.as_ref() {
                            let t = self.var_type(te);
                            for &obj in &lhs {
                                self.set_var_typ(obj, t);
                            }
                        }
                        self.init_vars(&lhs, &vs.values, None, vs.ty.is_some());
                    }
                    if !self.conf.go_types_positions {
                        self.arity_match(vs, None);
                    }

                    self.process_delayed(top);

                    let scope_pos = spec.end().0 as u32;
                    for obj in lhs {
                        self.declare(scope, obj, scope_pos);
                    }
                }
            }

            Some(Token::TYPE) => {
                for spec in &gd.specs {
                    let ts = match spec {
                        Spec::TypeSpec(ts) => ts,
                        _ => continue,
                    };
                    let obj = new_type_name(&mut self.objects, ts.name.name.clone(), None);
                    obj.set_pkg(&mut self.objects, self.pkg);
                    obj.set_pos(&mut self.objects, ts.name.pos().0 as u32);
                    // Record the defining identifier, as the `const` and `var`
                    // arms above do and as go/types' `declare` does for all
                    // three. Without it `Info.Defs` has no entry for a **local**
                    // type, so an analyzer that starts from `Defs` cannot see
                    // one that is never mentioned again — and a local type that
                    // is never mentioned is exactly what `unused` reports
                    // (beats' `json_test.go` `type io struct{}`).
                    self.record_def(&ts.name, Some(obj));
                    // spec: the scope of a local type identifier begins at the
                    // identifier in the TypeSpec.
                    let scope_pos = ts.name.pos().0 as u32;
                    self.declare(scope, obj, scope_pos);
                    self.push(obj); // grey
                    self.type_decl(obj, ts);
                    self.pop();
                }
            }

            _ => {
                self.error(
                    gd.tok_pos.0 as u32,
                    Code::InvalidSyntaxTree,
                    "invalid declaration in statement context",
                );
            }
        }
    }

    /// Type-check a function/method declaration: build its signature. The
    /// body is checked later (deferred to stmt.go, chunk 30).
    ///
    /// Equivalent to `Checker.funcDecl` (signature half).
    fn func_decl(&mut self, obj: ObjectId) {
        let fdecl_id = match self.obj_map.get(&obj).and_then(|d| d.fdecl) {
            Some(id) => id,
            None => return,
        };
        let fbody_id = self.obj_map.get(&obj).and_then(|d| d.fbody);
        let fdecl = self.func_decl_ref(fdecl_id) as *const guff::ast::FuncDecl;
        let fdecl = unsafe { &*fdecl };

        // DEFERRED: Go pre-creates an empty Signature and sets obj.typ before
        // funcType to guard against cycles; we build the signature atomically
        // and set it afterward (cycles through a signature are rare; full
        // handling is chunk 33).
        let sig = self.func_type(fdecl.recv.as_ref(), &fdecl.ty);
        if let ObjectData::Func(f) = self.objects.get_mut(obj) {
            f.set_typ(sig);
        }

        // Check the body later (after all package objects are declared), so it
        // can refer to forward-declared package-level names. The body scope is
        // parented at the declaring file scope captured now.
        if !self.ignore_func_bodies {
            if let Some(body_id) = fbody_id {
                let parent = self.env.scope;
                let ftid = fdecl.ty.id;
                self.later(move |check| {
                    let body = check.block_ref(body_id) as *const guff::ast::BlockStmt;
                    let body = unsafe { &*body };
                    check.func_body(Some(obj), sig, ftid, parent, body, None);
                });
            }
        }

        // DEFERRED: sig.scope extent and the "generic function is missing
        // body" soft error.
    }

    /// Type-check a `type` declaration: a defined (named) type, or a simple
    /// type alias.
    ///
    /// Equivalent to `Checker.typeDecl` (non-generic subset).
    fn type_decl(&mut self, obj: ObjectId, tdecl: &TypeSpec) {
        // First type parameter, if any.
        let ty_pos = crate::util::start_pos(crate::stmt::unparen(&tdecl.ty)).0 as u32;
        let tparam0 = tdecl
            .type_params
            .as_ref()
            .and_then(|fl| fl.list.first())
            .map(|f| f.pos().0 as u32);

        // alias declaration: `type T = U`, possibly generic (`type A[P any] = B[P]`,
        // go1.24). The Alias is allocated before the RHS is checked — it
        // back-fills obj.typ, and a generic alias needs somewhere to hang its
        // type parameters while the RHS that mentions them is resolved.
        if tdecl.assign.is_valid() {
            // The highest requirement first, and only one of the two.
            let version_ok = tparam0
                .is_none_or(|at| self.verify_versionf(at, &go1_23(), "generic type alias"))
                && self.verify_versionf(tdecl.name.pos().0 as u32, &go1_9(), "type alias");
            let alias = new_alias(&mut self.types, &mut self.objects, obj, None);

            let has_tparams = tdecl
                .type_params
                .as_ref()
                .map_or(false, |fl| !fl.list.is_empty());
            if let Some(fl) = tdecl.type_params.as_ref().filter(|_| has_tparams) {
                let scope =
                    self.open_scope(fl.pos().0 as u32, fl.closing.0 as u32, "type parameters");
                self.record_scope(tdecl.id, scope);
                self.collect_type_params(alias, fl);
            }

            let mut rhs = self.typ(&tdecl.ty);

            // spec: "In an alias declaration the given type cannot be a type
            // parameter declared in the same declaration." (`type A[P any] = P`)
            if self.alias_declares_tparam(alias, rhs) {
                self.error(
                    tdecl.ty.pos().0 as u32,
                    Code::MisplacedTypeParam,
                    "cannot use type parameter declared in alias declaration as RHS",
                );
                rhs = self.invalid_type();
            }

            alias_set_rhs(&mut self.types, alias, rhs);
            if version_ok {
                self.later_verify_constraint_use(ty_pos, rhs);
            }
            if has_tparams {
                self.close_scope();
            }
            return;
        }

        // type definition or generic type declaration: `type T[P ...] U`.
        let version_ok = tparam0.is_none_or(|at| self.verify_versionf(at, &go1_18(), "type parameter"));
        // Create the named type up-front (it back-fills obj.typ) so the RHS can
        // refer to T recursively.
        let named = new_named(&mut self.types, &mut self.objects, obj, None, Vec::new());

        // Detect invalid recursive types (e.g. `type T struct { x T }`), which
        // have no finite layout. Go queues this at the top of `typeDecl`,
        // before the RHS is checked, so for `type X struct{ y Y }; type Y
        // struct{ x X }` X's check runs before Y's (Y's declaration finishes
        // first, inside X's RHS) and the cycle is reported on X.
        // `valid_type` invalidates the type and returns the offending cycle.
        self.later(move |c| {
            let invalid = c.invalid_type();
            if let crate::validtype::ValidResult::Cycle { path, types } =
                crate::validtype::valid_type(&mut c.types, &c.objects, &c.packages, named, invalid)
            {
                c.valid_type_cycle_error(&path, &types);
            }
        });

        // Collect type parameters (chunk 35a-decl). Their scope starts at the
        // beginning of the type-parameter list and extends over the RHS, so we
        // open a fresh scope and keep it current while checking the RHS.
        let has_tparams = tdecl
            .type_params
            .as_ref()
            .map_or(false, |fl| !fl.list.is_empty());
        if let Some(fl) = tdecl.type_params.as_ref().filter(|_| has_tparams) {
            let scope = self.open_scope(fl.pos().0 as u32, fl.closing.0 as u32, "type parameters");
            // Record the type-parameter scope under the TypeSpec node
            // (Go `openScope(tdecl, "type parameters")`).
            self.record_scope(tdecl.id, scope);
            self.collect_type_params(named, fl);
        }

        let rhs = self.typ(&tdecl.ty);
        if version_ok {
            self.later_verify_constraint_use(ty_pos, rhs);
        }

        // spec: "In a type definition the given type cannot be a type
        // parameter." (go.dev/issue/45639)
        if is_type_param(&self.types, rhs) {
            self.error(
                tdecl.ty.pos().0 as u32,
                Code::MisplacedTypeParam,
                "cannot use a type parameter as RHS in type declaration",
            );
            let invalid = self.invalid_type();
            set_underlying(&mut self.types, named, invalid);
            if has_tparams {
                self.close_scope();
            }
            return;
        }

        // Resolve the underlying of the RHS (`type T U` ⇒ T and U share an
        // underlying). If that resolves to another `Named`/`Alias`, the RHS is
        // incomplete or cyclic — map to `Typ[Invalid]` (full cycle handling is
        // chunk 33). `set_underlying` requires a non-`Named` underlying.
        //
        // Incomplete is not cyclic when `U` is a type whose own declaration is
        // still in progress further up the path (or is itself waiting on one):
        // `T` then waits for `U` and is filled in by `resolve_pending_underlying`
        // once `U` has its underlying. A real cycle never gets one and keeps
        // `Typ[Invalid]`.
        let target = crate::alias::unalias_readonly(&self.types, rhs);
        // `type Z Foo[int]`, where `Foo` mentions `Foo[int]` itself: that
        // instance was made before `Foo` was complete, which it is by now.
        crate::instantiate::expand_late(&mut self.types, &mut self.objects, &mut self.ctxt, target);
        let waiting_on = match self.types.get(target) {
            TypeData::Named(n) if n.underlying().is_none() || self.is_pending_underlying(target) => {
                Some(target)
            }
            _ => None,
        };
        let u = rhs.underlying(&self.types);
        let u = if matches!(self.types.get(u), TypeData::Named(_) | TypeData::Alias(_)) {
            self.invalid_type()
        } else {
            u
        };
        match waiting_on {
            Some(w) => {
                let invalid = self.invalid_type();
                crate::named::set_waiting_rhs(&mut self.types, named, w, invalid);
                if w != named {
                    self.pending_underlying.entry(w).or_default().push(named);
                }
            }
            None => {
                set_underlying(&mut self.types, named, u);
                let waited_for = !self.pending_underlying.is_empty();
                self.resolve_pending_underlying(named, u);
                // Complete the instances made in the meantime. The next
                // declaration may evaluate one in an array length
                // (`type C [unsafe.Sizeof(B[int]{})]int`). When nothing waited,
                // they are instances of `named` and made since.
                if waited_for {
                    self.resolve_deferred_instances(TypeId::from_index(1));
                } else if has_tparams {
                    self.resolve_deferred_instances(named);
                }
            }
        }

        // `type T interface{ M() }`: the interface literal built itself as the
        // receiver of `M`; the declaration is what makes it `(pkg.T).M`.
        // Restricted to a literal on the RHS because that is exactly when Go
        // passes `def` down to `Checker.interfaceType` — `type T U` shares `U`'s
        // interface, whose methods keep reading `(pkg.U).M`.
        if matches!(crate::stmt::unparen(&tdecl.ty), Expr::InterfaceType(_)) {
            crate::interface::interface_repoint_method_receivers(
                &mut self.types,
                &mut self.objects,
                u,
                u,
                named,
            );
        }

        if has_tparams {
            self.close_scope();
        }

    }

    /// `type T pkg.Constraint` needs go1.18, checked once `rhs` is complete.
    fn later_verify_constraint_use(&mut self, pos: u32, rhs: TypeId) {
        if self.allow_version(&go1_18()) {
            return;
        }
        self.later(move |c| {
            if c.is_imported_constraint(rhs) {
                let msg = format!("using type constraint {}", c.type_str(rhs));
                c.version_errorf(pos, &go1_18(), msg);
            }
        });
    }

    /// `Checker.cycleError(makeObjList(path[start:]), 0)` from `validType`:
    /// the cycle is reported at its first element, named the way go1.27's
    /// `name` does — an instance with its type arguments (`T[int]`,
    /// go1.27 `decl.go`), anything else as the package-qualified object name.
    ///
    /// Go reports a multi-element cycle as one error plus a `\t%s refers to
    /// %s` continuation per edge; guff keeps the first line only (as for
    /// `cycles.rs` and `initorder.rs`). The position is `cycle[0]`'s object:
    /// for an instance Go has a `TypeName` at the instantiation site, guff's
    /// instance shares the origin's, so the declaration is reported instead.
    pub(crate) fn valid_type_cycle_error(&mut self, path: &[ObjectId], types: &[TypeId]) {
        let (Some(&obj), Some(&typ)) = (path.first(), types.first()) else {
            return;
        };
        let name = self.cycle_name(obj, Some(typ));
        let msg = if path.len() == 1 {
            format!("invalid recursive type: {} refers to itself", name)
        } else {
            format!("invalid recursive type {}", name)
        };
        self.error(obj.pos(&self.objects), Code::InvalidDeclCycle, msg);
    }

    /// The `name` closure of `Checker.cycleError` for a `Named` type `typ`
    /// declared by `obj` (any other object: `typ` is its type, or `None`).
    pub(crate) fn cycle_name(&self, obj: ObjectId, typ: Option<TypeId>) -> String {
        if let Some(typ) = typ.filter(|&t| matches!(self.types.get(t), TypeData::Named(n) if n.is_instance())) {
            return self.type_str(typ);
        }
        let mut s = String::new();
        if let Some(pkg) = obj.pkg(&self.objects) {
            let q = self.qualifier(pkg);
            if !q.is_empty() {
                s.push_str(&q);
                s.push('.');
            }
        }
        s.push_str(obj.name(&self.objects));
        s
    }

    /// Whether `t` is a `type T U` still waiting for `U`'s underlying.
    fn is_pending_underlying(&self, t: TypeId) -> bool {
        self.pending_underlying.values().any(|v| v.contains(&t))
    }

    /// `named` just got its underlying `u`: hand it to every type waiting on
    /// `named`, and on through whatever waits on those.
    ///
    /// A type may also wait on an instance of `named`:
    ///
    /// ```go
    /// type Foo[P any] struct{ _ *Bar[P] }
    /// type Bar[Q any] Foo[Q]
    /// ```
    ///
    /// `Bar` is reached from inside `Foo`, when `Foo[Q]` cannot be expanded
    /// yet. That is made up for here.
    fn resolve_pending_underlying(&mut self, named: TypeId, u: TypeId) {
        let mut stack = vec![(named, u)];
        while let Some((t, u)) = stack.pop() {
            for w in self.pending_underlying.remove(&t).unwrap_or_default() {
                crate::named::set_waited_underlying(&mut self.types, w, u);
                stack.push((w, u));
            }
            let mut instances: Vec<TypeId> = self
                .pending_underlying
                .keys()
                .copied()
                .filter(|&k| k != t && crate::named::named_origin(&self.types, k) == t)
                .collect();
            instances.sort_unstable_by_key(|k| k.index());
            for i in instances {
                crate::instantiate::expand_late(&mut self.types, &mut self.objects, &mut self.ctxt, i);
                if let Some(u) = crate::named::named_underlying(&self.types, i) {
                    stack.push((i, u));
                }
            }
        }
    }

    /// Declare the type parameters of a generic type declaration, bind them
    /// onto `named`, then resolve their constraint bounds.
    ///
    /// Equivalent to `Checker.collectTypeParams`. The type parameters are
    /// declared in the current (already-open) type-parameter scope. They are
    /// bound onto the type *before* the bounds are resolved so a bound may
    /// refer to the parameterized type (go.dev/issue/47887).
    ///
    /// **Note**: go/ast groups shared bounds — `[A, B any]` is a single
    /// `Field` with two names. We flatten that so each name becomes its own
    /// `TypeParam` sharing the field's bound.
    fn collect_type_params(&mut self, target: TypeId, list: &FieldList) {
        let (tparams, field_of) = self.declare_type_params(list);
        if tparams.is_empty() {
            return;
        }

        // Bind the parameters onto the type before collecting constraints, so
        // a constraint may reference the parameterized type itself
        // (go.dev/issue/47887).
        let tlist =
            bind_tparams(&mut self.types, tparams.clone()).expect("non-empty type-parameter list");
        match self.types.get(target) {
            TypeData::Alias(_) => crate::alias::alias_set_type_params(&mut self.types, target, tlist),
            _ => named_set_type_params(&mut self.types, target, tlist),
        }

        self.resolve_type_param_bounds(list, &tparams, &field_of);
    }

    /// Is `rhs` one of the type parameters declared by the generic alias
    /// `alias` itself? (`type A[P any] = P`, which the spec forbids.)
    fn alias_declares_tparam(&self, alias: TypeId, rhs: TypeId) -> bool {
        if !is_type_param(&self.types, rhs) {
            return false;
        }
        match self.types.get(alias) {
            TypeData::Alias(a) => a
                .type_params()
                .is_some_and(|tps| tps.list().contains(&rhs)),
            _ => false,
        }
    }

    /// Declare each type parameter named in `list` into the current scope,
    /// returning the parameters' `TypeId`s and, for each, the index of the
    /// `Field` it came from (go/ast groups shared bounds: `[A, B any]` is one
    /// `Field` with two names).
    ///
    /// The constraints are left as placeholder `Typ[Invalid]` — fill them in
    /// with [`Checker::resolve_type_param_bounds`] after binding.
    pub(crate) fn declare_type_params(&mut self, list: &FieldList) -> (Vec<TypeId>, Vec<usize>) {
        let scope = self.env.scope.expect("type-parameter scope must be open");
        let scope_pos = list.list.first().map(|f| f.pos().0 as u32).unwrap_or(0);

        let mut tparams: Vec<TypeId> = Vec::new();
        let mut field_of: Vec<usize> = Vec::new();
        for (fi, f) in list.list.iter().enumerate() {
            for name in &f.names {
                let tp = self.declare_type_param(name, scope, scope_pos);
                tparams.push(tp);
                field_of.push(fi);
            }
        }
        (tparams, field_of)
    }

    /// Resolve and assign the constraint bounds of already-declared type
    /// parameters, re-using the previous bound for grouped names
    /// (`[A, B any]`). A bound that is itself a type parameter is reported as
    /// `MisplacedTypeParam`.
    pub(crate) fn resolve_type_param_bounds(
        &mut self,
        list: &FieldList,
        tparams: &[TypeId],
        field_of: &[usize],
    ) {
        // Signal to cycle detection that we are in a type parameter list
        // (`check.inTParamList = true; defer … = false`). Only one list is
        // open at a time: a declaration checked from inside starts afresh
        // (`obj_decl` resets the environment).
        self.env.in_tparam_list = true;
        let invalid = self.invalid_type();
        let mut bound: TypeId = invalid;
        let mut last_fi: Option<usize> = None;
        for (i, &tp) in tparams.iter().enumerate() {
            let fi = field_of[i];
            if last_fi != Some(fi) {
                bound = match &list.list[fi].ty {
                    Some(t) => self.bound(t),
                    None => invalid,
                };
                if is_type_param(&self.types, bound) {
                    let pos = list.list[fi]
                        .ty
                        .as_ref()
                        .map(|t| t.pos().0 as u32)
                        .unwrap_or(0);
                    self.error(
                        pos,
                        Code::MisplacedTypeParam,
                        "cannot use a type parameter as constraint",
                    );
                    bound = invalid;
                }
                last_fi = Some(fi);
            }
            set_constraint(&mut self.types, tp, bound);
        }
        self.env.in_tparam_list = false;
    }

    /// Declare a single type parameter `name` in `scope`.
    ///
    /// Equivalent to `Checker.declareTypeParam`: allocates a `TypeName` whose
    /// type is a fresh `TypeParam` (with a placeholder `Typ[Invalid]`
    /// constraint), then declares the name in the scope.
    pub(crate) fn declare_type_param(
        &mut self,
        name: &Ident,
        scope: crate::ScopeId,
        scope_pos: u32,
    ) -> TypeId {
        let invalid = self.invalid_type();
        let tname = new_type_name(&mut self.objects, name.name.clone(), None);
        let tpar = new_type_param(&mut self.types, tname, Some(invalid));
        // newTypeParam assigns the type to the TypeName as a side effect.
        type_name_set_typ(&mut self.objects, tname, tpar);
        tname.set_pkg(&mut self.objects, self.pkg);
        tname.set_pos(&mut self.objects, name.pos().0 as u32);
        // go/types' `declare(scope, id, obj, pos)` records the defining
        // identifier when it has one, and `declareTypeParam` passes `name`.
        // guff's `declare` takes no ident, so the recording has to happen here
        // or `Info.Defs` has no entry for `T` in `func f[T any]()` at all —
        // varnamelen's `check-type-param` arm reported nothing because of it.
        self.record_def(name, Some(tname));
        self.declare(scope, tname, scope_pos);
        tpar
    }

    /// Resolve a type-parameter constraint expression.
    ///
    /// Equivalent to `Checker.bound`. A bare type-set literal (`~T` or `A|B`)
    /// may only appear as a constraint, so it is wrapped in an implicit
    /// `interface{ ... }` and handed to `interface_type`; any other expression
    /// is an ordinary type.
    pub(crate) fn bound(&mut self, x: &Expr) -> TypeId {
        let is_constraint_lit = matches!(
            x,
            Expr::UnaryExpr(UnaryExpr { op, .. }) if *op == Token::TILDE
        ) || matches!(
            x,
            Expr::BinaryExpr(BinaryExpr { op, .. }) if *op == Token::OR
        );
        if is_constraint_lit {
            let iface = InterfaceType {
                interface_: x.pos(),
                methods: FieldList {
                    opening: x.pos(),
                    list: vec![Field {
                        doc: None,
                        names: Vec::new(),
                        ty: Some(x.clone()),
                        tag: None,
                        comment: None,
                        id: 0,
                    }],
                    closing: x.end(),
                },
                incomplete: false,
                id: 0, // synthetic node — not recorded in Info.Types
            };
            let t = self.interface_type(&iface);
            // Mark t as an implicit interface if all went well, so it
            // prints as the bare `~T` / `A | B` it was written as.
            if matches!(self.types.get(t), TypeData::Interface(_)) {
                crate::interface::interface_mark_implicit(&mut self.types, t);
            }
            return t;
        }
        self.typ(x)
    }

    /// Attach the methods collected for `obj` (during object collection) to its
    /// named type, reporting duplicate method names.
    ///
    /// Equivalent to `Checker.collectMethods`.
    fn collect_methods(&mut self, obj: ObjectId) {
        let methods = match self.methods.remove(&obj) {
            Some(m) => m,
            None => return,
        };

        // The base type must be the `Named` for obj (aliases never carry
        // methods — guaranteed by resolveBaseTypeName in the resolver).
        let base = match obj.typ(&self.objects) {
            Some(t) if matches!(self.types.get(t), TypeData::Named(_)) => t,
            _ => return,
        };

        // Delayed: base may not be fully set up yet (go.dev/issue/52529).
        self.later(move |check| check.check_field_uniqueness(base));

        // Use an objset to detect duplicate method names. Seed it with any
        // pre-existing methods (additional package files may add to an
        // already type-checked type).
        let mut mset = ObjSet::new();
        let n = named_num_methods(&self.types, base);
        for i in 0..n {
            let m = named_method(&self.types, base, i);
            mset.insert(&self.objects, &self.packages, m);
        }

        for m in methods {
            if let Some(alt) = mset.insert(&self.objects, &self.packages, m) {
                let on = obj.name(&self.objects).to_string();
                let mn = m.name(&self.objects).to_string();
                self.error_at(
                    m.pos(&self.objects),
                    Code::DuplicateMethod,
                    format!("method {}.{} already declared", on, mn),
                    alt.pos(&self.objects),
                );
                continue;
            }
            add_method(&mut self.types, &self.objects, base, m);
        }
    }

    /// "If the base type is a struct type, the non-blank method and field
    /// names must be distinct." The error is at the method, the other
    /// declaration at the field.
    ///
    /// Equivalent to `Checker.checkFieldUniqueness`.
    fn check_field_uniqueness(&mut self, base: TypeId) {
        let fields = match self.types.get(base.underlying(&self.types)) {
            TypeData::Struct(s) => s.fields(),
            _ => return,
        };
        let methods: crate::hash::HashMap<&str, ObjectId> = (0..named_num_methods(&self.types, base))
            .map(|i| named_method(&self.types, base, i))
            .map(|m| (m.name(&self.objects), m))
            .collect();
        let clashes: Vec<(ObjectId, ObjectId)> = fields
            .iter()
            .filter_map(|&f| Some((*methods.get(f.name(&self.objects))?, f)))
            // Two unexported names of different packages are not the same.
            .filter(|(m, f)| m.id(&self.objects, &self.packages) == f.id(&self.objects, &self.packages))
            .collect();
        for (m, f) in clashes {
            // The field of an instance (`type T P[int]`) has no position.
            let f = crate::object::var::var_origin(&self.objects, f);
            let msg = format!("field and method with the same name {}", f.name(&self.objects));
            self.error_with_alt_decl(m.pos(&self.objects), Code::DuplicateFieldAndMethod, msg, f);
        }
    }
}

// ===== DEFERRED (forward pointers) =====
// Go: Checker.constDecl / varDecl (decl.go) — need Checker.expr (chunk 25) for
//   initializer evaluation and initConst/initVar (assignments.go Checker side).
//   Land in chunk 23b. The resolver gives Const/Var a Typ[Invalid] placeholder
//   in the meantime (D18).
// Go: Checker.funcBody (stmt.go) — the function body, queued via later from
//   func_decl, needs stmt.go (chunk 30).
// Go: Checker.declStmt (local declarations) — needs stmt.go (chunk 30).
