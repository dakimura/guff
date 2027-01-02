//! Port of `typexpr.go` — turning an AST type expression into a `TypeId`.
//!
//! This is **chunk 21a**: the entry points (`typ`/`typ_internal`), identifier
//! resolution (`ident`/`type_ident`), and the "basic" composite cases that are
//! pure recursion — parentheses, pointer (`*T`), and slice (`[]T`). The
//! remaining cases (sized arrays, `map`, `chan`, `struct`, `interface`,
//! function types, and generic instantiation `T[...]`) land in chunk 21b.
//!
//! ## Deferrals (chunk 21a)
//!
//! - `objDecl` (forcing an unresolved object's type) — wired in chunk 23: a
//!   `TypeName` whose `typ` isn't set yet is forced via [`Checker::obj_decl`].
//! - `recordTypeAndValue` is a no-op (chunk 18b).
//! - `verifyVersionf` (go1.18 gate on `any`/`comparable`), dot-import marking,
//!   `usedVars`, the `isGeneric` "needs instantiation" check, and `validVarType`
//!   (constraint-interface rejection) are omitted.
//! - The non-basic type-expression cases return `Typ[Invalid]` silently until
//!   chunk 21b.

use guff::ast::{ChanDir as AstChanDir, Expr, Ident};
use guff::token::Token;
use guff_constant::{int64_val, make_from_literal, to_int, Kind};

use crate::arena::{ObjectData, ObjectId, TypeData, TypeId};
use crate::array::new_array;
use crate::chan::{new_chan, ChanDir};
use crate::check::Checker;
use crate::check_lookup::implements_qf;
use crate::exprstring::expr_string;
use crate::instantiate::instantiate;
use crate::map::new_map;
use crate::operand::{Operand, OperandMode};
use crate::pointer::new_pointer;
use crate::predicates::{comparable_type, is_generic, is_valid, typeset_is_comparable};
use crate::scope::lookup_chain;
use crate::slice::new_slice;
use crate::subst::{make_subst_map, subst};
use crate::typeparam::type_param_constraint;
use crate::version::{go1_18, go1_20};
use guff_types_errors::Code;

impl Checker {
    /// Type-check the type expression `e` and return its type, or
    /// `Typ[Invalid]`.
    ///
    /// Equivalent to `Checker.typ` (→ `declaredType(e, nil)` → `typInternal`):
    /// a generic type used without instantiation (`var x G`, `[]G`,
    /// `type T G`) is reported and becomes `Typ[Invalid]`.
    pub fn typ(&mut self, e: &Expr) -> TypeId {
        let mut t = self.typ_internal(e);
        if is_generic(&self.types, t) {
            let ts = self.type_str(t);
            self.error(
                e.pos().0 as u32,
                Code::WrongTypeArgCount,
                format!("cannot use generic type {} without instantiation", ts),
            );
            t = self.invalid_type();
        }
        // Go's `typInternal` records every type expression as a `typexpr`-mode
        // entry in `Info.Types` (chunk 50). Sub-expressions reached via further
        // `typ` calls are recorded by their own invocation.
        self.record_type_and_value(e, OperandMode::TypeExpr, t, None);
        t
    }

    /// [`Self::typ`] without `declaredType`'s generic check, for the callers
    /// that *probe* an expression as a type where go/types runs `exprOrType`
    /// (`expr_or_type`, `new(x)`). Upstream rejects a bare generic type there
    /// through `nonGeneric`, with its own wording (`cannot use generic type G
    /// without instantiation`, the expression rather than the type): the
    /// callers apply [`Self::non_generic`] to a successful probe (`new(G)`,
    /// the conversion `G(x)`); failing the probe would re-evaluate the
    /// operand as a value.
    ///
    /// The name at the head of the probed expression (under parentheses,
    /// `*` and a selector) is where go/types' `exprInternal` calls
    /// `ident` with `wantType = false`: a type name that already has a type
    /// is not declared again there, so a grey one is no cycle
    /// (`const k = unsafe.Sizeof(new(T))` inside `T`'s array length). Names
    /// inside a type literal (`[]T(nil)`) are types (`wantType = true`).
    pub(crate) fn typ_probe(&mut self, e: &Expr) -> TypeId {
        let saved = self.probe_head.replace(probe_head(e));
        let t = self.typ_internal(e);
        self.probe_head = saved;
        self.record_type_and_value(e, OperandMode::TypeExpr, t, None);
        t
    }

    /// Type-check the type expression `e` as the type of a variable, field,
    /// parameter, element, … — [`Self::typ`] plus [`Self::valid_var_type`].
    ///
    /// Equivalent to `Checker.varType`.
    pub(crate) fn var_type(&mut self, e: &Expr) -> TypeId {
        let t = self.typ(e);
        self.valid_var_type(e.pos().0 as u32, t);
        t
    }

    /// Report the key type of a map type that cannot be compared. The checks
    /// of other types were delayed as well, so `key` is fully set up.
    fn check_map_key(&mut self, key: TypeId, pos: u32) {
        self.expand_unexpanded(Some(key));
        if crate::predicates::comparable(&mut self.types, &self.objects, &self.packages, key) {
            return;
        }
        let why = if crate::predicates::is_type_param(&self.types, key) {
            " (missing comparable constraint)"
        } else {
            ""
        };
        let key = self.type_str(key);
        self.error(pos, Code::IncomparableMapKey, format!("invalid map key type {key}{why}"));
    }

    /// Report `typ` if it is a constraint interface (`comparable`, `~int`,
    /// `int | string`, or an interface embedding one) used outside a type
    /// constraint, at `pos` (the type expression's start).
    ///
    /// Equivalent to `Checker.validVarType`: a type parameter is accepted
    /// outright, and the interface check is delayed (`check.later`) — the
    /// underlying type and the type set may not be complete yet while the
    /// parameters of an interface method are being declared.
    pub(crate) fn valid_var_type(&mut self, pos: u32, typ: TypeId) {
        if crate::predicates::is_type_param(&self.types, typ) {
            return;
        }
        self.later(move |c| {
            let u = typ.underlying(&c.types);
            if !matches!(c.types.get(u), TypeData::Interface(_)) {
                return;
            }
            let tset =
                crate::interface::interface_typeset(&mut c.types, &c.objects, &c.packages, u);
            if tset.is_method_set() {
                return;
            }
            let why = if tset.comparable() {
                "interface is (or embeds) comparable"
            } else {
                "interface contains type constraints"
            };
            let ts = c.type_str(typ);
            c.error(
                pos,
                Code::MisplacedConstraintIface,
                format!("cannot use type {} outside a type constraint: {}", ts, why),
            );
        });
    }

    /// Look up `name` starting from the current environment scope, falling
    /// back to the universe scope.
    ///
    /// Simplified `Checker.lookupScope` (we don't track the defining scope for
    /// dot-import bookkeeping).
    pub fn lookup(&self, name: &str) -> Option<ObjectId> {
        if let Some(scope) = self.env.scope {
            if let Some(o) = lookup_chain(&self.scopes, scope, name) {
                return Some(o);
            }
        }
        lookup_chain(&self.scopes, self.universe_scope, name)
    }

    /// [`Self::lookup`], plus the scope the name was found in. Dot-imported
    /// names live in the file scope, which is what `dotImportMap` keys on.
    pub fn lookup_scope(&self, name: &str) -> Option<(crate::arena::ScopeId, ObjectId)> {
        if let Some(scope) = self.env.scope {
            if let Some(found) = crate::scope::lookup_chain_scope(&self.scopes, scope, name) {
                return Some(found);
            }
        }
        crate::scope::lookup_chain_scope(&self.scopes, self.universe_scope, name)
    }

    /// The core type-expression dispatch.
    ///
    /// Equivalent to `Checker.typInternal` (the chunk-21a subset).
    fn typ_internal(&mut self, e: &Expr) -> TypeId {
        match e {
            Expr::BadExpr(_) => self.invalid_type(), // error reported before
            Expr::Ident(id) => self.type_ident(id),
            // go/types: `return check.declaredType(e.X, def)`, which records the
            // inner expression as a `typexpr` too. Recursing through
            // `typ_internal` recorded only the `ParenExpr`, so `(T)(x)` left the
            // `T` with no `Info.Types` entry and the SSA builder, which asks
            // `IsType()` of the unparenthesised callee, lowered the conversion
            // as a call of a nil function (`t0 = nil(x)`).
            Expr::ParenExpr(p) => self.typ(&p.x),

            // *T — pointer.
            Expr::StarExpr(s) => {
                let base = self.var_type(&s.x);
                // If the base is invalid, *base isn't useful — return invalid
                // (mirrors Go's go.dev/issue/49005 handling).
                if !is_valid(&self.types, base) {
                    return self.invalid_type();
                }
                new_pointer(&mut self.types, base)
            }

            // [N]T (array), []T (slice), or invalid [...]T outside a composite lit.
            Expr::ArrayType(a) => {
                let Some(len) = &a.len else {
                    let elem = self.var_type(&a.elt);
                    return new_slice(&mut self.types, elem);
                };
                // The length is checked before the element type (go/types'
                // order), and `[...]` is reported at the `...`.
                let n = if crate::util::is_ddd_array(a) {
                    self.error(
                        len.pos().0 as u32,
                        Code::BadDotDotDotSyntax,
                        "invalid use of [...] array (outside a composite literal)",
                    );
                    None
                } else {
                    // `None`: non-constant / not a literal, already reported.
                    self.array_length(len)
                };
                let elem = self.var_type(&a.elt);
                match n {
                    Some(n) => new_array(&mut self.types, elem, n),
                    None => self.invalid_type(),
                }
            }

            // map[K]V.
            Expr::MapType(m) => {
                let key = self.var_type(&m.key);
                let elem = self.var_type(&m.value);
                // spec: "The comparison operators == and != must be fully defined
                // for operands of the key type; thus the key type must not be a
                // function, map, or slice."
                //
                // Delayed because it requires fully set up types; it is safe to
                // continue in any case (was go.dev/issue/6667).
                let pos = crate::util::start_pos(&m.key).0 as u32;
                if !matches!(self.types.get(key), TypeData::Basic(_)) {
                    self.later(move |c| c.check_map_key(key, pos));
                }
                new_map(&mut self.types, key, elem)
            }

            // chan T / chan<- T / <-chan T.
            Expr::ChanType(ch) => {
                let elem = self.var_type(&ch.value);
                let dir = match ch.dir {
                    d if d == AstChanDir::SEND => ChanDir::SendOnly,
                    d if d == AstChanDir::RECV => ChanDir::RecvOnly,
                    // SEND|RECV (bidirectional), or any other value.
                    _ => ChanDir::SendRecv,
                };
                new_chan(&mut self.types, dir, elem)
            }

            // struct { ... } (chunk 33a).
            Expr::StructType(s) => self.struct_type(s),

            // func(...) ... — build via func_type (no receiver/type params).
            Expr::FuncType(ft) => self.func_type(None, ft),

            // interface { ... } (chunk 33b).
            Expr::InterfaceType(i) => self.interface_type(i),

            // T[A] — single-argument generic instantiation (chunk 35a).
            Expr::IndexExpr(ix) => {
                self.verify_versionf(
                    crate::util::err_pos(crate::util::start_pos(e), ix.lbrack),
                    &go1_18(),
                    "type instantiation",
                );
                let args = std::slice::from_ref(ix.index.as_ref());
                self.instantiated_type(&ix.x, args, ix.x.pos().0 as u32)
            }
            // T[A, B, ...] — multi-argument generic instantiation (chunk 35a).
            Expr::IndexListExpr(ix) => {
                self.verify_versionf(
                    crate::util::err_pos(crate::util::start_pos(e), ix.lbrack),
                    &go1_18(),
                    "type instantiation",
                );
                self.instantiated_type(&ix.x, &ix.indices, ix.x.pos().0 as u32)
            }

            // Package-qualified type name (`pkg.T`, e.g. `unsafe.Pointer`).
            // Mirrors Go's `typInternal` SelectorExpr case: run the selector in
            // type context and accept it only if it denotes a type.
            Expr::SelectorExpr(_) => {
                let mut x = Operand::invalid();
                self.selector(&mut x, e, true);
                match x.mode {
                    OperandMode::TypeExpr => x.typ.unwrap_or_else(|| self.invalid_type()),
                    // Invalid: error already reported by `selector`.
                    OperandMode::Invalid => self.invalid_type(),
                    OperandMode::NoValue => {
                        let xs = self.operand_string_of(&x);
                        self.error(
                            e.pos().0 as u32,
                            Code::NotAType,
                            format!("{} used as type", xs),
                        );
                        self.invalid_type()
                    }
                    _ => {
                        let xs = self.operand_string_of(&x);
                        self.error(
                            e.pos().0 as u32,
                            Code::NotAType,
                            format!("{} is not a type", xs),
                        );
                        self.invalid_type()
                    }
                }
            }

            // go/types: dots are handled explicitly where they are valid.
            Expr::Ellipsis(_) => {
                self.error(e.pos().0 as u32, Code::InvalidSyntaxTree, "invalid use of ...");
                self.invalid_type()
            }

            // go/types' `default` arm: `%s is not a type` on the expression as
            // written, then `check.use(e0)` so the errors inside it (an
            // undefined name, `_` as a value) are reported too. Reached from
            // a type-argument list in expression position, `G[f()]{}`, and
            // from `make(f(), 1)`.
            _ => {
                self.error(
                    crate::util::start_pos(e).0 as u32,
                    Code::NotAType,
                    format!("{} is not a type", expr_string(e)),
                );
                self.use_n(std::slice::from_ref(e), false);
                self.invalid_type()
            }
        }
    }

    /// Evaluate an array-length expression to a non-negative `i64`.
    ///
    /// Integer literals are folded directly; any other form is type-checked as
    /// a constant expression, so `const n = 20; type t [n]byte` works. A
    /// non-constant, non-integer, negative or unrepresentable length reports
    /// `InvalidArrayLen` and yields `None` (an invalid array type).
    ///
    /// Equivalent to `Checker.arrayLength`.
    fn array_length<'a>(&mut self, e: &'a Expr) -> Option<i64> {
        // Fast path for the common in-range integer literal. Anything else
        // (including an out-of-range literal) takes the general path so the
        // error renders the operand like go/types.
        if let Expr::BasicLit(lit) = e {
            if lit.kind == Some(Token::INT) {
                let val = to_int(make_from_literal(&lit.value, Token::INT, 0));
                if val.kind() == Kind::Int {
                    if let (n, true) = int64_val(&val) {
                        if n >= 0 {
                            self.lang_compat(lit, Token::INT);
                            return Some(n);
                        }
                    }
                }
            }
        }
        // An identifier length must name a constant. Go checks this up
        // front so that `type T [P]int` (a parameterized declaration
        // with a missing constraint) is reported as a bad array length
        // rather than as a mysterious non-constant expression.
        if let Expr::Ident(name) = e {
            match self.lookup(name.name.as_str()) {
                None => {
                    self.error(
                        e.pos().0 as u32,
                        Code::InvalidArrayLen,
                        format!(
                            "undefined array length {} or missing type constraint",
                            name.name
                        ),
                    );
                    return None;
                }
                Some(obj) => {
                    if !matches!(self.objects.get(obj), ObjectData::Const(_)) {
                        self.error(
                            e.pos().0 as u32,
                            Code::InvalidArrayLen,
                            format!("invalid array length {}", name.name),
                        );
                        return None;
                    }
                }
            }
        }

        let mut x = Operand::invalid();
        self.expr(&mut x, e);
        if x.mode != OperandMode::Constant {
            if x.mode != OperandMode::Invalid {
                let xs = self.operand_string_of(&x);
                self.error(
                    crate::util::start_pos(e).0 as u32,
                    Code::InvalidArrayLen,
                    format!("array length {} must be constant", xs),
                );
            }
            return None;
        }

        let typ = x.typ.unwrap_or_else(|| self.invalid_type());
        let is_int = crate::predicates::is_integer(&self.types, typ);
        if crate::predicates::is_untyped(&self.types, typ) || is_int {
            if let Some(v) = &x.val {
                let val = to_int(v.clone());
                if val.kind() == Kind::Int {
                    let int_t = self.basic(crate::basic::BasicKind::Int);
                    if crate::check_expr_const::representable_const(
                        &self.types,
                        &val,
                        int_t,
                    )
                    .is_some()
                    {
                        if let (n, true) = int64_val(&val) {
                            if n >= 0 {
                                return Some(n);
                            }
                        }
                    }
                }
            }
        }

        let xs = self.operand_string_of(&x);
        let msg = if is_int {
            format!("invalid array length {}", xs)
        } else {
            format!("array length {} must be integer", xs)
        };
        self.error(e.pos().0 as u32, Code::InvalidArrayLen, msg);
        None
    }

    /// Resolve a type identifier to its `TypeId`.
    ///
    /// Simplified `Checker.ident` with `wantType = true`: looks the name up,
    /// requires it to denote a `TypeName`, and returns the type it names.
    fn type_ident(&mut self, id: &Ident) -> TypeId {
        let name = id.name.as_str();
        let (found_scope, obj) = match self.lookup_scope(name) {
            Some(o) => o,
            None => {
                let pos = id.pos().0 as u32;
                if name == "_" {
                    self.error(pos, Code::InvalidBlank, "cannot use _ as value or type");
                } else {
                    self.error(pos, Code::UndeclaredName, format!("undefined: {}", name));
                }
                return self.invalid_type();
            }
        };

        if !self.verify_predeclared(id, obj) {
            return self.invalid_type(); // avoid follow-on errors
        }
        self.record_use(id, obj);

        // Classify the object without holding an arena borrow across the
        // (mutating) objDecl call below.
        // go/types: "%s (%s) is not a type" with `objectKind`
        // (go.dev/issue/65344), and the variable is marked used.
        if !matches!(self.objects.get(obj), ObjectData::TypeName(_)) {
            let pos = id.pos().0 as u32;
            let kind = self.object_kind(obj);
            self.error(pos, Code::NotAType, format!("{} ({}) is not a type", name, kind));
            if matches!(self.objects.get(obj), ObjectData::Var(_))
                && obj.pkg(&self.objects) == Some(self.pkg)
            {
                self.used_vars.insert(obj);
            }
            return self.invalid_type();
        }
        // Dot-import use is marked after the not-a-type return (go/types).
        self.mark_dot_import_use(Some(found_scope), name);

        // go/types calls objDecl when the type name has no type yet, or when
        // it is from the current package (a type is wanted here): a type
        // name still being declared is then a cycle `validCycle` may reject
        // (`type A = *A`). Never for another package's objects
        // (go.dev/issue/69912). A TypeName that has a type and is not on the
        // path is black, where objDecl returns at once; skip the call then.
        let want_type = self.probe_head != Some(id as *const Ident as usize);
        if obj.typ(&self.objects).is_none()
            || (want_type
                && obj.pkg(&self.objects) == Some(self.pkg)
                && self.obj_path.contains(&obj))
        {
            self.obj_decl(obj);
        }
        match obj.typ(&self.objects) {
            Some(t) => t,
            None => self.invalid_type(),
        }
    }

    /// `any` and `comparable` need go1.18 (the `universeAny` /
    /// `universeComparable` case of `Checker.ident`). Reports whether `obj`,
    /// which `id` resolved to, may be used.
    pub(crate) fn verify_predeclared(&mut self, id: &Ident, obj: ObjectId) -> bool {
        let feature = match id.name.as_str() {
            "any" => "predeclared any",
            "comparable" => "predeclared comparable",
            _ => return true,
        };
        obj.pkg(&self.objects).is_some() || self.verify_versionf(id.pos().0 as u32, &go1_18(), feature)
    }

    /// Type-check `x` as a type expression that must denote a *generic* type.
    ///
    /// Equivalent to `Checker.genericType`. If `x` resolves to a valid but
    /// non-generic type, returns `Typ[Invalid]` together with the cause
    /// (`"int is not a generic type"`). Like upstream, it does not report the
    /// cause itself: `instantiatedType` reports it as an invalid operation on
    /// the whole index expression and the receiver of a method reports it
    /// bare, each with its own code.
    pub(crate) fn generic_type(&mut self, x: &Expr) -> (TypeId, Option<String>) {
        let typ = self.typ_internal(x);
        if is_valid(&self.types, typ) && !is_generic(&self.types, typ) {
            let cause = format!("{} is not a generic type", self.type_str(typ));
            return (self.invalid_type(), Some(cause));
        }
        // DEFERRED: recordTypeAndValue(x, typexpr, typ) (chunk 37).
        (typ, None)
    }

    /// Evaluate a list of type-argument expressions.
    ///
    /// Equivalent to `Checker.typeList`: returns `None` if *any* argument is
    /// invalid (mirroring Go's `res = nil`), so the caller can bail out.
    pub(crate) fn type_list(&mut self, list: &[Expr]) -> Option<Vec<TypeId>> {
        let mut res = Vec::with_capacity(list.len());
        let mut ok = true;
        for x in list {
            let t = self.var_type(x);
            if !is_valid(&self.types, t) {
                ok = false;
            }
            res.push(t);
        }
        if ok {
            Some(res)
        } else {
            None
        }
    }

    /// Check that the number of type arguments (`got`) matches the number of
    /// type parameters (`want`); report `WrongTypeArgCount` if not.
    ///
    /// Equivalent to `Checker.validateTArgLen` (the `check != nil` path).
    fn validate_targ_len(&mut self, pos: u32, name: &str, want: usize, got: usize) -> bool {
        let qual = if got < want {
            "not enough"
        } else if got > want {
            "too many"
        } else {
            return true;
        };
        self.error(
            pos,
            Code::WrongTypeArgCount,
            format!(
                "{} type arguments for type {}: have {}, want {}",
                qual, name, got, want
            ),
        );
        false
    }

    /// Instantiate a generic type expression `x[xlist...]`.
    ///
    /// Equivalent to `Checker.instantiatedType`. Resolves `x` to a generic
    /// type, evaluates the type arguments, checks their count, and builds the
    /// instance via [`crate::instantiate::instantiate`].
    ///
    /// Constraint *satisfaction* (`Checker.verify`) is checked via
    /// [`Checker::verify_targs`] (chunk 35b). `recordInstance` populates
    /// `Info.Instances` (chunk 53); `mono.recordInstance` remains a no-op.
    pub(crate) fn instantiated_type(&mut self, x: &Expr, xlist: &[Expr], pos: u32) -> TypeId {
        let (gtyp, cause) = self.generic_type(x);
        if let Some(cause) = cause {
            // go/types: `invalidOp+"%s (%s)"` with `ix.orig`, the whole
            // index expression as written (`int[0]`, `(int)[0]`, `N[A, B]`).
            let args: Vec<String> = xlist.iter().map(expr_string).collect();
            let orig = format!("{}[{}]", expr_string(x), args.join(", "));
            self.error(
                pos,
                Code::NotAGenericType,
                format!("invalid operation: {} ({})", orig, cause),
            );
        }
        if !is_valid(&self.types, gtyp) {
            return gtyp; // error already reported
        }

        // Evaluate type arguments; bail if any are invalid.
        let targs = match self.type_list(xlist) {
            Some(t) => t,
            None => return self.invalid_type(),
        };

        // Determine the type parameters and the type's name for diagnostics.
        let (tparams, name, is_alias) = match self.types.get(gtyp) {
            TypeData::Named(n) => (
                n.type_params()
                    .map(|tp| tp.list().to_vec())
                    .unwrap_or_default(),
                n.obj().name(&self.objects).to_string(),
                false,
            ),
            TypeData::Alias(a) => (
                a.type_params()
                    .map(|tp| tp.list().to_vec())
                    .unwrap_or_default(),
                a.obj().name(&self.objects).to_string(),
                true,
            ),
            // genericType guaranteed a generic Named/Alias above.
            _ => return self.invalid_type(),
        };

        // The count is checked where go/types checks it. An alias instance
        // checks it eagerly (`Checker.instance`'s `*Alias` case) and is
        // `Typ[Invalid]` on a mismatch. A named instance is built regardless
        // (its underlying is invalid) and the count is checked in the
        // deferred closure below, so the use of the instance reports first:
        // `G2[C](nil)` is `cannot convert nil to type G2[C]`, then `not
        // enough type arguments for type G2: have 1, want 2`.
        if is_alias && !self.validate_targ_len(pos, &name, tparams.len(), targs.len()) {
            return self.invalid_type();
        }

        // Check type constraints. A violation is a soft error: we still build
        // and return the instance (matching Go's `softErrorf` + return inst).
        //
        // **Deferred**, as in Go (`typexpr.go`'s `check.later(func() { … verify
        // … })`). Satisfying an interface constraint needs the type argument's
        // methods, and a method's signature is resolved by its own object
        // declaration — which has not run yet when the instantiation is written
        // inside another type's declaration:
        //
        //     type box[S Service] struct{ v S }
        //     type handler struct{}
        //     func (h *handler) Serve(ctx context.Context) error { … }
        //     type registry struct { h *box[*handler] }   // ← checked here
        //
        // Verifying inline reads `*handler`'s `Serve` before it has a type and
        // reports "wrong type for method Serve; have <nothing>". The same shape
        // in a value position (`func New() *box[*handler]`) was always fine,
        // because function bodies are checked last. syncthing's
        // `serviceMap[string, *indexHandler]` is the struct-field spelling, and
        // it made guff call the whole of `lib/model` ill-typed — which silently
        // drops every analyzer that declines ill-typed packages.
        let name_for_later = name.clone();
        let tparams_for_later = tparams.clone();
        let targs_for_later = targs.clone();
        // The closure outlives the AST, so keep positions rather than `xlist`.
        let arg_positions: Vec<u32> = xlist.iter().map(|e| crate::util::start_pos(e).0 as u32).collect();
        self.later(move |c| {
            if !c.validate_targ_len(
                pos,
                &name_for_later,
                tparams_for_later.len(),
                targs_for_later.len(),
            ) {
                return;
            }
            if let Some((i, cause)) = c.verify_targs(&tparams_for_later, &targs_for_later) {
                let at = arg_positions.get(i).copied().unwrap_or(pos);
                c.error(at, Code::InvalidTypeArg, cause);
            } else {
                // Record the instantiation in the monomorphization flow graph
                // (Go does this in the same closure's success path).
                c.record_mono_instance(pos, &tparams_for_later, &targs_for_later, &arg_positions);
            }
        });

        let inst = instantiate(
            &mut self.types,
            &mut self.objects,
            &mut self.ctxt,
            gtyp,
            targs.clone(),
        );
        // recordInstance: map the instantiated identifier (`x`) to its type
        // arguments and resulting type. Go does this inside the deferred
        // `later` closure; we record eagerly since the instance is already
        // built (the verify step above is the only part that needs delaying,
        // and it is done inline).
        self.record_instance(x, targs, inst);
        inst
    }

    /// Verify that each type argument satisfies its type parameter's
    /// constraint. Returns the index and cause of the first violation, or
    /// `None` if all arguments satisfy their bounds.
    ///
    /// Equivalent to `Checker.verify`: substitutes each bound with the full
    /// argument list (a bound may be parameterized by the same type
    /// parameters — go.dev/issue/...) before calling `implements(targ, bound,
    /// constraint=true)`.
    pub(crate) fn verify_targs(
        &mut self,
        tparams: &[TypeId],
        targs: &[TypeId],
    ) -> Option<(usize, String)> {
        if tparams.is_empty() {
            return None;
        }
        let smap = make_subst_map(tparams, targs);
        for (i, &tpar) in tparams.iter().enumerate() {
            // A constraint need not be written as an interface: `type Option[T
            // ClientParameters]` with a *struct* `ClientParameters` is legal Go
            // and means the implicit `interface{ ClientParameters }`.
            // `type_param_iface` builds that wrapper and memoises it back onto
            // the type parameter, so the read below sees an interface.
            //
            // Without it `implements` rejected the type argument against its
            // own constraint — "ClientParameters does not satisfy
            // ClientParameters (ClientParameters is not an interface)" — and
            // the whole package went ill-typed. celestia-node's
            // `nodebuilder/header` is one (go-header's `p2p.Option[T
            // ClientParameters]`).
            //
            // (Go: `verify` calls `tpar.iface()` before substituting
            // `tpar.bound`, for the same reason — golang/go#51048.)
            crate::typeparam::type_param_iface(
                &mut self.types,
                &self.objects,
                &self.packages,
                tpar,
            );
            let bound = match type_param_constraint(&self.types, tpar) {
                Some(b) => subst(
                    &mut self.types,
                    &mut self.objects,
                    &smap,
                    None,
                    &mut self.ctxt,
                    b,
                ),
                None => continue,
            };
            // A generic *instance* carries no method list until it is asked
            // for one, and `implements` cannot ask — it is a free function.
            // Without this the check reads the **origin's** methods, whose
            // signatures still mention the origin's type parameters:
            // `*Item[int]` was reported as not satisfying `Cloner[*Item[int]]`
            // with "have func() *Item[T], want func() *Item[int]".
            // `Checker.assignable_to` expands for the same reason.
            self.expand_instance_methods(targs[i]);
            self.ensure_method_sigs(targs[i]);
            // The cause names types with the checker's qualifier, as
            // `check.sprintf` does in `Checker.implements`.
            let cur = self.pkg;
            let qf = move |pkg, parena: &crate::arena::PackageArena| {
                crate::format::qualifier(cur, pkg, parena)
            };
            if let Err(cause) = implements_qf(
                &mut self.types,
                &self.objects,
                &self.packages,
                targs[i],
                bound,
                true,
                Some(&qf),
            ) {
                return Some((i, cause));
            }
            if let Some(cause) = self.needs_dynamic_comparability(targs[i], bound) {
                return Some((i, cause));
            }
        }
        None
    }

    /// Before go1.20 an ordinary interface does not satisfy `comparable`: the
    /// `allowVersion(go1_20)` case of `Checker.implements`, for a `targ` that
    /// satisfies `bound` otherwise.
    fn needs_dynamic_comparability(&mut self, targ: TypeId, bound: TypeId) -> Option<String> {
        if self.allow_version(&go1_20()) {
            return None;
        }
        let u = bound.underlying(&self.types);
        if !matches!(self.types.get(u), TypeData::Interface(_)) || !is_valid(&self.types, targ.underlying(&self.types)) {
            return None;
        }
        let (types, objects, packages) = (&mut self.types, &self.objects, &self.packages);
        let refused = typeset_is_comparable(types, objects, packages, u, &mut Default::default())
            && comparable_type(types, objects, packages, targ, false, &mut Default::default()).is_err();
        refused.then(|| format!("{} to satisfy comparable requires {} or later", self.type_str(targ), go1_20()))
    }
}

/// The address of the name at the head of `e` as go/types' `exprInternal`
/// reaches it in value context — through parentheses, `*` and the operand
/// of a selector — or `0` if there is none. Not through an index: go/types
/// evaluates a generic type's instance `T[int]` again as a type
/// (`indexExpr` → `check.typ`), so its name is a type name there. See
/// [`Checker::typ_probe`].
fn probe_head(e: &Expr) -> usize {
    let mut e = e;
    loop {
        e = match e {
            Expr::Ident(id) => return id as *const Ident as usize,
            Expr::ParenExpr(p) => &p.x,
            Expr::StarExpr(s) => &s.x,
            Expr::SelectorExpr(sel) => &sel.x,
            _ => return 0,
        };
    }
}
