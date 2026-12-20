//! SSA Program.

use crate::arena::Arena;
use crate::ids::{ConstId, FuncId, GlobalId, PackageId, BuiltinId};
use crate::mode::BuilderMode;
use crate::package::Package;
use crate::function::Function;
use crate::const_val::Const;
use crate::global::Global;
use crate::value::Value;
use guff_constant::Value as ConstantValue;
use guff_types::{ObjectId, TypeId, PackageId as TypePackageId};
use guff::position::FileSet;
use crate::hash::{HashMap, HashSet};
use std::sync::Arc;

/// Builtin represents a Go built-in function.
pub struct Builtin {
    pub name: String,
    pub typ: TypeId,
}

/// A Program is a partial or complete Go program converted to SSA form.
/// (Go: `Program`)
pub struct Program {
    pub mode: BuilderMode,
    pub packages: Arena<PackageId, Package>,
    pub functions: Arena<FuncId, Function>,
    pub constants: Arena<ConstId, Const>,
    pub globals: Arena<GlobalId, Global>,
    pub builtins: Arena<BuiltinId, Builtin>,
    /// maps each type-checker package to its SSA package
    pub package_map: HashMap<TypePackageId, PackageId>,
    // Type information from guff-types (Arc-shared with package / buildir snapshot).
    pub info: Arc<guff_types::Info>,
    pub type_arena: guff_types::TypeArena,
    pub object_arena: guff_types::ObjectArena,
    pub package_arena: guff_types::PackageArena,
    /// the FileSet that positions are relative to, used by the disassembler to
    /// render DebugRef `@ line:col` annotations. `None` until set via
    /// [`Program::set_fset`]. (Go: `Program.Fset`)
    pub fset: Option<Arc<FileSet>>,
    /// Memoized "does this type contain a free type parameter?" cache, consulted
    /// by [`Program::is_parameterized`]. (Go: `Program.hasParams`, a
    /// `typeparams.Free`.)
    pub has_params: crate::has_params::HasParams,
    /// Canonicalizes types and type-argument lists so generic instances with
    /// structurally-identical arguments share one SSA `Function`. (Go:
    /// `Program.canon`.)
    pub canon: crate::canon::Canonizer,
    /// Shared instantiation context, speeding up and deduplicating repeated
    /// `orig[targs...]` instantiations. (Go: `Program.ctxt`, a `types.Context`.)
    pub ctxt: guff_types::Context,
    /// Cache of type-checker method sets. (Go: `Program.MethodSets`.)
    pub method_set_cache: crate::methods::MethodSetCache,
    /// The core type of each type-parameter type a composite literal was
    /// built for (`T{a: 1}` with `T ~struct{a int}`), keyed by that type. The
    /// literal's `FieldAddr`s select from a `*T`, whose field is found through
    /// the core type; computing that needs `&mut TypeArena`, which readers of
    /// the built SSA (printer, analyzers) do not have. See
    /// [`Program::core_type_of_built`].
    pub literal_core_types: HashMap<TypeId, TypeId>,
    /// Maps concrete receiver types to lazily-built SSA method implementations.
    /// (Go: `Program.methodSets`.)
    pub concrete_method_sets: HashMap<TypeId, crate::methods::ConcreteMethodSet>,
    /// Memoization of [`Program::object_method`] for methods without package
    /// syntax. (Go: `Program.objectMethods`.)
    pub object_methods: HashMap<ObjectId, FuncId>,
    /// Functions waiting for [`crate::instantiate::Program::build_instance`].
    /// (Go: the builder's enqueue list, drained by `iterate`.)
    pub(crate) pending_builds: Vec<FuncId>,
    /// Types converted to `interface{}` during SSA construction, used by
    /// [`Program::runtime_types`]. Populated when interface conversions are
    /// emitted (currently empty until `MakeInterface` is fully modeled).
    /// (Go: `Program.makeInterfaceTypes`.)
    pub(crate) make_interface_types: HashSet<TypeId>,
    /// Function objects that cannot return normally, as the `ctrlflow`
    /// analysis proved them. `emit_call` puts a `Panic` behind a static call
    /// to one of these and starts an unreachable block, so the statements
    /// after `log.Fatal(…)` are gone before any analyzer sees the function.
    ///
    /// (Go: `Program.noReturn`, a `func(*types.Func) bool` installed by
    /// `(*Program).SetNoReturn`; `buildssa` passes `cfgs.NoReturn`. A set is
    /// enough here because guff's predicate is a fact lookup either way.)
    no_return: HashSet<ObjectId>,
    /// The package's Go version — the module's `go` line as `"go1.N"` (Go:
    /// `types.Config.GoVersion`, which go/packages fills from
    /// `Module.GoVersion`). Empty when unknown. Only read to derive each
    /// file's version for the go1.22 loop-variable gates; see
    /// [`crate::builder::file_before_go122`].
    pub go_version: String,
}

/// Returns the type of value `v`, interpreted in function `f`'s value-space.
pub fn value_type_of(prog: &Program, f: &Function, v: Value) -> TypeId {
    match v {
        Value::Param(p) => f.params.get(p).typ,
        Value::FreeVar(fv) => f.freevars.get(fv).typ,
        Value::Instr(i) => f
            .instrs
            .get(i)
            .result_type()
            .expect("value instruction has a result type"),
        Value::Global(g) => prog.globals.get(g).typ,
        Value::Const(c) => prog.constants.get(c).typ,
        Value::Builtin(b) => prog.builtins.get(b).typ,
        Value::Function(ff) => prog
            .functions
            .get(ff)
            .signature
            .expect("function value has a signature"),
    }
}

/// The source position of an SSA value, or `NO_POS` for one that denotes no
/// syntax. (Go: `Value.Pos()`.)
///
/// Parameters, globals and free variables carry no position in guff-ssa
/// (`Global.pos` is an explicit deferral), so they answer `NO_POS`; every
/// caller so far asks about instruction values.
pub fn value_pos(prog: &Program, f: &Function, v: Value) -> guff::Pos {
    match v {
        Value::Instr(i) => f.pos(i),
        Value::Function(fid) => prog.func_pos(fid),
        _ => guff::NO_POS,
    }
}

impl Program {
    pub fn new(
        mode: BuilderMode,
        info: impl Into<Arc<guff_types::Info>>,
        type_arena: guff_types::TypeArena,
        object_arena: guff_types::ObjectArena,
        package_arena: guff_types::PackageArena,
    ) -> Self {
        Self {
            mode,
            packages: Arena::new(),
            functions: Arena::new(),
            constants: Arena::new(),
            globals: Arena::new(),
            builtins: Arena::new(),
            package_map: HashMap::default(),
            info: info.into(),
            type_arena,
            object_arena,
            package_arena,
            fset: None,
            has_params: crate::has_params::HasParams::default(),
            canon: crate::canon::Canonizer::default(),
            ctxt: guff_types::Context::new(),
            method_set_cache: crate::methods::MethodSetCache::default(),
            literal_core_types: HashMap::default(),
            concrete_method_sets: HashMap::default(),
            object_methods: HashMap::default(),
            pending_builds: Vec::new(),
            make_interface_types: HashSet::default(),
            no_return: HashSet::default(),
            go_version: String::new(),
        }
    }

    /// Installs the "cannot return normally" predicate. Must be called before
    /// the package is built — `emit_call` reads it as each call is emitted.
    /// (Go: `(*Program).SetNoReturn`.)
    pub fn set_no_return(&mut self, no_return: HashSet<ObjectId>) {
        self.no_return = no_return;
    }

    /// Whether the function object `obj` cannot return normally.
    pub fn is_no_return(&self, obj: ObjectId) -> bool {
        self.no_return.contains(&obj)
    }

    /// core_type_of_built is the core type of `t`, for a type that the built
    /// SSA selects fields or elements from: its underlying type, or for a
    /// type-parameter type a composite literal was built for, the core type
    /// recorded then (`literal_core_types`). (Go: `typeparams.CoreType(t)`
    /// as `fieldOf` and the analyzers reading `FieldAddr` use it.)
    pub fn core_type_of_built(&self, t: TypeId) -> TypeId {
        match self.literal_core_types.get(&t) {
            Some(&c) => c,
            None => t.underlying(&self.type_arena),
        }
    }

    /// Reports whether any of `types` contains a free type parameter. (Go:
    /// `(*Program).isParameterized`.)
    ///
    /// The SSA builder uses this to distinguish a fully-concrete generic
    /// instantiation (which can be built directly under `InstantiateGenerics`)
    /// from one that still mentions type parameters (which needs a wrapper).
    pub fn is_parameterized(&mut self, types: &[TypeId]) -> bool {
        types
            .iter()
            .any(|&t| self.has_params.has(&self.type_arena, &self.object_arena, t))
    }

    /// set_fset records the FileSet used to resolve source positions for
    /// disassembly (DebugRef `@ line:col`).
    pub fn set_fset(&mut self, fset: Arc<FileSet>) {
        self.fset = Some(fset);
    }

    /// basic_type returns the [`TypeId`] of the predeclared `Basic` type of the
    /// given `kind` (e.g. `bool`), looked up in the type arena. This is the SSA
    /// analog of Go's `types.Typ[kind]`; the builder needs it to synthesize
    /// values such as the `init$guard` flag whose types are not present in any
    /// source expression.
    ///
    /// # Panics
    /// Panics if the arena has no such basic type. Any arena seeded from the
    /// type-checker universe contains all predeclared basics.
    /// The source position of a function's declaration. (Go: `Function.Pos()`)
    ///
    /// A function literal carries it on the function itself; a named function's
    /// lives on the type-checker object it was declared from.
    pub fn func_pos(&self, fid: FuncId) -> guff::Pos {
        let f = self.functions.get(fid);
        if f.decl_pos.is_valid() {
            return f.decl_pos;
        }
        f.object
            .map(|obj| guff::Pos(obj.pos(&self.object_arena) as i64))
            .unwrap_or(guff::NO_POS)
    }

    pub fn basic_type(&self, kind: guff_types::BasicKind) -> TypeId {
        guff_types::lookup_basic(&self.type_arena, kind)
            .unwrap_or_else(|| panic!("no predeclared basic type {:?} in arena", kind))
    }

    /// The predeclared `rune`: `int32` under its own name. (Go: `tRune`,
    /// `types.Universe.Lookup("rune").Type()` — "prints as "rune" (Typ[Rune]
    /// is same as Int32)".) `basic_type(RUNE)` answers `Typ[Int32]`, which
    /// prints as `int32` — gosec G115 names a string-range value by it.
    pub fn rune_type(&self) -> TypeId {
        guff_types::lookup_rune(&self.type_arena)
            .unwrap_or_else(|| self.basic_type(guff_types::BasicKind::Int32))
    }

    /// Returns a new slice of all SSA packages created in this program, in
    /// unspecified order. (Go: `(*Program).AllPackages`.)
    pub fn all_packages(&self) -> Vec<PackageId> {
        self.packages.iter().map(|(id, _)| id).collect()
    }

    /// Records that a runtime type descriptor may be needed for `t`. (Go:
    /// membership in `makeInterfaceTypes`.)
    pub fn note_runtime_type(&mut self, t: TypeId) {
        self.make_interface_types.insert(t);
    }

    /// The types boxed into an interface anywhere in this program — the seeds
    /// [`Self::runtime_types`] starts from (Go: `makeInterfaceTypes`). For a
    /// caller that holds the program behind a shared reference and so cannot
    /// run `runtime_types`, which interns `*T` for every named `T` it reaches.
    pub fn make_interface_types(&self) -> impl Iterator<Item = TypeId> + '_ {
        self.make_interface_types.iter().copied()
    }

    /// Returns types for which a runtime type descriptor may be required.
    /// (Go: `(*Program).RuntimeTypes`, whose contents `needMethodsOf` builds.)
    ///
    /// Boxing a value into an interface makes its *whole shape* reachable
    /// through reflection, not just the boxed type: go/ssa's `needMethods`
    /// recurses into element, field, key, parameter and result types, and into
    /// `*T` for every named `T`. That closure is the difference between
    /// "`*CLI` was converted to an interface" and "every method of every type
    /// hanging off `CLI` is reachable" — which is what
    /// [`crate::ssautil::all_functions`] turns into call-graph nodes.
    /// syncthing's `(*serveCmd).monitorMain` is reached only this way: nothing
    /// boxes `serveCmd`, but the kong CLI struct that holds it is boxed.
    ///
    /// The `skip` flag mirrors go/ssa: a named type's *underlying* is visited
    /// so its components are reached, but is not itself a runtime type (its
    /// method set is empty by construction, and `RuntimeTypes` omits it).
    pub fn runtime_types(&mut self) -> Vec<TypeId> {
        let seeds: Vec<TypeId> = self.make_interface_types.iter().copied().collect();
        // `visited` maps a type to the `skip` it was recorded with, so a type
        // first seen as an underlying (skip) is re-visited if it is later
        // reached in its own right.
        let mut visited: crate::hash::HashMap<TypeId, bool> = Default::default();
        let mut out: Vec<TypeId> = Vec::new();
        let mut stack: Vec<(TypeId, bool)> = seeds.into_iter().map(|t| (t, false)).collect();
        // A pathological generic instantiation can grow this without bound;
        // the cap is far above any real package and keeps the walk linear.
        const MAX_RUNTIME_TYPES: usize = 100_000;
        while let Some((t, skip)) = stack.pop() {
            if visited.len() > MAX_RUNTIME_TYPES {
                break;
            }
            match visited.get(&t) {
                // Already visited at least as thoroughly as this.
                Some(&prev) if !prev || skip => continue,
                _ => {}
            }
            visited.insert(t, skip);
            if !skip {
                out.push(t);
            }
            let resolved = guff_types::alias::unalias_readonly(&self.type_arena, t);
            if resolved != t {
                stack.push((resolved, skip));
                continue;
            }
            self.push_method_signatures(t, &mut stack);
            match self.type_arena.get(t) {
                guff_types::TypeData::Basic(_)
                | guff_types::TypeData::Interface(_)
                | guff_types::TypeData::TypeParam(_)
                | guff_types::TypeData::Union(_)
                | guff_types::TypeData::Alias(_) => {}
                guff_types::TypeData::Pointer(p) => stack.push((p.elem(), false)),
                guff_types::TypeData::Slice(sl) => stack.push((sl.elem(), false)),
                guff_types::TypeData::Array(a) => stack.push((a.elem(), false)),
                guff_types::TypeData::Chan(c) => stack.push((c.elem(), false)),
                guff_types::TypeData::Map(m) => {
                    stack.push((m.key(), false));
                    stack.push((m.elem(), false));
                }
                guff_types::TypeData::Struct(st) => {
                    let fields: Vec<guff_types::ObjectId> =
                        (0..st.num_fields()).map(|i| st.field(i)).collect();
                    for f in fields {
                        if let Some(ft) = f.typ(&self.object_arena) {
                            stack.push((ft, false));
                        }
                    }
                }
                guff_types::TypeData::Tuple(tp) => {
                    let vars: Vec<guff_types::ObjectId> =
                        (0..tp.len()).map(|i| tp.at(i)).collect();
                    for v in vars {
                        if let Some(vt) = v.typ(&self.object_arena) {
                            stack.push((vt, false));
                        }
                    }
                }
                guff_types::TypeData::Signature(sig) => {
                    let params = sig.params();
                    let results = sig.results();
                    for tup in [params, results].into_iter().flatten() {
                        stack.push((tup, false));
                    }
                }
                guff_types::TypeData::Named(_) => {
                    let under = t.underlying(&self.type_arena);
                    let ptr = guff_types::new_pointer(&mut self.type_arena, t);
                    stack.push((ptr, false));
                    stack.push((under, true));
                }
            }
        }
        // Deterministic order for callers that walk these (ssautil::all_functions).
        // TypeId has no public Ord; Debug is stable for a given arena id.
        // `sort_by_cached_key` renders each id once rather than at every
        // comparison — the closure now runs over the whole reflective closure,
        // not just the handful of directly-boxed types.
        out.sort_by_cached_key(|t| format!("{t:?}"));
        out.dedup();
        out
    }

    /// `ForEachElement`'s "recursion over signatures of each method": every
    /// type it visits has the parameters and results of each method in its
    /// method set walked, skipping methods with type parameters of their own.
    /// A boxed `T` whose method returns `*inner` (or takes it, or returns a
    /// `func(*inner)`) makes `inner` a runtime type, and with it every method
    /// of `*inner` a root of [`crate::ssautil::all_functions`]. gosec's taint
    /// engine reads that set as its call graph's nodes: without the walk such
    /// a method was no node, its call to a log sink no edge, and G706 went
    /// unreported.
    ///
    /// Upstream computes each visited type's full method set; this walks only
    /// the methods each named type *declares*, plus an interface's methods,
    /// which reaches the same signatures for far less work. A promoted method
    /// has the signature its declaring type gave it, and that type is visited
    /// too — an embedded field's type is visited like any other field's, and
    /// visiting a named `T` visits `*T`, so the declared methods of `T` cover
    /// the method sets of `T`, `*T` and of every struct that embeds either.
    /// (Computing the method sets made runtime_types several times slower on
    /// prometheus: the closure holds thousands of types per package.)
    ///
    /// A generic instance's declared methods are the origin's: guff's checker
    /// leaves an instance's own list empty until something expands it, and
    /// an instance that only appears as a field type is never expanded. So the
    /// origin's methods are taken and the instance's type arguments are
    /// substituted for their receiver type parameters — go/types'
    /// `MethodSet` returns the expanded copies, so `Box[inner]` with
    /// `Get() *T` reaches `inner` upstream. A `Box[inner]` whose methods never
    /// mention `T` does not reach `inner`, upstream or here.
    fn push_method_signatures(&mut self, t: TypeId, stack: &mut Vec<(TypeId, bool)>) {
        use guff_types::TypeData;
        let (methods, owner): (Vec<ObjectId>, Option<TypeId>) = match self.type_arena.get(t) {
            TypeData::Interface(_) => {
                let n = guff_types::interface::interface_num_methods(
                    &mut self.type_arena,
                    &self.object_arena,
                    &self.package_arena,
                    t,
                );
                let methods = (0..n)
                    .map(|i| {
                        guff_types::interface::interface_method(
                            &mut self.type_arena,
                            &self.object_arena,
                            &self.package_arena,
                            t,
                            i,
                        )
                    })
                    .collect();
                (methods, None)
            }
            TypeData::Named(n) => {
                let decl = match n.instance() {
                    Some(inst) if n.num_methods() == 0 => inst.orig,
                    _ => t,
                };
                let methods = (0..guff_types::named::named_num_methods(&self.type_arena, decl))
                    .map(|i| guff_types::named::named_method(&self.type_arena, decl, i))
                    .collect();
                (methods, Some(t))
            }
            _ => return,
        };
        for m in methods {
            let Some(sig) = m.typ(&self.object_arena) else { continue };
            if guff_types::signature_type_params(&self.type_arena, sig).is_some_and(|p| !p.list().is_empty()) {
                continue;
            }
            let mut subster = owner.and_then(|owner| self.receiver_subster(sig, owner));
            let tuples = [
                guff_types::signature::signature_params(&self.type_arena, sig),
                guff_types::signature::signature_results(&self.type_arena, sig),
            ];
            for tup in tuples.into_iter().flatten() {
                let tup = match subster.as_mut() {
                    // A substitution builds fresh instances (`List[A]` gets a
                    // new id each time), so a method whose signature mentions
                    // its own type — `func (l List[T]) Next() List[T]` — would
                    // feed the walk a new `List[A]` forever, and the walk would
                    // run into `MAX_RUNTIME_TYPES` and drop everything after.
                    // Canonicalizing maps identical results to one id, which
                    // `visited` then recognizes (upstream dedups with
                    // `typeutil.Map`, i.e. `types.Identical`).
                    Some(s) => {
                        let sub = s.typ(&mut self.type_arena, &mut self.object_arena, tup);
                        self.canon.canonical_type(
                            &mut self.type_arena,
                            &self.object_arena,
                            &self.package_arena,
                            sub,
                        )
                    }
                    None => tup,
                };
                stack.push((tup, false));
            }
        }
    }

    /// A substitution of `owner`'s type arguments for the receiver type
    /// parameters of method signature `sig`, when `sig` is the origin's —
    /// i.e. `owner` is an instance and `sig` still has receiver type
    /// parameters. `None` when there is nothing to substitute.
    fn receiver_subster(&self, sig: TypeId, owner: TypeId) -> Option<crate::subst::Subster> {
        let ta = &self.type_arena;
        if !matches!(ta.get(owner), guff_types::TypeData::Named(_)) {
            return None;
        }
        let targs: Vec<TypeId> = guff_types::named::named_type_args(ta, owner)?.list().to_vec();
        let rparams: Vec<TypeId> =
            guff_types::signature::signature_recv_type_params(ta, sig)?.list().to_vec();
        if targs.is_empty() || rparams.len() != targs.len() || targs == rparams {
            return None;
        }
        // The origin's own type parameters too: a signature may be written in
        // either, depending on how the method was declared and checked.
        let origin = guff_types::named::named_origin(ta, owner);
        let oparams: Vec<TypeId> = match ta.get(origin) {
            guff_types::TypeData::Named(n) => n.type_params().map(|p| p.list().to_vec()).unwrap_or_default(),
            _ => Vec::new(),
        };
        let (oparams, oargs) = if oparams.len() == targs.len() {
            (oparams, targs.clone())
        } else {
            (Vec::new(), Vec::new())
        };
        Some(crate::subst::Subster::with_recv_and_type(&rparams, &targs, &oparams, &oargs))
    }

    /// emit_const returns a constant with the specified value and type.
    /// (Go: `Program.Const`)
    pub fn emit_const(&mut self, val: Option<ConstantValue>, typ: TypeId) -> Value {
        // TODO: deduplication
        let val = match val {
            Some(v) => Some(v),
            None => self.zero_constant_value(typ),
        };
        let id = self.constants.alloc(Const::new(val, typ));
        Value::Const(id)
    }

    /// go/ssa's `NewConst` normalization: a `None` value becomes the type's
    /// zero when every type in the type set agrees on what that zero *looks
    /// like* — `false`, `0` or `""`. Everything else keeps `None`, which is
    /// what "nil" means for a pointer, an interface, a map, a slice, a channel,
    /// a signature, a struct or an array.
    ///
    /// `soleTypeKind` folds float and complex into `IsInteger`, so the zero of
    /// a `float64` is the *integer* `0` there too; this follows it rather than
    /// inventing a float zero.
    ///
    /// Without this, "no value" meant two different things — a nil pointer and
    /// the zero of an `int` — and every consumer had to tell them apart on its
    /// own. `unparam`'s `eqlConsts` is the one that showed it: a call passing
    /// `var s string` and a call passing `""` disagreed, so "always receives"
    /// went unreported (authelia `runCryptoPairGenerate`). `gosec_g115` had
    /// already grown a local normalization for the same reason.
    fn zero_constant_value(&mut self, typ: TypeId) -> Option<ConstantValue> {
        use guff_types::{IS_BOOLEAN, IS_INTEGER, IS_NUMERIC, IS_STRING};

        // The terms first, then the arena: `under_is` holds it mutably while it
        // computes an interface's type set, and reading a `Basic`'s info needs
        // it too. Upstream stops as soon as the state is empty; folding all the
        // terms afterwards reaches the same state.
        let mut unders: Vec<Option<TypeId>> = Vec::new();
        guff_types::under::under_is(
            &mut self.type_arena,
            &self.object_arena,
            &self.package_arena,
            typ,
            |u| {
                unders.push(u);
                true
            },
        );
        let mut state = IS_BOOLEAN.0 | IS_INTEGER.0 | IS_STRING.0;
        for u in unders {
            let mut c = 0u32;
            if let Some(u) = u {
                if let guff_types::arena::TypeData::Basic(b) = self.type_arena.get(u) {
                    c = b.info().0;
                }
            }
            if c & IS_NUMERIC.0 != 0 {
                c = IS_INTEGER.0;
            }
            state &= c;
        }
        if state & IS_BOOLEAN.0 != 0 {
            Some(ConstantValue::Bool(false))
        } else if state & IS_INTEGER.0 != 0 {
            Some(ConstantValue::Int64(0))
        } else if state & IS_STRING.0 != 0 {
            Some(ConstantValue::String(std::sync::Arc::new(Vec::new())))
        } else {
            None
        }
    }

    /// Applies the building function's type-parameter substitution to `t`, if any.
    /// (Go: `(*Function).typ`.)
    pub fn function_typ(&mut self, fid: FuncId, t: TypeId) -> TypeId {
        match self.functions.get_mut(fid).subst.as_mut() {
            Some(subst) => subst.typ(&mut self.type_arena, &mut self.object_arena, t),
            None => t,
        }
    }

    /// finish_function performs post-construction passes on a function.
    pub fn finish_function(&mut self, func_id: FuncId) {
        let f = self.functions.get_mut(func_id);
        if f.blocks.is_empty() {
            return;
        }

        // Remove from f.locals any Allocs that escape to the heap.
        // (Go: `Function.finishBody`.) A cell whose address was taken can be
        // written through that pointer, so it is no longer a plain frame slot;
        // `wastedassign` is the analyzer that reads `locals` and it must not
        // reason about such a cell from its stores alone.
        let heap: Vec<crate::ids::InstrId> = f
            .locals
            .iter()
            .copied()
            .filter(|&id| matches!(f.instrs.get(id), crate::instr::InstrData::Alloc(a) if a.heap))
            .collect();
        if !heap.is_empty() {
            f.locals.retain(|id| !heap.contains(id));
        }

        crate::blockopt::optimize_blocks(f);
        crate::dom::build_dom_tree(f);

        if !self.mode.contains(crate::mode::BuilderMode::NAIVE_FORM) {
            // `lift` leaves the CFG alone, so the blocks and dominator tree
            // built above stay valid. Like go/ssa and honnef `finishBody`,
            // the blocks are not optimized again: a block that lifting
            // emptied (`if c { x = 2 }; x = 3`) and the `if` into it remain.
            crate::lift::lift(self, func_id);
        }

        // Assign register numbers ("tN") once all transformation passes are done.
        self.functions.get_mut(func_id).number_registers();
    }
}
