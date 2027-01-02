//! Port of selector resolution from `cmd/compile/internal/types2/call.go`.
//!
//! **Chunk 26**: [`Checker::selector`] — resolves `x.f` (field selection,
//! method value, and method expression). The call body (`callExpr` /
//! `arguments` / generic inference) lands in chunk 27; index/slice in chunk 28.
//!
//! ## Deferrals (chunk-26, see §8)
//!
//! - **Package selectors `pkg.X`** (D16): Go handles a qualified identifier
//!   whose `x.X` resolves to a `*PkgName` entirely up front. We have no
//!   `PkgName` object kind and no importer, so that branch is omitted — a
//!   package-qualified selector currently fails as an undefined identifier
//!   when `expr` checks `e.x`. The `cgo` special-cases are likewise dropped.
//! - **`recordSelection`** populates `Info.Selections` (chunk 53); its
//!   `recordUse(x.Sel, obj)` side effect is part of it. `addDeclDep`
//!   (dependency tracking) is wired separately (chunk 48).
//! - A failed lookup is explained by `interfacePtrError` or, after a
//!   case-folded lookup, `lookupError` (`errsupport.rs`), as in go1.27.

use guff::ast::{CallExpr, Expr, SelectorExpr};
use guff_types_errors::Code;

use crate::arena::{ObjectData, TypeData, TypeId};
use crate::check::Checker;
use crate::exprstring::expr_string;
use crate::infer::{infer_explained, rename_tparams, InferNotes, InferResult};
use crate::instantiate::instantiate;
use crate::lookup::{
    interface_ptr_error, is_interface_ptr, lookup_field_or_method, lookup_field_or_method_fold,
    LookupResult,
};
use crate::object::builtin::{ExprKind, PREDECLARED_FUNCS};
use crate::object::var::new_param;
use crate::operand::{Operand, OperandMode};
use crate::predicates::{is_untyped, is_valid};
use crate::scope::{lookup as scope_lookup, lookup_ignoring_case};
use crate::selection::SelectionKind;
use crate::signature::new_signature_type;
use crate::slice::slice_elem;
use crate::tuple::{new_tuple, tuple_at, tuple_len};
use crate::under::type_errorf;
use crate::version::{go1_18, go1_21};

impl Checker {
    /// Type-check a call expression `fun(args...)`, recording the result in `x`.
    ///
    /// Equivalent to `Checker.callExpr` (chunk-27 subset). Three forms are
    /// distinguished by the mode of `fun`:
    ///
    /// - **conversion** (`fun` is a type, `T(x)`) — single-argument conversion
    ///   via the in-place [`Checker::conversion`] driver (constant folding,
    ///   representability rounding, untyped final-type update; D09 recovered).
    /// - **builtin call** — dispatched to [`Checker::builtin`] (`builtins.rs`).
    /// - **ordinary function/method call** — count-checks the arguments and
    ///   `assignment`-checks each against its parameter type, then sets the
    ///   result from the signature's results tuple.
    ///
    /// ## Deferrals (chunk-27, see §8)
    ///
    /// - **Generic calls** (callee signature with type parameters) — the
    ///   `genericExprList` / `renameTParams` / `infer` plumbing is not wired
    ///   in; such a call leaves the operand invalid (D21).
    /// - **Explicit generic function instantiation as `fun`** (`f[int](...)` /
    ///   `f[T1, T2](...)`) — handled up front via [`Checker::func_inst`] (chunk
    ///   71); the resulting concrete signature flows through the ordinary path.
    /// - **Multi-valued single argument** (`f(g())` where `g` is multi-valued)
    ///   — `genericExprList`'s spreading is not ported; each argument is a
    ///   single value.
    /// - `hasCallOrRecv` / `record` / reverse type inference are omitted.
    ///
    /// Returns the [`ExprKind`] of the call (Go's `callExpr` result): a
    /// conversion, an expression (expression-valued builtin), or a statement
    /// (ordinary call, or statement-only builtin). Callers use it to decide
    /// whether the call is legal in statement position (`ExprStmt`, `go`,
    /// `defer`).
    pub fn call_expr<'a>(&mut self, x: &mut Operand<'a>, call_e: &'a Expr) -> ExprKind {
        let call = match call_e {
            Expr::CallExpr(c) => c,
            _ => panic!("call_expr: expected CallExpr"),
        };
        // Evaluate the callee. Explicit generic function instantiation in call
        // position — `f[targs](args)` — is handled specially: `index_expr`
        // signals a generic-function operand and `func_inst` instantiates the
        // signature so the ordinary call path below sees a concrete signature.
        // Type arguments written explicitly but not completely — `f[int](x)`
        // where `f` has two type parameters. Upstream leaves the signature
        // generic in that case and carries the partial list into `arguments`,
        // where one `infer` sees both what was written and what the arguments
        // imply (`callExpr` → `arguments(call, sig, targs, …)`).
        let mut partial_targs: Vec<TypeId> = Vec::new();
        // Go's `wasGeneric`, captured before the signature is instantiated:
        // an explicit instantiation in call position (`f[int](x)`) is done by
        // `func_inst` here, before the generic signature is ever seen below.
        let mut was_generic = false;
        match call.fun.as_ref() {
            Expr::IndexExpr(ie) => {
                if self.index_expr(x, ie) {
                    was_generic = true;
                    // `x.expr = call.Fun; check.record(x)` after `indexExpr`:
                    // the generic signature, before it is instantiated.
                    x.expr = Some(call.fun.as_ref());
                    self.record(x, &call.fun);
                    partial_targs = self.func_inst_call(
                        x,
                        &ie.x,
                        std::slice::from_ref(&*ie.index),
                        ie.x.pos().0 as u32,
                        ie.lbrack,
                    );
                } else {
                    // `index_expr` already fully evaluated `x` (ordinary
                    // indexing yielding a function value `fs[0](1)`, a generic
                    // type instantiated for a conversion `G[int](v)`, or an
                    // invalid operand), which upstream records for `call.Fun`
                    // too.
                    x.expr = Some(call.fun.as_ref());
                    self.record(x, &call.fun);
                }
            }
            Expr::IndexListExpr(ie) => {
                let mark = self.errors_mark();
                self.raw_expr_or_type(x, &ie.x, true);
                if self.is_generic_func_value(x) {
                    was_generic = true;
                    // `x.expr = call.Fun; check.record(x)` after `indexExpr`:
                    // the generic signature, before it is instantiated.
                    x.expr = Some(call.fun.as_ref());
                    self.record(x, &call.fun);
                    partial_targs =
                        self.func_inst_call(x, &ie.x, &ie.indices, ie.x.pos().0 as u32, ie.lbrack);
                } else if x.mode == OperandMode::TypeExpr {
                    // `T[A, B](v)` — a conversion to an instantiated generic
                    // *type*, not a call. The single-argument form reaches this
                    // through `index_expr`, which instantiates; the multi-index
                    // form had only the generic-function branch, so
                    // `iter.Seq2[[]T, error](fn)` was reported as "cannot index
                    // iter.Seq2[K, V any]" and took its package with it. Nine of
                    // jaeger's packages are that one line.
                    self.rollback_errors(mark);
                    self.expr_or_type(x, &call.fun);
                } else if x.mode == OperandMode::Invalid {
                    // go/types: `check.use(e.indices...)` in `indexExpr`.
                    self.use_n(&ie.indices, false);
                } else {
                    // Ordinary indexing of a non-generic operand with several
                    // indices: "cannot index x" for a non-indexable one,
                    // otherwise `singleIndex`'s "more than one index" and the
                    // call goes on with the element the first index selects
                    // (`fs[0, i]()`).
                    self.index_value(x, ie.lbrack, &ie.indices);
                    x.expr = Some(call.fun.as_ref());
                    self.record(x, &call.fun);
                }
            }
            _ => {
                // A conversion's operand may be written as a parenthesized type
                // (`(*T)(x)`) or as a bare type literal (`[]byte(s)`,
                // `map[string]int(m)`, `interface{}(v)`, `struct{...}(v)`,
                // `chan int(c)`, `func()(f)`). None of those forms are
                // expressions, so `expr` would leave the operand invalid — and
                // an invalid function operand is swallowed silently below,
                // which used to drop the whole conversion (no type recorded, no
                // diagnostics). Route every syntactic type form through
                // `expr_or_type`; anything else is evaluated as a value, so a
                // non-type operand still gets its normal error.
                if is_type_syntax(call.fun.as_ref()) {
                    self.expr_or_type(x, &call.fun);
                } else {
                    self.raw_expr_or_type(x, &call.fun, true);
                }
            }
        }

        match x.mode {
            OperandMode::Invalid => {
                self.use_args(&call.args);
                x.expr = Some(call_e);
                return ExprKind::Statement;
            }
            OperandMode::TypeExpr => {
                // Conversion `T(x)`. The callee was evaluated with
                // `allowGeneric`, so a bare generic type is rejected here
                // (the arguments are not evaluated).
                self.non_generic(x, &call.fun, None);
                if x.mode == OperandMode::Invalid {
                    x.expr = Some(call_e);
                    return ExprKind::Conversion;
                }
                let t = x.typ.unwrap_or_else(|| self.invalid_type());
                x.mode = OperandMode::Invalid;
                // We cannot convert a value to an incomplete type; make sure
                // it's complete (go1.27; the arguments are not evaluated).
                if !self.is_complete(t) {
                    x.expr = Some(call_e);
                    return ExprKind::Conversion;
                }
                let has_dots = crate::util::has_dots(call);
                match call.args.len() {
                    0 => {
                        let ts = self.type_str(t);
                        self.error(
                            crate::util::err_pos(call.pos(), call.rparen),
                            Code::WrongArgCount,
                            format!("missing argument in conversion to {}", ts),
                        );
                    }
                    1 => {
                        let mut arg = Operand::invalid();
                        // The conversion's type is a target for inferring a
                        // generic function's type arguments (Go 1.27).
                        let target = self.new_target(Some(t));
                        self.expr_with_target(&mut arg, &call.args[0], target);
                        if arg.mode != OperandMode::Invalid {
                            if has_dots {
                                let ts = self.type_str(t);
                                self.error(
                                    crate::util::start_pos(&call.args[0]).0 as u32,
                                    Code::BadDotDotDotSyntax,
                                    format!("invalid use of ... in conversion to {}", ts),
                                );
                            } else if self.is_constraint_iface_conversion(t) {
                                // go/types reports at the call and `break`s with
                                // `x` still holding the evaluated argument (so
                                // `_ = C(nil)` goes on to report the untyped nil).
                                let ts = self.type_str(t);
                                self.error(
                                    call.pos().0 as u32,
                                    Code::MisplacedConstraintIface,
                                    format!(
                                        "cannot use interface {} in conversion (contains specific type constraints or is comparable)",
                                        ts
                                    ),
                                );
                                x.mode = arg.mode;
                                x.typ = arg.typ;
                                x.val = arg.val;
                            } else {
                                // The in-place conversion driver folds constants
                                // (representability rounding, integer→string),
                                // reports `InvalidConversion`, and updates the
                                // argument's recorded untyped type.
                                self.conversion(&mut arg, t);
                                x.mode = arg.mode;
                                x.typ = arg.typ;
                                x.val = arg.val;
                            }
                        }
                    }
                    n => {
                        self.use_args(&call.args);
                        let ts = self.type_str(t);
                        self.error(
                            crate::util::start_pos(&call.args[n - 1]).0 as u32,
                            Code::WrongArgCount,
                            format!("too many arguments in conversion to {}", ts),
                        );
                    }
                }
                x.expr = Some(call_e);
                return ExprKind::Conversion;
            }
            OperandMode::Builtin => {
                let id = x.id.expect("builtin operand carries a BuiltinId");
                if !self.builtin(x, call, id) {
                    x.mode = OperandMode::Invalid;
                }
                x.expr = Some(call_e);
                // A non-constant result implies a function call.
                if x.mode != OperandMode::Invalid && x.mode != OperandMode::Constant {
                    self.env.has_call_or_recv = true;
                }
                // Go returns `predeclaredFuncs[id].kind` (expression or
                // statement) regardless of success.
                return PREDECLARED_FUNCS[id as usize].kind;
            }
            _ => {}
        }

        // Ordinary function/method call.
        let ftyp = x.typ.unwrap_or_else(|| self.invalid_type());
        // If the callee's type is a type parameter, every type in its type set
        // must share one underlying type and that type must be a signature —
        // `func New[T any, F func(Conn) T](fn F, c Conn) T { return fn(c) }`.
        // `commonUnder` collapses the type set to that signature; for every
        // other callee it is just the underlying type.
        //
        // go/types: `invalidOp+"cannot call %s: %s"` with the operand and the
        // cause (`int is not a function`, or commonUnder's own error for a
        // type set without one underlying type), and — unlike every other
        // early return of `callExpr` — the arguments are not `check.use`d:
        // `i(undefinedZ)` reports only the call.
        let (under, err) = self.common_under_cond(ftyp, |c, t, u| match u {
            Some(u) if !matches!(c.types.get(u), TypeData::Signature(_)) => {
                let ts = t.map(|t| c.type_str(t)).unwrap_or_default();
                Some(type_errorf("%s is not a function", vec![ts]))
            }
            _ => None,
        });
        let sig = match under {
            Some(u) if matches!(self.types.get(u), TypeData::Signature(_)) => u,
            _ => {
                if is_valid(&self.types, ftyp) {
                    let cause = err
                        .map(|e| e.format_with(|t| self.type_str(t)))
                        .unwrap_or_default();
                    let xs = self.operand_string_of(x);
                    self.error(
                        crate::util::start_pos(&call.fun).0 as u32,
                        Code::InvalidCall,
                        format!("invalid operation: cannot call {}: {}", xs, cause),
                    );
                }
                x.mode = OperandMode::Invalid;
                // `x.invalidate()` resets the mode only: the callee keeps its type, which an enclosing call prints (`have (int)`).
                x.expr = Some(call_e);
                return ExprKind::Statement;
            }
        };

        let was_generic = was_generic
            || crate::signature::signature_type_params(&self.types, sig)
                .is_some_and(|l| !l.is_empty());

        // Check arguments. For a generic callee, `arguments` infers the type
        // arguments from the call's argument types and returns the instantiated
        // (non-generic) signature; for an ordinary callee it returns `sig`.
        // When it reported an error it returns `sig` as well: the call keeps
        // its result type.
        let sig = self.arguments(call, sig, &partial_targs);

        // Update the recorded type of `call.Fun` to its instantiated type: the
        // identifier of an inferred call `F(1)` and the `IndexExpr` of
        // `F[int](1)` / `F2[int](1, "x")` were recorded with the generic
        // `func[X any](x X) X` when they were evaluated. Readers of `Info.Types[call.Fun]` (the SSA builder's
        // call signature) see `func(x int) int`, as with go/types. The
        // `IndexExpr`'s operand keeps the generic signature.
        if was_generic
            && crate::signature::signature_type_params(&self.types, sig)
                .is_none_or(|l| l.is_empty())
        {
            self.record_type_and_value(&call.fun, OperandMode::Value, sig, None);
        }

        // Determine the result.
        let results = match self.types.get(sig) {
            TypeData::Signature(s) => s.results(),
            _ => None,
        };
        match tuple_len(&self.types, results) {
            0 => x.mode = OperandMode::NoValue,
            1 => {
                x.mode = OperandMode::Value;
                let r = tuple_at(&self.types, results.unwrap(), 0);
                let typ = r.typ(&self.objects);
                // We cannot return a value of an incomplete type; make sure
                // it's complete (go1.27).
                if let Some(typ) = typ {
                    if !self.is_complete(typ) {
                        x.mode = OperandMode::Invalid;
                        x.expr = Some(call_e);
                        return ExprKind::Statement;
                    }
                }
                x.typ = typ;
            }
            _ => {
                x.mode = OperandMode::Value;
                x.typ = results;
            }
        }
        x.expr = Some(call_e);
        self.env.has_call_or_recv = true;
        // If type inference failed, a parameterized result must be invalidated
        // (operands cannot have a parameterized type). `arguments` hands back
        // the generic signature only when inference stopped.
        if x.mode == OperandMode::Value {
            let sig_tparams: Vec<TypeId> =
                crate::signature::signature_type_params(&self.types, sig)
                    .map(|l| l.list().to_vec())
                    .unwrap_or_default();
            if let Some(t) = x.typ {
                if !sig_tparams.is_empty()
                    && crate::infer::is_parameterized(&self.types, &self.objects, &sig_tparams, t)
                {
                    // `x.invalidate()` resets the mode only: an enclosing call
                    // prints the type (`have (P)`).
                    x.mode = OperandMode::Invalid;
                }
            }
        }
        ExprKind::Statement
    }

    /// Reports whether `T(x)` converts to a constraint interface: `T`'s
    /// underlying type is an interface that is not a plain method set, and
    /// `T` is not a type parameter (go/types' `callExpr` conversion case).
    fn is_constraint_iface_conversion(&mut self, t: TypeId) -> bool {
        if crate::predicates::is_type_param(&self.types, t) {
            return false;
        }
        let u = t.underlying(&self.types);
        if !matches!(self.types.get(u), TypeData::Interface(_)) {
            return false;
        }
        !crate::interface::interface_is_method_set(&mut self.types, &self.objects, &self.packages, u)
    }

    /// Reports whether operand `x` is a generic function value — a `Value`
    /// whose (underlying) type is a `Signature` with type parameters. Such an
    /// operand is the base of an explicit instantiation `f[targs]`.
    pub(crate) fn is_generic_func_value(&self, x: &Operand) -> bool {
        if x.mode != OperandMode::Value {
            return false;
        }
        let t = match x.typ {
            Some(t) => t,
            None => return false,
        };
        let u = t.underlying(&self.types);
        matches!(
            self.types.get(u),
            TypeData::Signature(s) if s.type_params().map_or(0, |l| l.len()) > 0
        )
    }

    /// Type-check an explicit generic function instantiation `f[targs...]`.
    ///
    /// `x` holds the generic function value; `base` is the instantiated
    /// expression (`f`) for `Info.Instances` recording; `index_exprs` are the
    /// explicit type-argument expressions. On success `x` becomes the
    /// instantiated function value (mode `Value`, a concrete non-generic
    /// `Signature`), so a surrounding call flows through the ordinary path.
    ///
    /// Equivalent to `Checker.funcInst`. `infer` is upstream's parameter of the
    /// same name: with it false — the call-position caller — a *partial*
    /// explicit instantiation (`got < want`) is not an error here. The type
    /// arguments that were written are returned and `x` keeps its generic
    /// signature, so [`Checker::arguments`] can hand them and the argument
    /// types to one `infer`. The returned vector is empty in every other case
    /// (fully instantiated, invalid, or `infer` true). `at_inst` is where a
    /// version error goes: the `[`, or `x` when there is none.
    ///
    /// **Deferred**: inference from an assignment target (Go's `target`
    /// machinery, `var f func(int) = g` for generic `g`) — with `infer` true
    /// and `got < want` this still reports `CannotInferTypeArgs`, which is what
    /// upstream does when it has no target either.
    pub(crate) fn func_inst(
        &mut self,
        x: &mut Operand,
        base: &Expr,
        index_exprs: &[Expr],
        pos: u32,
        at_inst: u32,
        infer: bool,
        t: Option<crate::expr::Target>,
    ) -> Vec<TypeId> {
        self.func_inst_at(x, base, index_exprs, pos, at_inst, infer, t, false)
    }

    /// [`Checker::func_inst`] for the callee of a call (`f[A, B, C](x)`).
    ///
    /// go/types checks the explicit type arguments of a callee in `callExpr`
    /// itself, not in `funcInst`, and the two report too many type arguments
    /// at different places: `callExpr` at `xlist[want]` (the first one too
    /// many), `funcInst` at `ix.indices[got-1]` (the last). With
    /// `call_position` the former is used.
    pub(crate) fn func_inst_call(
        &mut self,
        x: &mut Operand,
        base: &Expr,
        index_exprs: &[Expr],
        pos: u32,
        lbrack: guff::position::Pos,
    ) -> Vec<TypeId> {
        let at_inst = crate::util::err_pos(guff::position::Pos(pos.into()), lbrack);
        self.func_inst_at(x, base, index_exprs, pos, at_inst, false, None, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn func_inst_at(
        &mut self,
        x: &mut Operand,
        base: &Expr,
        index_exprs: &[Expr],
        pos: u32,
        at_inst: u32,
        infer: bool,
        t: Option<crate::expr::Target>,
        call_position: bool,
    ) -> Vec<TypeId> {
        // The callee of a call checks its version when the list of type
        // arguments is complete; `arguments` does for one that is not.
        let version_ok = call_position || self.verify_versionf(at_inst, &go1_18(), "function instantiation");

        // A function value's type is a Signature directly.
        let sig = x.typ.unwrap_or_else(|| self.invalid_type());
        let tparams: Vec<TypeId> = match self.types.get(sig) {
            TypeData::Signature(s) => s
                .type_params()
                .map(|l| l.list().to_vec())
                .unwrap_or_default(),
            _ => Vec::new(),
        };

        // Evaluate the explicit type arguments; bail if any is invalid.
        let targs = match self.type_list(index_exprs) {
            Some(t) => t,
            None => {
                x.mode = OperandMode::Invalid;
                // `x.invalidate()` resets the mode only: the callee keeps its type, which an enclosing call prints (`have (int)`).
                return Vec::new();
            }
        };

        let (got, want) = (targs.len(), tparams.len());
        if got > want {
            // `callExpr`: `xlist[want]`; `funcInst`: `ix.indices[got-1]`.
            let at = index_exprs
                .get(if call_position { want } else { got - 1 })
                .map(|e| crate::util::start_pos(e).0 as u32)
                .unwrap_or(pos);
            self.error(
                at,
                Code::WrongTypeArgCount,
                format!("got {} type arguments but want {}", got, want),
            );
            x.mode = OperandMode::Invalid;
            // `x.invalidate()` resets the mode only: the callee keeps its type, which an enclosing call prints (`have (int)`).
            return Vec::new();
        }
        if got < want {
            if !infer {
                // Call position: `x` stays the generic function and the caller
                // completes the list from the argument types. `sets.KeySet[string](m)`
                // is the shape — one of two type parameters written, the other
                // only knowable from `m` — and it cost kubernetes' `util/sets`
                // and everything importing it.
                return targs;
            }
            // Reverse type inference (go1.21). There is no call to learn the
            // rest from, but there may be an assignment *target*: upstream
            // treats
            //
            //     var tvar tsig = x
            //
            // as a call `g(tvar)` of a synthetic generic function
            //
            //     func g[type_parameters_of_x](func_type_of_x)
            //
            // so unifying the target's concrete signature against x's own
            // parameter and result types yields the missing type arguments.
            // `var f func(*Dep) bool = objMatches` is the shape.
            let (sig_params, sig_results, sig_variadic) = match self.types.get(sig) {
                TypeData::Signature(s) => (s.params(), s.results(), s.variadic()),
                _ => (None, None, false),
            };
            let mut args: Vec<Option<TypeId>> = Vec::new();
            let mut synth_params: Option<TypeId> = None;
            if let Some(tg) = t {
                if !tparams.is_empty() {
                    if version_ok {
                        let how = if index_exprs.is_empty() { "implicitly" } else { "partially" };
                        self.verify_versionf(
                            at_inst,
                            &go1_21(),
                            format!("{how} instantiated function in assignment"),
                        );
                    }
                    let gsig = new_signature_type(
                        &mut self.types,
                        None,
                        &[],
                        &[],
                        sig_params,
                        sig_results,
                        sig_variadic,
                    );
                    let v = new_param(&mut self.objects, "", gsig);
                    synth_params = new_tuple(&mut self.types, &[v]);
                    args.push(Some(tg.sig));
                }
            }

            // Rename the type parameters so a recursive instantiation cannot
            // collide with the ones being inferred (Go: `renameTParams`).
            let (tparams2, params2) = match synth_params {
                Some(pt) => {
                    let (tp, pt) = rename_tparams(&mut self.types, &mut self.objects, &tparams, pt);
                    (tp, Some(pt))
                }
                None => {
                    let (tp, _) = rename_tparams(&mut self.types, &mut self.objects, &tparams, sig);
                    (tp, None)
                }
            };
            let mut targs_in: Vec<Option<TypeId>> = vec![None; tparams2.len()];
            for (i, ta) in targs.iter().enumerate() {
                targs_in[i] = Some(*ta);
            }
            let untyped: Vec<Option<TypeId>> = vec![None; args.len()];
            let typ_table = self.typ.clone();
            let enable_iface_inference = self.allow_version(&crate::version::go1_21());
            let mut notes = InferNotes::default();
            let result = infer_explained(
                &mut self.types,
                &mut self.objects,
                &self.packages,
                &tparams2,
                &targs_in,
                params2,
                &args,
                &untyped,
                &typ_table,
                enable_iface_inference,
                &mut notes,
            );
            // Step 2's constraint failures are reported bare here: upstream's
            // `funcInst` calls `err.report()` with no `in call to` wrapper.
            let unsatisfied = {
                let inferred: Vec<Option<TypeId>> = match &result {
                    InferResult::Ok(ts) => ts.iter().copied().map(Some).collect(),
                    InferResult::Failed(ts) => ts.clone(),
                };
                self.infer_unsatisfied(&tparams2, &inferred, &notes)
            };
            if let Some(msg) = unsatisfied {
                self.error(pos, Code::CannotInferTypeArgs, msg);
                x.mode = OperandMode::Invalid;
                x.typ = Some(self.invalid_type());
                return Vec::new();
            }
            let targs = match result {
                InferResult::Ok(ts) => ts,
                InferResult::Failed(_) => {
                    self.error(
                        pos,
                        Code::CannotInferTypeArgs,
                        format!(
                            "cannot infer the remaining type arguments (got {}, want {})",
                            got, want
                        ),
                    );
                    x.mode = OperandMode::Invalid;
                    x.typ = Some(self.invalid_type());
                    return Vec::new();
                }
            };
            return self.instantiate_signature(x, base, sig, &tparams, targs, index_exprs, pos);
        }

        // got == want: verify constraints (soft error) and instantiate.
        if call_position && want > 0 {
            self.verify_versionf(at_inst, &go1_18(), "function instantiation");
        }
        self.instantiate_signature(x, base, sig, &tparams, targs, index_exprs, pos)
    }

    /// Verify an instantiation at `pos` and add it to the monomorphization
    /// graph; `arg_positions` are those of the written type arguments.
    ///
    /// Deferred, as in go/types (`instantiateSignature`'s `check.later`,
    /// go.dev/issue/50450): a constraint may mention a type instance whose own
    /// count error is reported by a deferred check, and a failure against it
    /// is then a follow-on error (`f[Y]` with `f[U interface{ M() T2[int, int]
    /// }]`). The order of the graph's edges decides which cycle is reported.
    fn verify_later(
        &mut self,
        pos: u32,
        tparams: Vec<TypeId>,
        targs: Vec<TypeId>,
        arg_positions: Vec<u32>,
    ) {
        self.later(move |c| {
            if let Some((i, cause)) = c.verify_targs(&tparams, &targs) {
                let at = arg_positions.get(i).copied().unwrap_or(pos);
                c.error(at, Code::InvalidTypeArg, cause);
            } else {
                c.record_mono_instance(pos, &tparams, &targs, &arg_positions);
            }
        });
    }

    /// Verify `targs` against `tparams`, instantiate `sig` with them, and write
    /// the resulting concrete signature onto `x`.
    ///
    /// The tail of `Checker.funcInst` plus `Checker.instantiateSignature`,
    /// shared by the explicit (`f[int]`) and inferred (reverse-inference) paths.
    #[allow(clippy::too_many_arguments)]
    fn instantiate_signature(
        &mut self,
        x: &mut Operand,
        base: &Expr,
        sig: TypeId,
        tparams: &[TypeId],
        targs: Vec<TypeId>,
        index_exprs: &[Expr],
        pos: u32,
    ) -> Vec<TypeId> {
        let arg_positions = index_exprs.iter().map(|e| crate::util::start_pos(e).0 as u32).collect();
        self.verify_later(pos, tparams.to_vec(), targs.clone(), arg_positions);

        let inst = instantiate(
            &mut self.types,
            &mut self.objects,
            &mut self.ctxt,
            sig,
            targs.clone(),
        );
        // recordInstance: map the instantiated identifier (`f`) to its explicit
        // type arguments and the resulting concrete signature.
        self.record_func_instance(base, targs, sig, inst);
        x.typ = Some(inst);
        x.mode = OperandMode::Value;
        Vec::new()
    }

    /// `Checker.typesSummary`: `(T1, T2, ...)` for a have/want line. An
    /// untyped numeric reads `number`, other untyped kinds drop the
    /// `untyped ` prefix; the last entry of a variadic list is `...E`, of a
    /// `...` call `T...`.
    pub(crate) fn types_summary(
        &mut self,
        list: &[Option<TypeId>],
        variadic: bool,
        has_dots: bool,
    ) -> String {
        let mut res = Vec::with_capacity(list.len());
        for (i, &t) in list.iter().enumerate() {
            let mut s = match t {
                Some(t) if crate::predicates::is_valid(&self.types, t) => {
                    if crate::predicates::is_untyped(&self.types, t) {
                        if crate::predicates::is_numeric(&self.types, t) {
                            "number".to_string()
                        } else {
                            self.type_str(t).replace("untyped ", "")
                        }
                    } else {
                        self.type_str(t)
                    }
                }
                _ => "unknown type".to_string(),
            };
            if i + 1 == list.len() {
                if variadic {
                    if let Some(t) = t {
                        if let TypeData::Slice(_) = self.types.get(t) {
                            let e = crate::slice::slice_elem(&self.types, t);
                            s = self.type_str(e);
                        }
                    }
                    s = format!("...{s}");
                } else if has_dots {
                    s.push_str("...");
                }
            }
            res.push(s);
        }
        format!("({})", res.join(", "))
    }

    /// Count-check and `assignment`-check a call's arguments against `sig`,
    /// returning the (possibly instantiated) signature to read results from: on
    /// a count / `...` / inference failure, which it reports, `sig` itself.
    ///
    /// Simplified `Checker.arguments`. For a **generic callee** the type
    /// arguments are inferred from the argument types via [`crate::infer`] and
    /// the signature is instantiated. `partial_targs` are the type arguments
    /// the call wrote out explicitly when it did not write them all
    /// (`f[int](x)` for a two-parameter `f`); they seed inference in the same
    /// positions upstream seeds them. Multi-valued single arguments are not
    /// handled (see [`Checker::call_expr`] deferrals). Variadic spreading
    /// builds the per-argument target type inline.
    pub(crate) fn arguments<'a>(
        &mut self,
        call: &'a CallExpr,
        sig: TypeId,
        partial_targs: &[TypeId],
    ) -> TypeId {
        if !matches!(self.types.get(sig), TypeData::Signature(_)) {
            return sig;
        }
        let nargs = call.args.len();

        // Evaluate every argument (so all are "used" even on a later error).
        // A lone argument goes through `raw_expr`, since a multi-valued call
        // spread across the parameters is legal there and `expr`'s
        // `single_value` would reject the tuple first. Go's `genericExprList`
        // splits on exactly the same `n == 1` boundary: the single-element arm
        // calls `rawExpr` and unpacks a tuple, every other arm goes through
        // `genericExpr`, which ends in `singleValue`.
        let mut args: Vec<Operand> = Vec::with_capacity(nargs);
        // Per-argument *partial* type arguments: `f(g[int])` where `g` has two
        // type parameters leaves one written and one to infer. Upstream's
        // `genericExprList` returns them alongside the operands (`targsList`)
        // and `arguments` appends them to the list `infer` starts from.
        let mut atargs: Vec<Vec<TypeId>> = vec![Vec::new(); nargs];
        for (i, a) in call.args.iter().enumerate() {
            let mut op = Operand::invalid();
            if let Some(targs) = self.generic_index_arg(&mut op, a) {
                atargs[i] = targs;
            } else if nargs == 1 {
                // `genericExprList`: `rawExpr` (a lone tuple may be spread
                // below) followed by the usual `exclude`.
                self.raw_expr(&mut op, a, None, None, true);
                self.exclude(
                    &mut op,
                    crate::expr::EXCLUDE_NOVALUE
                        | crate::expr::EXCLUDE_BUILTIN
                        | crate::expr::EXCLUDE_TYPEXPR,
                );
            } else {
                self.generic_expr(&mut op, a, None);
            }
            args.push(op);
        }

        // A lone multi-valued argument is spread across the parameters:
        // `mux.Handle(newHandler(x))` where `newHandler` returns
        // `(string, http.Handler)`. Go does this in `exprList`/`multiExpr`;
        // without it the call looks like it has one argument too few.
        // Go spreads it whether or not the call has `...`; a variadic
        // `f(g()...)` is then rejected below.
        if args.len() == 1 && args[0].mode != OperandMode::Invalid {
            if let Some(t) = args[0].typ {
                if matches!(self.types.get(t), TypeData::Tuple(_)) {
                    let n = tuple_len(&self.types, Some(t));
                    let src = args[0].expr;
                    let mut spread = Vec::with_capacity(n);
                    for i in 0..n {
                        let v = tuple_at(&self.types, t, i);
                        let mut op = Operand::invalid();
                        op.mode = OperandMode::Value;
                        op.typ = v.typ(&self.objects);
                        op.expr = src;
                        spread.push(op);
                    }
                    args = spread;
                }
            }
        }
        self.arguments_of(call, sig, partial_targs, args, atargs)
    }

    /// The part of `Checker.arguments` after the arguments were evaluated:
    /// `args` are the operands (a lone multi-valued argument already spread),
    /// `atargs` the partial type arguments of each written argument. The
    /// built-in `append` comes in here with the operands `builtin` evaluated,
    /// as go/types passes its `args` to `check.arguments`.
    pub(crate) fn arguments_of<'a>(
        &mut self,
        call: &'a CallExpr,
        sig: TypeId,
        partial_targs: &[TypeId],
        mut args: Vec<Operand<'a>>,
        atargs: Vec<Vec<TypeId>>,
    ) -> TypeId {
        let (params, variadic) = match self.types.get(sig) {
            TypeData::Signature(s) => (s.params(), s.variadic()),
            _ => return sig,
        };
        let npars = tuple_len(&self.types, params);
        let ddd = call.ellipsis.0 != 0;
        let nargs = args.len();

        // `f()...` is not permitted if f() is multi-valued.
        if ddd && variadic && call.args.len() == 1 && nargs > 1 {
            self.error(
                crate::util::err_pos(crate::util::start_pos(&call.fun), call.ellipsis),
                Code::InvalidDotDotDot,
                format!(
                    "cannot use ... with {}-valued {}",
                    nargs,
                    crate::exprstring::expr_string(&call.args[0])
                ),
            );
            return sig;
        }

        // `...` is only valid in a call to a variadic function, reported at
        // the call in types2 (go/types: the `...`).
        if ddd && !variadic {
            self.error(
                crate::util::err_pos(crate::util::start_pos(&call.fun), call.ellipsis),
                Code::NonVariadicDotDotDot,
                format!(
                    "cannot use ... in call to non-variadic {}",
                    crate::exprstring::expr_string(&call.fun)
                ),
            );
            return sig;
        }

        // Argument count requirements (see the table in Go's `arguments`).
        let count_ok = if variadic {
            if ddd {
                nargs == npars
            } else {
                nargs + 1 >= npars
            }
        } else {
            nargs == npars
        };
        if !count_ok {
            // Go's `arguments` compares nargs with npars after expanding a
            // non-`...` variadic signature to nargs parameters, so the only
            // failures left are: too many (reported at the first extra
            // argument) and not enough (types2 reports at the last argument, or
            // at the call when there is none; go/types at the closing paren).
            let (qualifier, at) = if nargs > npars {
                let at = args[npars].pos();
                ("too many", at)
            } else {
                let last = args.last().map_or(crate::util::start_pos(&call.fun).0, |a| a.pos());
                ("not enough", crate::util::err_pos(guff::position::Pos(last), call.rparen).into())
            };
            let have: Vec<Option<TypeId>> = args.iter().map(|a| a.typ).collect();
            let want: Vec<Option<TypeId>> = (0..npars)
                .map(|i| tuple_at(&self.types, params.unwrap(), i).typ(&self.objects))
                .collect();
            let have = self.types_summary(&have, false, ddd);
            let want = self.types_summary(&want, variadic, false);
            // go/types: three `err.addf` sub-errors (`have`/`want` lines).
            self.error_with_lines(
                at as u32,
                Code::WrongArgCount,
                format!(
                    "{} arguments in call to {}",
                    qualifier,
                    crate::exprstring::expr_string(&call.fun),
                ),
                &[format!("have {}", have), format!("want {}", want)],
            );
            return sig;
        }

        // For a generic callee, infer the type arguments from the argument
        // types and instantiate the signature.
        let tparam_ids: Vec<TypeId> = match self.types.get(sig) {
            TypeData::Signature(s) => s
                .type_params()
                .map(|l| l.list().to_vec())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        if !tparam_ids.is_empty() {
            let (what, at) = match call.fun.as_ref() {
                Expr::IndexExpr(ix) => ("function instantiation", ix.lbrack),
                Expr::IndexListExpr(ix) => ("function instantiation", ix.lbrack),
                _ => ("implicit function instantiation", call.lparen),
            };
            let at = crate::util::err_pos(crate::util::start_pos(&call.fun), at);
            self.verify_versionf(at, &go1_18(), what);
        }
        // Inference runs when the *callee* is generic — and also when only an
        // **argument** is: `take(objMatches)`, a fully generic function value
        // passed where a concrete `func(*Dep) bool` is wanted, has all its type
        // arguments inferred from the parameter it lands on. Upstream builds one
        // `tparams` list from the callee and every generic argument and enters
        // inference on `len(tparams) > 0`, not on the callee alone; gating on the
        // callee left karmada's `pkg/util/helper` (and ebpf's `btf`) with
        // "cannot use func[T Obj](obj T) bool value as func(d *Dep) bool value".
        let any_generic_arg = args.iter().any(|a| self.is_generic_func_value(a));
        let rsig = if !tparam_ids.is_empty() || any_generic_arg {
            match self.infer_call(
                call,
                sig,
                &tparam_ids,
                &mut args,
                nargs,
                ddd,
                partial_targs,
                &atargs,
            ) {
                Some(s) => s,
                // Inference stopped: `arguments` returns early with `rsig`
                // still the generic `sig`, and `callExpr` types the call from
                // it, invalidating the result only when it mentions the type
                // parameters. So `var s string = f(undefined, 1)` with
                // `f[P any](p, q P) int` still reports the assignment.
                None => return sig,
            }
        } else {
            sig
        };

        // Check each argument against its parameter type (of the resulting,
        // possibly instantiated, signature).
        let (rparams, rvariadic) = match self.types.get(rsig) {
            TypeData::Signature(s) => (s.params(), s.variadic()),
            _ => (params, variadic),
        };
        let rnpars = tuple_len(&self.types, rparams);
        // `check.sprintf("argument to %s", call.Fun)`, rendered only when an
        // argument is actually reported.
        let context = || format!("argument to {}", crate::exprstring::expr_string(&call.fun));
        for i in 0..nargs {
            let ptyp = self.param_type(rparams, rnpars, rvariadic, ddd, i);
            self.assignment_in(&mut args[i], Some(ptyp), &context);
        }
        rsig
    }

    /// Evaluate a call argument written as an explicit (possibly *partial*)
    /// instantiation of a generic function — `g[int]` — returning the type
    /// arguments it wrote when they do not complete the list.
    ///
    /// Returns `None` when `a` is not an index expression on a generic function
    /// (the caller evaluates it the ordinary way). An empty vector means the
    /// argument was fully instantiated and needs nothing further.
    ///
    /// Equivalent to the `unpackIndexedExpr` arms of `Checker.genericExprList`,
    /// including its `infer` flag: from go1.21 an argument may stay partially
    /// instantiated, because the call's own arguments finish the job. Passing
    /// `infer = true` here is what made `Satisfies(m, Contains[*Dep])` report
    /// "cannot infer the remaining type arguments (got 1, want 2)" at the
    /// argument rather than inferring `I` from `m`.
    fn generic_index_arg<'a>(&mut self, x: &mut Operand<'a>, a: &'a Expr) -> Option<Vec<TypeId>> {
        let infer = !self.allow_version(&crate::version::go1_21());
        let targs = match a {
            Expr::IndexExpr(ie) => {
                // `index_expr` evaluates the whole expression on its way to
                // deciding, so a *non*-generic index — an ordinary `m[k]`
                // argument — must leave no trace: the caller evaluates it
                // again the ordinary way, and without undoing this probe every
                // error inside it is reported twice.
                let mark = self.errors_mark();
                if !self.index_expr(x, ie) {
                    self.rollback_errors(mark);
                    *x = Operand::invalid();
                    return None;
                }
                self.func_inst(
                    x,
                    &ie.x,
                    std::slice::from_ref(&*ie.index),
                    ie.x.pos().0 as u32,
                    ie.lbrack.0 as u32,
                    infer,
                    None,
                )
            }
            Expr::IndexListExpr(ie) => {
                let mark = self.errors_mark();
                self.raw_expr_or_type(x, &ie.x, true);
                if !self.is_generic_func_value(x) {
                    // Not a generic function: undo the evaluation and let the
                    // ordinary path (conversion, indexing, error) handle it.
                    self.rollback_errors(mark);
                    *x = Operand::invalid();
                    return None;
                }
                self.func_inst(x, &ie.x, &ie.indices, ie.x.pos().0 as u32, ie.lbrack.0 as u32, infer, None)
            }
            _ => return None,
        };
        // `genericExprList` records the operand itself on this path, since it
        // bypassed `rawExpr`'s tail.
        x.expr = Some(a);
        self.record(x, a);
        Some(targs)
    }

    /// Infer the type arguments of a generic callee `sig` from the call's
    /// argument operands and return the instantiated (non-generic) signature.
    /// Returns `None` when inference fails, after reporting
    /// `CannotInferTypeArgs`; for an invalid argument, which was reported
    /// before, nothing more is reported.
    ///
    /// Equivalent to the inference slice of `Checker.arguments`. `partial_targs`
    /// are the callee's explicitly written type arguments when the call wrote
    /// some but not all of them; they occupy the first positions of the list
    /// `infer` starts from, exactly as upstream's `for len(targs) < len(tparams)
    /// { targs = append(targs, nil) }` leaves them. **Deferred**:
    /// untyped-argument default-type promotion (the `infer` step-3 carry, D11).
    /// Reverse inference from generic function arguments is handled below; a
    /// generic argument's operand type is rewritten in place to the
    /// instantiated signature, as upstream does before it checks the
    /// assignments.
    #[allow(clippy::too_many_arguments)]
    fn infer_call(
        &mut self,
        call: &CallExpr,
        sig: TypeId,
        tparam_ids: &[TypeId],
        args: &mut [Operand],
        nargs: usize,
        ddd: bool,
        partial_targs: &[TypeId],
        atargs: &[Vec<TypeId>],
    ) -> Option<TypeId> {
        // Build the parameter tuple matching the call's argument count
        // (variadic functions need their tail expanded — `infer` requires
        // `params.len() == args.len()`).
        let infer_params = self.call_param_tuple(sig, nargs, ddd);

        // Rename type parameters to avoid problems with recursive generic calls
        // (Go: `arguments` → `renameTParams` before `infer`).
        let (renamed_tparams, renamed_infer_params) = match infer_params {
            Some(p) => {
                let (tp, params) =
                    rename_tparams(&mut self.types, &mut self.objects, tparam_ids, p);
                (tp, Some(params))
            }
            None => {
                let (tp, _) = rename_tparams(&mut self.types, &mut self.objects, tparam_ids, sig);
                (tp, None)
            }
        };

        // Argument types feed step-1 unification (None for invalid operands →
        // skipped by `infer`). Untyped, non-nil constants are withheld from
        // step 1 (an untyped value can only match a single type parameter) and
        // supplied separately via `untyped_types` so `infer`'s step 3 can pick
        // their default type.
        let mut arg_types: Vec<Option<TypeId>> = Vec::with_capacity(args.len());
        let mut untyped_types: Vec<Option<TypeId>> = Vec::with_capacity(args.len());
        for a in args.iter() {
            let untyped = a.typ.is_some_and(|t| is_untyped(&self.types, t));
            if a.mode == OperandMode::Invalid {
                arg_types.push(None);
                untyped_types.push(None);
            } else if untyped {
                // Go's step-1 guard is `isTyped(arg.typ)`, not "is an untyped
                // *constant*". An untyped `nil` is a value, not a constant, so
                // testing the mode let it through to unification, where a
                // parameter type mentioning a type parameter cannot possibly
                // unify with untyped nil — and inference failed outright rather
                // than learning the type parameter from another argument.
                //
                // `source.Kind(ic, &corev1.Pod{}, nil)` is the shape: `object`
                // is right there in argument 2, and argument 3 sank the call.
                arg_types.push(None);
                // Step 3 promotes an untyped argument to its default type, and
                // untyped nil has none — Go excludes it explicitly
                // (`!arg.isNil()`), so it contributes nothing to either step.
                //
                // "Untyped" is not "untyped *constant*", here either: a
                // comparison yields an untyped **bool value**, and it has a
                // default type like any other untyped operand. Requiring
                // `mode == Constant` dropped it from step 3 as well as step 1,
                // so `optional.Some(n > 0)` — `func Some[T any](v T) Option[T]`
                // — could not infer `T` at all and took its package with it
                // (three of gitea's).
                let is_untyped_nil = a.typ.is_some_and(|t| {
                    matches!(
                        self.types.get(t),
                        TypeData::Basic(b) if b.kind() == crate::basic::BasicKind::UntypedNil
                    )
                });
                untyped_types.push(if is_untyped_nil { None } else { a.typ });
            } else {
                arg_types.push(a.typ);
                untyped_types.push(None);
            }
        }

        // Interface inference reads the *arguments'* method sets: unifying a
        // parameter `Iface[R]` against a concrete argument matches their methods
        // and learns `R` from the signatures. For a generic instance that only
        // works once the instance's methods have been substituted, and `infer`
        // is a fourth entry point into a method-set comparison that has to do
        // that itself — see `prepare_method_set` for why guff needs the step at
        // all and Go does not.
        //
        // It only shows with *two* arguments naming the same type parameter. One
        // argument leaves the parameter free, so unifying against the origin's
        // own `R` still binds something that happens to be right; the second
        // arrives with `R` already resolved and compares a substituted signature
        // against an unsubstituted one. Both print the same, and the error is
        // `cannot infer type arguments in call` — 24 of them across
        // controller-runtime, and none in any fixture with a one-argument call.
        for t in arg_types.iter().flatten() {
            self.prepare_method_set(*t);
        }

        // --- Reverse type inference (go1.21) -----------------------------
        //
        // An argument that is itself an *uninstantiated generic function* has
        // type parameters of its own, and the callee's type arguments can only
        // be inferred jointly with them:
        //
        //     func each[T any](xs []T, match MatchFunc[T]) {}
        //     func SemanticDeepEqual[U any](a, b U) bool { … }
        //     each([]S{…}, SemanticDeepEqual)   // T and U inferred together
        //
        // Upstream (`Checker.arguments`) clones each such argument signature,
        // renames its type parameters so `f(g, g)` gives the two `g`s distinct
        // identities, appends them to the callee's list, and hands the whole
        // problem to one `infer`. Without it every call of this shape fails —
        // kubernetes' `pkg/api/validate` had 21, all in one file, and lost the
        // package to them.
        let mut all_tparams = renamed_tparams.clone();
        let callee_ntparams = renamed_tparams.len();
        let mut generic_args: Vec<usize> = Vec::new();
        // Where each generic argument's type parameters start in the joint
        // list, so its own written type arguments seed the right slots.
        let mut arg_targ_slots: Vec<(usize, usize)> = Vec::new();
        for i in 0..arg_types.len() {
            let Some(at) = arg_types[i] else { continue };
            // A generic argument cannot have a defined (*Named) type, so
            // there is no underlying() step here — as upstream notes.
            let atparams: Vec<TypeId> =
                match crate::signature::signature_type_params(&self.types, at) {
                    Some(l) if !l.is_empty() => l.list().to_vec(),
                    _ => continue,
                };
            let (new_tparams, renamed) =
                rename_tparams(&mut self.types, &mut self.objects, &atparams, at);
            // `rename_tparams` does not touch the signature's own tparam
            // list, so re-point it at the fresh parameters.
            crate::signature::signature_set_type_params(
                &mut self.types,
                renamed,
                crate::typelists::TypeParamList::from_bound(new_tparams.clone()),
            );
            // Renaming is a substitution, which keeps `recvold`.
            if let Some(old) = self.recvold.get(&at).copied() {
                self.recvold.insert(renamed, old);
            }
            arg_types[i] = Some(renamed);
            arg_targ_slots.push((all_tparams.len(), new_tparams.len()));
            all_tparams.extend(new_tparams);
            generic_args.push(i);
        }
        if let Some(arg) = generic_args.first().and_then(|&i| call.args.get(i)) {
            self.verify_versionf(
                crate::util::start_pos(arg).0 as u32,
                &go1_21(),
                "implicitly instantiated function as argument",
            );
        }
        let renamed_tparams = all_tparams;

        // The callee's own type parameters come first, so the explicitly
        // written arguments land on the parameters they were written for; the
        // rest — the callee's unwritten ones and every generic argument's —
        // stay open for inference.
        let mut targs_in: Vec<Option<TypeId>> = vec![None; renamed_tparams.len()];
        for (i, t) in partial_targs.iter().take(callee_ntparams).enumerate() {
            targs_in[i] = Some(*t);
        }
        // A generic argument may itself have written some of its type
        // arguments (`Satisfies(m, Contains[*Dep])`): they pre-bind its first
        // slots and the rest are inferred with everything else.
        for (&i, &(start, count)) in generic_args.iter().zip(arg_targ_slots.iter()) {
            let Some(written) = atargs.get(i) else { continue };
            for (j, t) in written.iter().take(count).enumerate() {
                targs_in[start + j] = Some(*t);
            }
        }
        // `infer`: with every type argument given there is nothing to infer, and
        // an invalid argument was reported before.
        if targs_in.iter().any(Option::is_none) && args.iter().any(|a| a.mode == OperandMode::Invalid) {
            return None;
        }
        let typ_table = self.typ.clone();
        // Go enables shared-method interface inference for go1.21+ (an unset
        // language version defaults to current, so this is on by default).
        let enable_iface_inference = self.allow_version(&crate::version::go1_21());
        let mut notes = InferNotes::default();
        let result = infer_explained(
            &mut self.types,
            &mut self.objects,
            &self.packages,
            &renamed_tparams,
            &targs_in,
            renamed_infer_params,
            &arg_types,
            &untyped_types,
            &typ_table,
            enable_iface_inference,
            &mut notes,
        );
        // A constraint violation found by `infer`'s step 2 ends the call
        // there, as upstream's `infer` returns nil: `arguments` reports
        // `in call to f, X (type T) does not satisfy C[ cause]` at the call and
        // neither instantiates nor verifies.
        let unsatisfied = {
            let inferred: Vec<Option<TypeId>> = match &result {
                InferResult::Ok(ts) => ts.iter().copied().map(Some).collect(),
                InferResult::Failed(ts) => ts.clone(),
            };
            self.infer_unsatisfied(&renamed_tparams, &inferred, &notes)
        };
        // `call.Pos()`: the compiler's syntax tree puts a call at its `(`.
        // go/types' starts with the function.
        let at_call = crate::util::err_pos(call.lparen, call.fun.pos());
        if let Some(msg) = unsatisfied {
            let fun = crate::exprstring::expr_string(&call.fun);
            self.error(
                at_call,
                Code::CannotInferTypeArgs,
                format!("in call to {}, {}", fun, msg),
            );
            return None;
        }
        match result {
            InferResult::Ok(targs) => {
                // The first `callee_ntparams` entries belong to the callee; the
                // rest were contributed by generic function arguments and are
                // used to instantiate those, not this signature.
                // Instantiate each generic function argument with the type
                // arguments inferred for *its* parameters and write the result
                // back onto the operand, so the assignment check that follows
                // compares `func(S, S) bool` against `MatchFunc[S]` rather than
                // the uninstantiated `func[T any](T, T) bool`.
                let mut generic_arg_targs = Vec::new();
                let mut j = callee_ntparams;
                for &i in &generic_args {
                    let Some(at) = arg_types[i] else { continue };
                    let k = j + crate::signature::signature_type_params(&self.types, at)
                        .map(|l| l.len())
                        .unwrap_or(0);
                    let atargs: Vec<TypeId> = targs[j..k].to_vec();
                    let atargs_rec = atargs.clone();
                    let inst_arg = instantiate(
                        &mut self.types,
                        &mut self.objects,
                        &mut self.ctxt,
                        at,
                        atargs,
                    );
                    // `arguments` instantiates each generic argument through
                    // `instantiateSignature` with no written list, so its
                    // constraints are verified too and a violation is
                    // reported at the call (`ap(fn, S(""))`).
                    if let Some(atparams) = crate::signature::signature_type_params(&self.types, at)
                        .map(|l| l.list().to_vec())
                    {
                        generic_arg_targs.push((atparams, targs[j..k].to_vec()));
                    }
                    args[i].typ = Some(inst_arg);
                    // `instantiateSignature` records the argument's instance
                    // (`app(Gen, 1)` records `Gen`), and `arguments` records
                    // the instantiated type, since the argument was evaluated
                    // while still generic.
                    if let Some(e) = args[i].expr {
                        self.record_func_instance(e, atargs_rec, at, inst_arg);
                        let a = args[i].clone();
                        self.record(&a, e);
                    }
                    j = k;
                }
                // A non-generic callee with a generic argument — `take(objMatches)`
                // — has nothing of its own to instantiate; the inference existed
                // only to type the argument, which the loop above just did.
                if callee_ntparams == 0 {
                    return Some(sig);
                }
                let callee_targs: Vec<TypeId> =
                    targs.iter().copied().take(callee_ntparams).collect();
                let targs = callee_targs;
                let inst = instantiate(
                    &mut self.types,
                    &mut self.objects,
                    &mut self.ctxt,
                    sig,
                    targs.clone(),
                );
                // `instantiateSignature`'s deferred `verify`. A successful
                // inference does **not** imply the constraints hold: step 1
                // only unifies parameter types, so `fn(S(""))` for
                // `fn[X ~int | ~float64]` infers `X = S` and leaves the type
                // set, `comparable` and the like to this check. A violation is
                // reported at the written type argument when there is one
                // (`f3[S](…)`), otherwise at the call; the monomorphization
                // graph records the instance only when it verifies.
                let xlist: &[Expr] = if partial_targs.is_empty() {
                    &[]
                } else {
                    match call.fun.as_ref() {
                        Expr::IndexExpr(ie) => std::slice::from_ref(&*ie.index),
                        Expr::IndexListExpr(ie) => &ie.indices,
                        _ => &[],
                    }
                };
                let positions = xlist.iter().map(|e| crate::util::start_pos(e).0 as u32).collect();
                self.verify_later(at_call, tparam_ids.to_vec(), targs.clone(), positions);
                for (atparams, atargs) in generic_arg_targs {
                    self.verify_later(at_call, atparams, atargs, Vec::new());
                }
                // recordInstance: map the inferred callee identifier (`F` in
                // `F(args)`) to its inferred type arguments and instantiated
                // signature.
                self.record_func_instance(&call.fun, targs, sig, inst);
                Some(inst)
            }
            InferResult::Failed(inferred) => {
                let (at, msg) = match notes.argument.zip(notes.argument.and_then(|(i, _)| arg_types[i])) {
                    Some(((i, par), targ)) => {
                        let why = self.argument_mismatch(&renamed_tparams, &inferred, par, targ, &args[i]);
                        let fun = crate::exprstring::expr_string(&call.fun);
                        (args[i].pos() as u32, format!("in call to {fun}, {why}"))
                    }
                    None => (
                        at_call,
                        "cannot infer type arguments in call".to_string(),
                    ),
                };
                self.error(at, Code::CannotInferTypeArgs, msg);
                None
            }
        }
    }

    /// What `infer` says of an argument of type `targ` that does not unify with
    /// its parameter's type `par` (its `errorf` closure).
    fn argument_mismatch(
        &mut self,
        tparams: &[TypeId],
        inferred: &[Option<TypeId>],
        par: TypeId,
        targ: TypeId,
        arg: &Operand<'_>,
    ) -> String {
        let expr = arg.expr.map(crate::exprstring::expr_string).unwrap_or_default();
        let (targ, tpar) = (self.type_str(targ), self.type_str(par));
        if inferred.iter().all(Option::is_none) {
            let names: Vec<String> = tparams.iter().map(|&p| self.type_str(p)).collect();
            // `typeParamsString`
            let names = match names.as_slice() {
                [one] => one.clone(),
                [a, b] => format!("{a} and {b}"),
                [init @ .., last] => format!("{}, and {last}", init.join(", ")),
                [] => String::new(),
            };
            return format!("type {targ} of {expr} does not match {tpar} (cannot infer {names})");
        }
        let smap: crate::subst::SubstMap =
            tparams.iter().zip(inferred).filter_map(|(&p, t)| t.map(|t| (p, t))).collect();
        let got = crate::subst::subst(&mut self.types, &mut self.objects, &smap, None, &mut self.ctxt, par);
        if got == par {
            return format!("type {targ} of {expr} does not match {tpar}");
        }
        format!("type {targ} of {expr} does not match inferred type {} for {tpar}", self.type_str(got))
    }

    /// The message for a constraint violation `infer`'s step 2 ran into, if
    /// any: `X (type T) does not satisfy C` for the core-term step and
    /// `X (type T) does not satisfy C (cause)` for the method step
    /// (go1.27.1 `infer.go`), without the caller's `in call to` wrapper.
    ///
    /// A method-step failure is guff's unifier's verdict, which is stricter
    /// than upstream's on some shapes; it is reported only when the checker's
    /// method-set check (`hasAllMethods`, with `Identical`) agrees, against the
    /// constraint with the type arguments inferred so far substituted in. It
    /// comes first because upstream stops at it (see `InferNotes::methods`).
    fn infer_unsatisfied(
        &mut self,
        tparams: &[TypeId],
        inferred: &[Option<TypeId>],
        notes: &InferNotes,
    ) -> Option<String> {
        for &m in &notes.methods {
            let iface = crate::typeparam::type_param_iface(
                &mut self.types,
                &self.objects,
                &self.packages,
                m.tpar,
            );
            let mut smap: crate::subst::SubstMap = Default::default();
            for (&tp, t) in tparams.iter().zip(inferred.iter()) {
                if let Some(t) = t {
                    smap.insert(tp, *t);
                }
            }
            let substituted = crate::subst::subst(
                &mut self.types,
                &mut self.objects,
                &smap,
                None,
                &mut self.ctxt,
                iface,
            );
            self.expand_instance_methods(m.tx);
            self.ensure_method_sigs(m.tx);
            if let Err(cause) = self.has_all_methods(m.tx, substituted, true) {
                // The cause, though, names the constraint's own type
                // parameters, as upstream's unifier compares against the
                // unsubstituted `tpar.iface()`: `want Clone() X`, not
                // `want Clone() D`. That check (with `Identical`, where
                // upstream unifies) can fail earlier, on a method that only
                // mentions a type parameter, so its cause is used only when it
                // names the same method.
                let failed = |this: &mut Self, t: TypeId| {
                    this.missing_method(m.tx, t, true)
                        .map(|mm| mm.method.name(&this.objects).to_string())
                };
                let want = failed(self, substituted);
                let cause = match self.has_all_methods(m.tx, iface, true) {
                    Err(c) if want.is_some() && failed(self, iface) == want => c,
                    _ => cause,
                };
                return Some(format!(
                    "{} (type {}) does not satisfy {} {}",
                    self.type_str(m.tpar),
                    self.type_str(m.tx),
                    self.constraint_str(m.tpar),
                    cause
                ));
            }
        }
        notes.core.map(|c| {
            format!(
                "{} (type {}) does not satisfy {}",
                self.type_str(c.tpar),
                self.type_str(c.tx),
                self.constraint_str(c.tpar)
            )
        })
    }

    /// `tpar.Constraint()` rendered with the checker's qualifier.
    fn constraint_str(&self, tpar: TypeId) -> String {
        match crate::typeparam::type_param_constraint(&self.types, tpar) {
            Some(c) => self.type_str(c),
            None => "<nil>".to_string(),
        }
    }

    /// Build the parameter tuple for a call, expanding a variadic tail so it
    /// has exactly `nargs` entries (mirrors Go's `sigParams` adjustment). For
    /// non-variadic calls or `f(s...)` spreads, the signature's own parameter
    /// tuple is returned unchanged.
    fn call_param_tuple(&mut self, sig: TypeId, nargs: usize, ddd: bool) -> Option<TypeId> {
        let (params, variadic) = match self.types.get(sig) {
            TypeData::Signature(s) => (s.params(), s.variadic()),
            _ => return None,
        };
        let npars = tuple_len(&self.types, params);
        if !variadic || ddd || npars == 0 || nargs < npars - 1 {
            return params;
        }
        let params = params.unwrap();

        // Keep the first npars-1 params, then add one for each ... argument.
        let mut vars: Vec<crate::ObjectId> = Vec::with_capacity(nargs);
        for i in 0..npars - 1 {
            vars.push(tuple_at(&self.types, params, i));
        }
        let last = tuple_at(&self.types, params, npars - 1);
        let last_typ = last
            .typ(&self.objects)
            .unwrap_or_else(|| self.invalid_type());
        let last_name = last.name(&self.objects).to_string();
        let elem = {
            let u = last_typ.underlying(&self.types);
            if matches!(self.types.get(u), TypeData::Slice(_)) {
                slice_elem(&self.types, u)
            } else {
                self.invalid_type()
            }
        };
        while vars.len() < nargs {
            let p = new_param(&mut self.objects, last_name.clone(), elem);
            p.set_pkg(&mut self.objects, self.pkg);
            vars.push(p);
        }
        new_tuple(&mut self.types, &vars)
    }

    /// The parameter type an argument at index `i` is assigned to, accounting
    /// for variadic spreading.
    fn param_type(
        &self,
        params: Option<TypeId>,
        npars: usize,
        variadic: bool,
        ddd: bool,
        i: usize,
    ) -> TypeId {
        let params = match params {
            Some(p) => p,
            None => return self.invalid_type(),
        };
        if !variadic || i < npars - 1 {
            let v = tuple_at(&self.types, params, i);
            return v.typ(&self.objects).unwrap_or_else(|| self.invalid_type());
        }
        // Variadic tail (i >= npars-1): the last parameter is a slice `[]E`.
        let last = tuple_at(&self.types, params, npars - 1);
        let last_typ = last
            .typ(&self.objects)
            .unwrap_or_else(|| self.invalid_type());
        if ddd {
            // `f(a, b, s...)` — the spread argument has the slice type itself.
            last_typ
        } else {
            // `f(a, b, c)` — each tail argument has the element type.
            let u = last_typ.underlying(&self.types);
            if matches!(self.types.get(u), TypeData::Slice(_)) {
                slice_elem(&self.types, u)
            } else {
                self.invalid_type()
            }
        }
    }

    /// Evaluate each expression for its side effects (so variables are marked
    /// used and errors surface) discarding the result. Mirrors `Checker.use`.
    fn use_args(&mut self, args: &[Expr]) {
        // go/types' `check.use`: the blank identifier is skipped.
        self.use_n(args, false);
    }
    /// Resolve a qualified identifier `pkg.sel` where `pkg` names an imported
    /// package. Looks `sel` up in the package's scope and fills `x` from the
    /// resolved object (which is always fully initialized — imported objects
    /// don't need `objDecl`).
    ///
    /// Extracted from the front of `Checker.selector`. The cgo special cases
    /// and `usedPkgNames` bookkeeping are omitted.
    fn qualified_ident<'a>(
        &mut self,
        x: &mut Operand<'a>,
        sel_expr: &'a Expr,
        e: &SelectorExpr,
        pkg: crate::PackageId,
        sel: &str,
    ) {
        let pkg_scope = self.packages.get(pkg).scope();
        let exp = match scope_lookup(&self.scopes, pkg_scope, sel) {
            Some(o) => o,
            // Of an import that failed: the import is the error.
            None if self.fake_packages.contains(&pkg) => {
                self.set_selector_error(x, sel_expr);
                return;
            }
            None => {
                // Upstream prints `ast.Expr(e)`: the qualifier as written, so
                // an import alias, not the package's name.
                let qual = expr_string(sel_expr);
                // Prefer a case-insensitive hint when an exported name matches (D03).
                let hint = lookup_ignoring_case(&self.scopes, pkg_scope, sel, true)
                    .into_iter()
                    .next()
                    .map(|o| o.name(&self.objects).to_string());
                let msg = match hint {
                    Some(alt) => format!("undefined: {} (but have {})", qual, alt),
                    None => format!("undefined: {}", qual),
                };
                self.error(e.sel.pos().0 as u32, Code::UndeclaredImportedName, msg);
                self.set_selector_error(x, sel_expr);
                return;
            }
        };

        if !exp.exported(&self.objects) {
            let pname = self.packages.get(pkg).name().to_string();
            self.error(
                e.sel.pos().0 as u32,
                Code::UnexportedName,
                format!("name {} not exported by package {}", sel, pname),
            );
            // ok to continue
        }

        // The selector identifier denotes the resolved imported object.
        self.record_use(&e.sel, exp);

        let typ = exp
            .typ(&self.objects)
            .unwrap_or_else(|| self.invalid_type());
        match self.objects.get(exp) {
            ObjectData::Const(c) => {
                x.mode = OperandMode::Constant;
                x.val = Some(c.val().clone());
            }
            ObjectData::TypeName(_) => x.mode = OperandMode::TypeExpr,
            ObjectData::Var(_) => x.mode = OperandMode::Variable,
            ObjectData::Func(_) => x.mode = OperandMode::Value,
            ObjectData::Builtin(b) => {
                x.id = Some(b.id());
                x.mode = OperandMode::Builtin;
            }
            _ => {
                // PkgName/Nil can't be looked up in another package's scope.
                self.set_selector_error(x, sel_expr);
                return;
            }
        }
        x.typ = Some(typ);
        x.expr = Some(sel_expr);
    }

    /// Resolve a selector expression `x.f`, recording the result in `x`.
    ///
    /// Equivalent to `Checker.selector`. `want_type` requests that the whole
    /// selector denote a type (it never can here, so it is an error — matching
    /// Go's go.dev/issue/57522 guard).
    ///
    /// A qualified identifier (`pkg.X`) is handled up front via
    /// [`Checker::qualified_ident`].
    pub fn selector<'a>(&mut self, x: &mut Operand<'a>, sel_expr: &'a Expr, want_type: bool) {
        let e = match sel_expr {
            Expr::SelectorExpr(s) => s,
            _ => panic!("selector: expected SelectorExpr"),
        };
        let sel = e.sel.name.as_str().to_string();

        // Qualified identifier (`pkg.X`): if `e.X` is an identifier that resolves
        // to a package name, everything is handled here so operands never need a
        // dedicated "package" mode. With no Importer the only such package is
        // `unsafe`, whose scope holds the unsafe built-ins and `unsafe.Pointer`.
        if let Expr::Ident(ident) = e.x.as_ref() {
            if let Some(pname) = self.lookup(&ident.name) {
                if let Some(pkg) = pname.imported_pkg(&self.objects) {
                    // The leading identifier is a use of the package name.
                    self.record_use(ident, pname);
                    // Mark the package as used (Go: `usedPkgNames`), so the
                    // unused-import check does not flag it.
                    self.used_pkg_names.insert(pname);
                    self.qualified_ident(x, sel_expr, e, pkg, &sel);
                    return;
                }
            }
        }

        // Check the operand expression `e.X` (which may itself be a type, for
        // a method expression `T.M`).
        self.raw_expr_or_type(x, &e.x, false);
        match x.mode {
            OperandMode::Builtin => {
                // Go formats the operand: `len (built-in)`.
                let xs = format!("{} (built-in)", expr_string(&e.x));
                // Reported at `e.Sel` (go/types; types2 uses the '.').
                self.error(
                    e.sel.pos().0 as u32,
                    Code::UncalledBuiltin,
                    format!("invalid use of {} in selector expression", xs),
                );
                self.set_selector_error(x, sel_expr);
                return;
            }
            OperandMode::Invalid => {
                self.set_selector_error(x, sel_expr);
                return;
            }
            _ => {}
        }

        // We cannot select on an incomplete type; make sure it's complete
        // (go1.27).
        if let Some(t) = x.typ {
            if !self.is_complete(t) {
                self.set_selector_error(x, sel_expr);
                return;
            }
        }

        // A selector never denotes a type (go.dev/issue/57522).
        if want_type {
            self.error(
                e.sel.pos().0 as u32,
                Code::NotAType,
                format!("{}.{} is not a type", expr_string(&e.x), sel),
            );
            self.set_selector_error(x, sel_expr);
            return;
        }

        let xtyp = x.typ.unwrap_or_else(|| self.invalid_type());
        // Additionally, if x.typ is a pointer type, selecting implicitly
        // dereferences the value, meaning its base type must also be
        // complete (go1.27).
        let ptr_base = {
            let u = xtyp.underlying(&self.types);
            crate::conversions::is_pointer(&self.types, u)
                .then(|| crate::pointer::pointer_elem(&self.types, u))
        };
        if ptr_base.is_some_and(|b| !self.is_complete(b)) {
            self.set_selector_error(x, sel_expr);
            return;
        }
        let addressable = x.mode == OperandMode::Variable;
        let result = lookup_field_or_method(
            &mut self.types,
            &self.objects,
            &self.packages,
            xtyp,
            addressable,
            Some(self.pkg),
            &sel,
        );

        let (obj, index, indirect) = match result {
            LookupResult::Found {
                obj,
                index,
                indirect,
            } => (obj, index, indirect),
            LookupResult::Ambiguous { .. } => {
                self.error(
                    e.sel.pos().0 as u32,
                    Code::AmbiguousSelector,
                    format!("ambiguous selector {}.{}", expr_string(&e.x), sel),
                );
                self.set_selector_error(x, sel_expr);
                return;
            }
            LookupResult::PtrRecvRequired => {
                let ts = self.type_str(xtyp);
                let msg = if x.mode == OperandMode::TypeExpr {
                    format!(
                        "invalid method expression {}.{} (needs pointer receiver (*{}).{})",
                        ts, sel, ts, sel
                    )
                } else {
                    format!("cannot call pointer method {} on {}", sel, ts)
                };
                self.error(e.sel.pos().0 as u32, Code::InvalidMethodExpr, msg);
                self.set_selector_error(x, sel_expr);
                return;
            }
            LookupResult::NotFound => {
                // Don't report another error if the underlying type was
                // invalid (go.dev/issue/49541).
                let under = xtyp.underlying(&self.types);
                if !is_valid(&self.types, under) {
                    self.set_selector_error(x, sel_expr);
                    return;
                }
                let why = if is_interface_ptr(&self.types, xtyp) {
                    let ts = self.type_str(xtyp);
                    interface_ptr_error(&self.types, xtyp, &ts)
                } else {
                    // Look again with case folding for an alternative
                    // spelling (`lookupError`).
                    let alt = match lookup_field_or_method_fold(
                        &mut self.types,
                        &self.objects,
                        &self.packages,
                        xtyp,
                        addressable,
                        Some(self.pkg),
                        &sel,
                        true,
                    ) {
                        LookupResult::Found { obj, .. } => Some(obj),
                        _ => None,
                    };
                    self.lookup_error(xtyp, &sel, alt, false)
                };
                self.error(
                    e.sel.pos().0 as u32,
                    Code::MissingFieldOrMethod,
                    format!("{}.{} undefined ({})", expr_string(&e.x), sel, why),
                );
                self.set_selector_error(x, sel_expr);
                return;
            }
        };

        // Methods may not have a fully set-up signature yet.
        let is_func = matches!(self.objects.get(obj), ObjectData::Func(_));
        if is_func {
            self.obj_decl(obj);
        }

        if x.mode == OperandMode::TypeExpr {
            // Method expression `T.M`: the receiver becomes the first param.
            // A field selected from a type expression (`S.x`) is reported
            // at `e.X` (go1.27 `case *Var:` in selector).
            if !is_func {
                self.error(
                    e.x.pos().0 as u32,
                    Code::MissingFieldOrMethod,
                    format!(
                        "operand for field selector {} must be value of type {}",
                        sel,
                        self.type_str(xtyp)
                    ),
                );
                self.set_selector_error(x, sel_expr);
                return;
            }

            // recordSelection(MethodExpr) — also records the use of e.sel.
            let sel_obj = self.instantiated_method(xtyp, &index, obj);
            self.record_selection(
                e,
                SelectionKind::MethodExpr,
                xtyp,
                sel_obj,
                index.clone(),
                indirect,
            );

            let sig_id = self.method_sig_for_recv(xtyp, &index, obj);
            let (recv, params, results, variadic, tparams) = match self.types.get(sig_id) {
                TypeData::Signature(sig) => (
                    sig.recv(),
                    sig.params(),
                    sig.results(),
                    sig.variadic(),
                    sig.tparams.clone(),
                ),
                _ => (None, None, None, false, None),
            };
            if recv.is_none() {
                self.error(
                    e.sel.pos().0 as u32,
                    Code::InvalidDeclCycle,
                    "illegal cycle in method declaration".to_string(),
                );
                self.set_selector_error(x, sel_expr);
                return;
            }

            // Promote the receiver type (`x.typ`) to the new first parameter.
            // Its name follows the method's parameters, so the signature does
            // not mix named and unnamed parameters: the receiver's name (`_`
            // if it has none) when the first parameter is named, else none.
            let first_param_named = params
                .and_then(|p| match self.types.get(p) {
                    TypeData::Tuple(t) if t.len() > 0 => Some(t.at(0)),
                    _ => None,
                })
                .is_some_and(|v| !v.name(&self.objects).is_empty());
            let recv_name = if first_param_named {
                let n = recv
                    .map(|r| r.name(&self.objects).to_string())
                    .unwrap_or_default();
                if n.is_empty() {
                    "_".to_string()
                } else {
                    n
                }
            } else {
                String::new()
            };
            let arg0 = crate::object::var::new_param(&mut self.objects, recv_name, xtyp);
            let mut new_params: Vec<crate::ObjectId> = vec![arg0];
            if let Some(p_id) = params {
                let n = match self.types.get(p_id) {
                    TypeData::Tuple(t) => t.len(),
                    _ => 0,
                };
                for i in 0..n {
                    let var = match self.types.get(p_id) {
                        TypeData::Tuple(t) => t.at(i),
                        _ => unreachable!(),
                    };
                    new_params.push(var);
                }
            }
            let new_params_tup = crate::tuple::new_tuple(&mut self.types, &new_params);
            // A generic method (Go 1.27) keeps its own type parameters.
            let generic = tparams.as_ref().is_some_and(|l| l.len() > 0);
            let new_sig = crate::signature::new_generic_signature_type(
                &mut self.types,
                None,
                None,
                tparams,
                new_params_tup,
                results,
                variadic,
            );
            if generic && self.record_info {
                self.recvold
                    .insert(new_sig, crate::recording::RecvOld::MethodExpr);
            }
            x.mode = OperandMode::Value;
            x.typ = Some(new_sig);
            self.add_decl_dep(obj);
        } else {
            // Regular selector. recordSelection (which also records the use of
            // e.sel) runs before the kind dispatch so it doesn't clash with the
            // immutable `self.objects` borrow the match scrutinee holds.
            // `lookup_field_or_method` only ever returns a field Var or a
            // method Func here, so `is_func` selects the selection kind.
            let kind = if is_func {
                SelectionKind::MethodVal
            } else {
                SelectionKind::FieldVal
            };
            let sel_obj = if is_func {
                self.instantiated_method(xtyp, &index, obj)
            } else {
                obj
            };
            self.record_selection(e, kind, xtyp, sel_obj, index.clone(), indirect);
            // For a method value, compute the (possibly instantiated) signature
            // *before* the `self.objects.get(obj)` borrow below, since
            // `method_sig_for_recv` borrows `self` mutably.
            let method_sig = if is_func {
                Some(self.method_sig_for_recv(xtyp, &index, obj))
            } else {
                None
            };
            match self.objects.get(obj) {
                ObjectData::Var(_) => {
                    x.mode = if x.mode == OperandMode::Variable || indirect {
                        OperandMode::Variable
                    } else {
                        OperandMode::Value
                    };
                    x.typ = obj.typ(&self.objects);
                }
                ObjectData::Func(_) => {
                    // Method value: copy the signature with the receiver
                    // removed. For a generic instance receiver the signature is
                    // instantiated with the receiver's type arguments first.
                    let sig_id = method_sig.unwrap_or_else(|| self.invalid_type());
                    let (params, results, variadic, tparams) = match self.types.get(sig_id) {
                        TypeData::Signature(sig) => {
                            (sig.params(), sig.results(), sig.variadic(), sig.tparams.clone())
                        }
                        _ => (None, None, false, None),
                    };
                    // A generic method (Go 1.27) keeps its own type parameters.
                    let generic = tparams.as_ref().is_some_and(|l| l.len() > 0);
                    let new_sig = crate::signature::new_generic_signature_type(
                        &mut self.types,
                        None,
                        None,
                        tparams,
                        params,
                        results,
                        variadic,
                    );
                    // The receiver the selection drops is that of the
                    // selected method (re-typed to the instance for a method
                    // of a generic type's instance).
                    if generic && self.record_info {
                        let recv = sel_obj
                            .typ(&self.objects)
                            .and_then(|t| crate::signature::signature_recv(&self.types, t));
                        if let Some(recv) = recv {
                            self.recvold
                                .insert(new_sig, crate::recording::RecvOld::Recv(recv));
                        }
                    }
                    x.mode = OperandMode::Value;
                    x.typ = Some(new_sig);
                    self.add_decl_dep(obj);
                }
                _ => unreachable!("lookup returned a non-field, non-method object"),
            }
        }

        x.expr = Some(sel_expr);
    }

    /// The effective signature of method `method` selected on `recv_type` via
    /// the embedded-field path `index`.
    ///
    /// For a generic *instance* receiver (`Box[int]`), the looked-up method is
    /// the origin's method (`Box.Get`), whose signature still mentions the
    /// origin's type parameters (`T`). This substitutes the instance's type
    /// arguments (`int`) for the method's receiver type parameters, so the
    /// selected method has the instantiated signature — Go's `expandMethod`
    /// (the lazy `Named.Method(i)` expansion) done on demand at selection time.
    ///
    /// `index` is the full lookup path (embedded-field steps followed by the
    /// method index); the method may be *promoted* from an embedded generic
    /// field, in which case the receiver instance is not `recv_type` itself but
    /// the embedded type reached by walking `index`. Non-instance receivers
    /// return the method's signature unchanged.
    fn method_sig_for_recv(
        &mut self,
        recv_type: TypeId,
        index: &[i32],
        method: crate::ObjectId,
    ) -> TypeId {
        let sig = method
            .typ(&self.objects)
            .unwrap_or_else(|| self.invalid_type());
        // Walk the embedded-field steps (all index elements but the last, which
        // is the method index) to reach the type that actually declares the
        // method — for a promoted method this is an embedded field's type.
        let recv_owner = self.walk_embedded_path(recv_type, index);
        // The method may be found through a pointer receiver; look through it.
        let (base, _) = crate::lookup::deref(&self.types, recv_owner);
        let named = match crate::lookup::as_named(&self.types, base) {
            Some(n) => n,
            None => return sig,
        };
        let targs: Vec<TypeId> = match crate::named::named_type_args(&self.types, named) {
            Some(list) => list.list().to_vec(),
            None => return sig, // not an instance — nothing to substitute
        };
        let rparams: Vec<TypeId> =
            match crate::signature::signature_recv_type_params(&self.types, sig) {
                Some(list) => list.list().to_vec(),
                None => return sig,
            };
        if rparams.is_empty() || rparams.len() != targs.len() {
            return sig;
        }
        let smap = crate::subst::make_subst_map(&rparams, &targs);
        crate::subst::subst(
            &mut self.types,
            &mut self.objects,
            &smap,
            None,
            &mut self.ctxt,
            sig,
        )
    }

    /// The method object a selection of `method` on `recv_type` denotes: Go's
    /// `expandMethod`.
    ///
    /// On an instance of a generic type (`Box[int]`), go/types selects a copy
    /// of the declared method whose signature — receiver included — is
    /// instantiated, and whose `Origin()` is the declared method. That copy is
    /// what `Info.Uses` and `Info.Selections` record, so `FullName` says
    /// `(pkg.Box[int]).Get` and `typeutil.Callee` has an `Origin()` to take.
    /// guff used to record the declared method itself. Anything that is not
    /// an instance gets `method` back unchanged.
    ///
    /// A method of an interface belongs to the interface that declares it, not
    /// to the one it is selected from: with `type Outer[T any] interface{
    /// Inner[T] }`, selecting `M` on an `Outer[int]` — or on a type parameter
    /// it constrains — denotes `(pkg.Inner[int]).M`. Upstream gets there by
    /// giving each expanded interface its own methods (`replaceRecvType`),
    /// which `subst_interface` does not do.
    pub(crate) fn instantiated_method(
        &mut self,
        recv_type: TypeId,
        index: &[i32],
        method: crate::ObjectId,
    ) -> crate::ObjectId {
        let Some(declared) = method.typ(&self.objects) else {
            return method;
        };
        let recv_owner = self.walk_embedded_path(recv_type, index);
        let (base, _) = crate::lookup::deref(&self.types, recv_owner);
        // Through an alias: `type B = Box[int]` selects `(pkg.Box[int]).Get`.
        let mut inst = crate::alias::unalias_readonly(&self.types, base);
        if let TypeData::TypeParam(tp) = self.types.get(inst) {
            if let Some(bound) = tp.constraint() {
                inst = crate::alias::unalias_readonly(&self.types, bound);
            }
        }
        let is_interface = matches!(self.types.get(inst.underlying(&self.types)), TypeData::Interface(_));
        if is_interface {
            // The receiver of an interface method is the declaring type, or the
            // interface itself for a literal and for export data; only a
            // generic declaring type has instances to tell apart.
            let generic = crate::signature::signature_recv(&self.types, declared)
                .and_then(|r| r.typ(&self.objects))
                .is_some_and(|t| match self.types.get(t) {
                    TypeData::Named(n) => n.type_params().is_some(),
                    _ => false,
                });
            if !generic {
                return method;
            }
            let path = crate::interface::path_to_method(
                &self.types,
                &self.objects,
                &self.packages,
                inst,
                method,
            );
            if let Some(&owner) = path.as_ref().and_then(|p| p.last()) {
                inst = owner;
            }
        }
        // Only a method of an instance is expanded — even when its signature
        // does not mention the type parameters, its receiver does.
        let is_instance = crate::lookup::as_named(&self.types, inst)
            .is_some_and(|n| crate::named::named_type_args(&self.types, n).is_some());
        if !is_instance {
            return method;
        }
        if let Some(&m) = self.instance_methods.get(&(inst, method)) {
            return m;
        }
        // An interface's methods were substituted along with it.
        let sig = if is_interface {
            declared
        } else {
            self.method_sig_for_recv(recv_type, index, method)
        };
        // The receiver, re-typed to the instance (`*Box[int]` for a pointer
        // receiver).
        let Some(orig_recv) = crate::signature::signature_recv(&self.types, declared) else {
            return method;
        };
        let recv_typ = match orig_recv.typ(&self.objects).map(|t| self.types.get(t)) {
            Some(TypeData::Pointer(_)) => crate::pointer::new_pointer(&mut self.types, inst),
            _ => inst,
        };
        let recv_name = orig_recv.name(&self.objects).to_string();
        let recv = crate::object::var::new_param(&mut self.objects, recv_name, recv_typ);
        if let Some(pkg) = orig_recv.pkg(&self.objects) {
            recv.set_pkg(&mut self.objects, pkg);
        }
        let pos = orig_recv.pos(&self.objects);
        recv.set_pos(&mut self.objects, pos);
        crate::object::var::set_var_origin(&mut self.objects, recv, orig_recv);
        let (params, results, variadic, tparams) = match self.types.get(sig) {
            TypeData::Signature(s) => (s.params(), s.results(), s.variadic(), s.tparams.clone()),
            _ => return method,
        };
        // `expandMethod` drops the receiver type parameters but keeps a
        // generic method's own.
        let new_sig = crate::signature::new_generic_signature_type(
            &mut self.types,
            Some(recv),
            None,
            tparams,
            params,
            results,
            variadic,
        );
        let name = method.name(&self.objects).to_string();
        let copy = crate::object::func::new_func(&mut self.objects, name, Some(new_sig));
        if let Some(pkg) = method.pkg(&self.objects) {
            copy.set_pkg(&mut self.objects, pkg);
        }
        let pos = method.pos(&self.objects);
        copy.set_pos(&mut self.objects, pos);
        let origin = crate::object::func::func_origin(&self.objects, method);
        if let ObjectData::Func(f) = self.objects.get_mut(copy) {
            f.set_origin(origin);
        }
        self.instance_methods.insert((inst, method), copy);
        copy
    }

    /// Follow the embedded-field steps of a lookup `index` (every element except
    /// the last, which is the field/method index within the final type) from
    /// `start`, dereferencing pointers, and return the type reached — i.e. the
    /// type on which the looked-up member is actually declared.
    fn walk_embedded_path(&self, start: TypeId, index: &[i32]) -> TypeId {
        let mut t = start;
        if index.len() <= 1 {
            return t;
        }
        for &fi in &index[..index.len() - 1] {
            let (base, _) = crate::lookup::deref(&self.types, t);
            let u = base.underlying(&self.types);
            t = match self.types.get(u) {
                TypeData::Struct(s) if (fi as usize) < s.num_fields() => {
                    let f = s.field(fi as usize);
                    match f.typ(&self.objects) {
                        Some(ft) => ft,
                        None => return t,
                    }
                }
                _ => return t,
            };
        }
        t
    }

    /// Set the operand to the canonical invalid-selector state.
    /// Mirrors the `Error:` label in `Checker.selector`.
    fn set_selector_error<'a>(&mut self, x: &mut Operand<'a>, sel_expr: &'a Expr) {
        x.mode = OperandMode::Invalid;
        x.typ = Some(self.invalid_type());
        x.expr = Some(sel_expr);
    }
}

/// Reports whether `e` is a syntactic *type* form — one that can only ever
/// denote a type, never a value.
///
/// Used to decide how a call's function operand is evaluated: these forms have
/// no expression semantics, so they must go through `typ`. `Expr::FuncType` is
/// safe here because the parser produces `Expr::FuncLit` for `func() { ... }`;
/// a bare `func(...)` signature in expression position is only ever a
/// conversion target. `StarExpr` is deliberately excluded: `*T(x)` parses as
/// `*(T(x))`, so a pointer conversion always arrives parenthesised.
fn is_type_syntax(e: &Expr) -> bool {
    matches!(
        e,
        Expr::ParenExpr(_)
            | Expr::ArrayType(_)
            | Expr::StructType(_)
            | Expr::FuncType(_)
            | Expr::InterfaceType(_)
            | Expr::MapType(_)
            | Expr::ChanType(_)
    )
}
