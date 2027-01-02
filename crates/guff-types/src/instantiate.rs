//! Port of `cmd/compile/internal/types2/instantiate.go`.
//!
//! Public [`instantiate`] API for creating instances of generic `Named`,
//! `Alias`, and `Signature` types from type arguments. Internally
//! [`new_named_instance`] / [`new_alias_instance`] /
//! [`new_signature_instance`] do the actual work and are also called
//! from [`crate::subst`] when substitution needs to instantiate.
//!
//! Chunk-9 simplifications:
//! - **No validation.** Go's `Instantiate` accepts a `validate` flag that
//!   triggers constraint-satisfaction checks via `unify.go`. We don't
//!   have unify yet; `instantiate` always behaves like `validate=false`.
//! - **Eager Named expansion.** Go expands a Named instance's underlying
//!   lazily (via `Named.Underlying()`). We expand eagerly here, registering
//!   the placeholder in the Context first to break cycles, and breadth first
//!   (`expand_named`). An instance whose expansion never ends (`type U[P any]
//!   struct{ u *U[U[P]] }`, which `monomorph` rejects) is expanded a few levels
//!   deep and the rest on demand (`expand_unexpanded`).
//! - **Lazy method expansion.** A Named instance stores no expanded method
//!   list of its own. Instead, method resolution on instances is done on
//!   demand at selection time (chunk 67 / D05): `named_lookup_method` searches
//!   the origin's methods, and `Checker::method_sig_for_recv` substitutes the
//!   instance's type arguments into the selected method's signature. This
//!   mirrors Go, whose `Named.Method(i)` expands a copy of the origin's i-th
//!   method rather than mutating any shared list.

use crate::arena::{ObjectArena, ObjectData, ObjectId, TypeArena, TypeData, TypeId};
use crate::context::Context;
use crate::named::Instance;
use crate::subst::{make_subst_map, subst};
use crate::typelists::new_type_list;

/// Instantiate `orig` (a generic `Named`, `Alias`, or `Signature`) with
/// the supplied type arguments.
///
/// Equivalent to `types2.Instantiate` minus the `validate` path.
///
/// Under incomplete hybrid type info, length mismatches / empty `targs` /
/// non-generic `orig` soft-return `orig` unchanged (same doctrine as
/// [`crate::subst::subst_named`]) rather than panicking — SSA must not abort
/// the whole package build.
pub fn instantiate(
    arena: &mut TypeArena,
    oarena: &mut ObjectArena,
    ctxt: &mut Context,
    orig: TypeId,
    targs: Vec<TypeId>,
) -> TypeId {
    if targs.is_empty() {
        return orig;
    }
    instance(arena, oarena, ctxt, orig, targs)
}

/// Internal dispatch. Equivalent to `Checker.instance`.
fn instance(
    arena: &mut TypeArena,
    oarena: &mut ObjectArena,
    ctxt: &mut Context,
    orig: TypeId,
    targs: Vec<TypeId>,
) -> TypeId {
    // Dedup via context.
    if let Some(existing) = ctxt.lookup(orig, &targs) {
        expand_unexpanded(arena, oarena, ctxt, existing);
        return existing;
    }
    if let Some(existing) = ctxt.expansion.as_ref().and_then(|e| e.find(arena, oarena, orig, &targs)) {
        return ctxt.update(orig, targs, existing);
    }
    let kind = orig.kind(arena);
    use crate::TypeKind as K;
    match kind {
        K::Named => new_named_instance(arena, oarena, ctxt, orig, targs),
        K::Alias => new_alias_instance(arena, oarena, ctxt, orig, targs),
        K::Signature => new_signature_instance(arena, oarena, ctxt, orig, targs),
        // Incomplete hybrid info / wrong kind — soft-return origin.
        _ => orig,
    }
}

/// Construct a new Named instance: `orig[targs...]`.
///
/// Equivalent to `(*Checker).newNamedInstance` + eager
/// `Named.expandRHS`. The result is registered with `ctxt` so concurrent
/// instantiations of the same `(orig, targs)` return the same TypeId.
///
/// Soft-returns `orig` when `orig` is not a generic Named. When `targs`/
/// `tparams` lengths disagree the instance's underlying is `Typ[Invalid]`
/// (the error is reported by the checker).
pub fn new_named_instance(
    arena: &mut TypeArena,
    oarena: &mut ObjectArena,
    ctxt: &mut Context,
    orig: TypeId,
    targs: Vec<TypeId>,
) -> TypeId {
    // Snapshot origin metadata.
    let (orig_obj, orig_from_rhs, orig_tparams) = match arena.get(orig) {
        TypeData::Named(n) => {
            let tparams_list: Vec<TypeId> = n
                .tparams
                .as_ref()
                .map(|l| l.list().to_vec())
                .unwrap_or_default();
            (n.obj(), n.from_rhs(), tparams_list)
        }
        _ => return orig,
    };
    // A count mismatch still yields an instance (go/types' `newNamedInstance`
    // does not look at the count): its underlying is `Typ[Invalid]`, as
    // `Named.expandRHS` returns when `targs.Len() != tpars.Len()`. The
    // checker reports the mismatch later (`instantiatedType`'s deferred
    // `validateTArgLen`), so `G2[C](nil)` still reports `cannot convert nil
    // to type G2[C]` first. Returning `orig` here made the instance a bare
    // generic type. A non-generic origin (no type parameters; only
    // incomplete hybrid info asks for that, the checker's `genericType`
    // never does) still soft-returns `orig`.
    if orig_tparams.is_empty() {
        return orig;
    }
    let count_mismatch = targs.len() != orig_tparams.len();

    // Allocate the new Named (placeholder underlying — will fill via
    // substitution below).
    let new_id = crate::named::new_named(arena, oarena, orig_obj, None, vec![]);

    // Snapshot origin's tparams clone before re-borrowing mutably.
    let orig_tparams_list = match arena.get(orig) {
        TypeData::Named(o) => o.tparams.clone(),
        _ => unreachable!(),
    };
    // Attach instance metadata immediately so cycles break here.
    let targs_list = new_type_list(targs.clone()).expect("non-empty");
    if let TypeData::Named(n) = arena.get_mut(new_id) {
        n.inst = Some(Instance {
            orig,
            targs: targs_list,
        });
        // Pull tparams across so accessors work; same list as the origin.
        n.tparams = orig_tparams_list;
    }

    // Register in context BEFORE expansion so any recursive references
    // (e.g. `type T[P] struct { next *T[P] }`) short-circuit here.
    ctxt.update(orig, targs.clone(), new_id);

    if count_mismatch {
        let invalid = crate::basic::lookup_basic(arena, crate::basic::BasicKind::Invalid)
            .expect("universe must define BasicKind::Invalid");
        crate::named::set_underlying(arena, new_id, invalid);
        return new_id;
    }

    // Expand the underlying via substitution of orig's fromRHS.
    if let Some(rhs) = orig_from_rhs {
        expand_named(arena, oarena, ctxt, new_id, orig, rhs, orig_tparams, targs);
    }

    // Methods are NOT expanded here: an instance created during package-level
    // struct-field checking may precede its origin's method-signature
    // resolution, so an eager copy could capture an unresolved signature.
    // Method resolution is done lazily at consumption time — see
    // `Checker::method_sig_for_recv` (selection) and `missing_method`
    // (interface satisfaction), which substitute the instance's type arguments
    // into the origin method's signature after it is fully resolved.
    new_id
}

/// How often type arguments may get deeper from an instance to one it leads to
/// before the expansion can count as endless, however few type parameters there
/// are. Lower values work too; this many levels are then there for a consumer
/// that looks at an instance without expanding it.
const MIN_GROWTH: usize = 4;

/// How many instances one expansion makes. Valid programs stay below it by
/// far, except for permutations of many type parameters (7! is 5040).
const MAX_INSTANCES: usize = 10_000;

/// How many more instances an expansion makes once one of them is known not to
/// end. A few types that lead to each other can branch into [`MAX_INSTANCES`]
/// before each branch is found endless, for every declaration that starts an
/// expansion. What is left out is expanded when used ([`expand_unexpanded`]).
const MAX_ENDLESS: usize = 100;

/// An instance's expansion and the instances it leads to, breadth first.
#[derive(Debug, Default)]
pub(crate) struct Expansion {
    /// Every instance, in the order they were made; `next` is the first one
    /// whose underlying is not substituted yet.
    steps: Vec<Step>,
    next: usize,
    /// Indices into `steps` by origin and [`shape_hash`] of the arguments.
    by_shape: crate::hash::HashMap<(TypeId, u64), Vec<usize>>,
    /// The ids in `steps`.
    ids: crate::hash::HashSet<TypeId>,
    /// Memo for [`type_depth`].
    depths: crate::hash::HashMap<TypeId, usize>,
}

/// One instance of an [`Expansion`].
#[derive(Debug)]
struct Step {
    id: TypeId,
    orig: TypeId,
    rhs: TypeId,
    tparams: Vec<TypeId>,
    targs: Vec<TypeId>,
    /// The step whose right-hand side mentions this instance.
    parent: Option<usize>,
}

impl Expansion {
    fn push(&mut self, arena: &TypeArena, step: Step) {
        let key = (step.orig, shape_hash(arena, &step.targs));
        self.by_shape.entry(key).or_default().push(self.steps.len());
        self.ids.insert(step.id);
        self.steps.push(step);
    }

    /// The instance `orig[targs...]` if the expansion made it already from
    /// other copies of the same type arguments. go/types' `Context` compares
    /// the arguments by identity. guff's compares their ids, and substitution
    /// makes a new `func(int) error` each time, so without this
    /// `type N[K, V any] struct{ n *N[K, func(K) error] }` never ends.
    fn find(
        &self,
        arena: &TypeArena,
        oarena: &ObjectArena,
        orig: TypeId,
        targs: &[TypeId],
    ) -> Option<TypeId> {
        let made = self.by_shape.get(&(orig, shape_hash(arena, targs)))?;
        made.iter()
            .map(|&i| &self.steps[i])
            .find(|s| same_shapes(arena, oarena, &s.targs, targs))
            .map(|s| s.id)
    }

    /// Reports whether step `i` is part of an endless expansion: the instances
    /// of its origin that led to it have type arguments of more and more depths
    /// below its own (`U[int]`, `U[U[int]]`, `U[U[U[int]]]`, …).
    ///
    /// There are finitely many types of a given depth, and equal ones are
    /// shared ([`Expansion::find`]), so an endless expansion gets deeper and
    /// deeper. One that ends can get deeper as well, but only while no type
    /// parameter flows back into itself: `type S[A, B, C any] []S[[]B, []C,
    /// int]` does so 3 times, and no chain more often than its origins have
    /// type parameters.
    fn is_endless(&mut self, arena: &TypeArena, oarena: &ObjectArena, i: usize) -> bool {
        let orig = self.steps[i].orig;
        let mut same = Vec::new();
        let mut at = self.steps[i].parent;
        while let Some(p) = at {
            if self.steps[p].orig == orig {
                same.push(p);
            }
            at = self.steps[p].parent;
        }
        if same.len() < MIN_GROWTH {
            return false;
        }
        let depth = args_depth(arena, oarena, &mut self.depths, &self.steps[i].targs);
        let mut below = crate::hash::HashSet::default();
        for p in same {
            let d = args_depth(arena, oarena, &mut self.depths, &self.steps[p].targs);
            if d < depth {
                below.insert(d);
            }
        }
        if below.len() < MIN_GROWTH {
            return false;
        }
        let mut origins = crate::hash::HashMap::default();
        let mut at = Some(i);
        while let Some(p) = at {
            origins.insert(self.steps[p].orig, self.steps[p].tparams.len());
            at = self.steps[p].parent;
        }
        below.len() > origins.values().sum()
    }
}

/// Give instance `id` (`orig[targs...]`) its underlying: `rhs`, `orig`'s
/// right-hand side, with `targs` substituted for `tparams`. Equivalent to
/// `Named.expandRHS`.
///
/// The right-hand side may mention further instances. They are expanded too,
/// but not from within the substitution that makes them: 7 type parameters
/// permuted by a recursive type are 5040 instances, too many to nest. The
/// outermost call works them off in turn.
///
/// go/types expands on demand, so it does not mind an instance that leads to
/// ever larger instances; `monomorph` reports the cycle. Here such an
/// expansion stops ([`Expansion::is_endless`]), and the instances it stops at
/// have no underlying and are noted in [`Context::unexpanded`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn expand_named(
    arena: &mut TypeArena,
    oarena: &mut ObjectArena,
    ctxt: &mut Context,
    id: TypeId,
    orig: TypeId,
    rhs: TypeId,
    tparams: Vec<TypeId>,
    targs: Vec<TypeId>,
) {
    let mut step = Step { id, orig, rhs, tparams, targs, parent: None };
    if let Some(e) = ctxt.expansion.as_mut() {
        step.parent = Some(e.next - 1);
        e.push(arena, step);
        return;
    }
    let mut e = Box::<Expansion>::default();
    e.push(arena, step);
    ctxt.expansion = Some(e);
    // Instances that share the underlying of another one (`type T[P any] U[P]`).
    let mut same_as: crate::hash::HashMap<TypeId, TypeId> = Default::default();
    let mut waiting: Vec<TypeId> = Vec::new();
    let mut limit = if ctxt.endless { MAX_ENDLESS } else { MAX_INSTANCES };
    while let Some(e) = ctxt.expansion.as_mut().filter(|e| e.next < e.steps.len()) {
        let i = e.next;
        e.next += 1;
        let id = e.steps[i].id;
        if i >= limit {
            ctxt.unexpanded.insert(id);
            continue;
        }
        if e.is_endless(arena, oarena, i) {
            ctxt.unexpanded.insert(id);
            ctxt.endless = true;
            limit = limit.min(i + MAX_ENDLESS);
            continue;
        }
        let step = &e.steps[i];
        let smap = make_subst_map(&step.tparams, &step.targs);
        let rhs = step.rhs;
        let new_rhs = subst(arena, oarena, &smap, Some(id), ctxt, rhs);
        if !matches!(arena.get(new_rhs), TypeData::Named(_)) {
            crate::named::set_underlying(arena, id, new_rhs);
        } else if let Some(u) = crate::named::settled_underlying(arena, new_rhs) {
            crate::named::set_underlying(arena, id, u);
        } else {
            // `T[int]` of `type T[P any] U[P]` has the underlying of `U[int]`,
            // once that is expanded. Until then it has none.
            same_as.insert(id, new_rhs);
            waiting.push(id);
            let made_before = ctxt.expansion.as_ref().is_some_and(|e| !e.ids.contains(&new_rhs));
            // `id` itself is wanted, so what it stands for is as well.
            if made_before && (i == 0 || !ctxt.unexpanded.contains(&new_rhs)) {
                ctxt.unexpanded.remove(&new_rhs);
                expand_late(arena, oarena, ctxt, new_rhs);
            }
        }
    }
    for id in waiting {
        let mut at = id;
        let mut settled = false;
        // At most once around, should the types go in a circle.
        for _ in 0..=same_as.len() {
            let Some(&next) = same_as.get(&at) else { break };
            at = next;
            if let Some(u) = crate::named::settled_underlying(arena, at) {
                crate::named::set_underlying(arena, id, u);
                settled = true;
                break;
            }
        }
        if !settled && ctxt.unexpanded.contains(&at) {
            ctxt.unexpanded.insert(id);
        }
    }
    ctxt.expansion = None;
}

/// Expand `id` if it was left out by [`expand_named`]'s limit and no expansion
/// is in progress: it is now used directly, not just mentioned deep inside
/// another instance.
pub(crate) fn expand_unexpanded(
    arena: &mut TypeArena,
    oarena: &mut ObjectArena,
    ctxt: &mut Context,
    id: TypeId,
) {
    if ctxt.unexpanded.is_empty() || ctxt.expansion.is_some() || !ctxt.unexpanded.remove(&id) {
        return;
    }
    expand_late(arena, oarena, ctxt, id);
}

/// Expand instance `id`, which has no underlying yet, now that its origin has
/// one. Does nothing if that is not so.
pub(crate) fn expand_late(
    arena: &mut TypeArena,
    oarena: &mut ObjectArena,
    ctxt: &mut Context,
    id: TypeId,
) {
    let TypeData::Named(n) = arena.get(id) else {
        return;
    };
    let (Some(inst), None) = (n.instance(), n.underlying()) else {
        return;
    };
    let (orig, targs) = (inst.orig, inst.targs.list().to_vec());
    let TypeData::Named(o) = arena.get(orig) else {
        return;
    };
    let (Some(rhs), Some(tparams)) = (o.from_rhs(), o.type_params()) else {
        return;
    };
    let tparams = tparams.list().to_vec();
    expand_named(arena, oarena, ctxt, id, orig, rhs, tparams, targs);
}

/// The deepest nesting of the types `targs` are written with. An alias counts
/// what it stands for, not its own type arguments.
fn args_depth(
    arena: &TypeArena,
    oarena: &ObjectArena,
    memo: &mut crate::hash::HashMap<TypeId, usize>,
    targs: &[TypeId],
) -> usize {
    targs.iter().map(|&t| type_depth(arena, oarena, memo, t)).max().unwrap_or(0)
}

fn type_depth(
    arena: &TypeArena,
    oarena: &ObjectArena,
    memo: &mut crate::hash::HashMap<TypeId, usize>,
    typ: TypeId,
) -> usize {
    let typ = crate::alias::unalias_readonly(arena, typ);
    if let Some(&d) = memo.get(&typ) {
        return d;
    }
    // An interface can lead back to itself through a method of its own.
    memo.insert(typ, 0);
    let parts = type_parts(arena, oarena, typ);
    let d = 1 + args_depth(arena, oarena, memo, &parts);
    memo.insert(typ, d);
    d
}

/// The types that `typ`, which is not an alias, is directly written with:
/// elements, fields, parameters, type arguments, … but not the underlying of a
/// named type.
fn type_parts(arena: &TypeArena, oarena: &ObjectArena, typ: TypeId) -> Vec<TypeId> {
    match arena.get(typ) {
        TypeData::Basic(_) | TypeData::TypeParam(_) | TypeData::Alias(_) => Vec::new(),
        TypeData::Array(a) => vec![a.elem()],
        TypeData::Slice(s) => vec![s.elem()],
        TypeData::Pointer(p) => vec![p.elem()],
        TypeData::Chan(c) => vec![c.elem()],
        TypeData::Map(m) => vec![m.key(), m.elem()],
        TypeData::Tuple(t) => (0..t.len()).filter_map(|i| t.at(i).typ(oarena)).collect(),
        TypeData::Struct(s) => {
            (0..s.num_fields()).filter_map(|i| s.field(i).typ(oarena)).collect()
        }
        TypeData::Signature(s) => [s.params(), s.results()].into_iter().flatten().collect(),
        TypeData::Union(u) => (0..u.len()).map(|i| u.term(i).typ()).collect(),
        TypeData::Interface(i) => {
            let methods = i.methods.iter().filter_map(|m| m.typ(oarena));
            methods.chain(i.embeddeds.iter().copied()).collect()
        }
        TypeData::Named(n) => n.instance().map(|i| i.targs.list().to_vec()).unwrap_or_default(),
    }
}

/// A hash that is equal for types of the same shape ([`same_shapes`]). Looks
/// only a few levels deep.
fn shape_hash(arena: &TypeArena, targs: &[TypeId]) -> u64 {
    fn mix(h: u64, v: u64) -> u64 {
        (h.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95)
    }
    fn typ(arena: &TypeArena, t: TypeId, levels: u32) -> u64 {
        let t = crate::alias::unalias_readonly(arena, t);
        let kind = t.kind(arena) as u64;
        let Some(levels) = levels.checked_sub(1) else {
            return kind;
        };
        let one = |e: TypeId| typ(arena, e, levels);
        match arena.get(t) {
            TypeData::Basic(b) => mix(kind, b.kind() as u64),
            TypeData::TypeParam(_) => mix(kind, t.index() as u64),
            TypeData::Array(a) => mix(mix(kind, a.len() as u64), one(a.elem())),
            TypeData::Slice(s) => mix(kind, one(s.elem())),
            TypeData::Pointer(p) => mix(kind, one(p.elem())),
            TypeData::Chan(c) => mix(kind, one(c.elem())),
            TypeData::Map(m) => mix(mix(kind, one(m.key())), one(m.elem())),
            TypeData::Struct(s) => mix(kind, s.num_fields() as u64),
            TypeData::Named(n) => match n.instance() {
                Some(i) => i
                    .targs
                    .list()
                    .iter()
                    .fold(mix(kind, i.orig.index() as u64), |h, &a| mix(h, one(a))),
                None => mix(kind, t.index() as u64),
            },
            _ => kind,
        }
    }
    targs.iter().fold(0, |h, &t| mix(h, typ(arena, t, 4)))
}

/// Reports whether the types in `a` and `b` are pairwise the same type written
/// the same way, as copies made by substitution are. Stricter than identity
/// (fields, methods and terms must come in the same order), which needs more
/// than the two arenas.
fn same_shapes(arena: &TypeArena, oarena: &ObjectArena, a: &[TypeId], b: &[TypeId]) -> bool {
    let same_objs = |x: ObjectId, y: ObjectId| {
        x.name(oarena) == y.name(oarena) && x.pkg(oarena) == y.pkg(oarena)
    };
    let same = |x: TypeId, y: TypeId| {
        let x = crate::alias::unalias_readonly(arena, x);
        let y = crate::alias::unalias_readonly(arena, y);
        if x == y {
            return true;
        }
        let itself = match (arena.get(x), arena.get(y)) {
            (TypeData::Basic(p), TypeData::Basic(q)) => p.kind() == q.kind(),
            (TypeData::Array(p), TypeData::Array(q)) => p.len() == q.len(),
            (TypeData::Slice(_), TypeData::Slice(_))
            | (TypeData::Pointer(_), TypeData::Pointer(_))
            | (TypeData::Map(_), TypeData::Map(_))
            | (TypeData::Tuple(_), TypeData::Tuple(_)) => true,
            (TypeData::Chan(p), TypeData::Chan(q)) => p.dir() == q.dir(),
            (TypeData::Struct(p), TypeData::Struct(q)) => {
                p.num_fields() == q.num_fields()
                    && (0..p.num_fields()).all(|i| {
                        let embedded = |f: ObjectId| match oarena.get(f) {
                            ObjectData::Var(v) => v.embedded(),
                            _ => false,
                        };
                        same_objs(p.field(i), q.field(i))
                            && embedded(p.field(i)) == embedded(q.field(i))
                            && p.tag(i) == q.tag(i)
                    })
            }
            (TypeData::Signature(p), TypeData::Signature(q)) => {
                p.variadic() == q.variadic()
                    && p.tparams.is_none()
                    && q.tparams.is_none()
                    && p.params().is_some() == q.params().is_some()
                    && p.results().is_some() == q.results().is_some()
            }
            (TypeData::Union(p), TypeData::Union(q)) => {
                p.len() == q.len() && (0..p.len()).all(|i| p.term(i).tilde() == q.term(i).tilde())
            }
            (TypeData::Interface(p), TypeData::Interface(q)) => {
                p.methods.len() == q.methods.len()
                    && p.methods.iter().zip(&q.methods).all(|(&m, &n)| same_objs(m, n))
            }
            (TypeData::Named(p), TypeData::Named(q)) => match (p.instance(), q.instance()) {
                (Some(p), Some(q)) => p.orig == q.orig,
                _ => false,
            },
            _ => false,
        };
        itself && same_shapes(arena, oarena, &type_parts(arena, oarena, x), &type_parts(arena, oarena, y))
    };
    a.len() == b.len() && a.iter().zip(b).all(|(&x, &y)| same(x, y))
}

/// Construct a new Alias instance: `orig[targs...]`.
///
/// Equivalent to `(*Checker).newAliasInstance`.
pub fn new_alias_instance(
    arena: &mut TypeArena,
    oarena: &mut ObjectArena,
    ctxt: &mut Context,
    orig: TypeId,
    targs: Vec<TypeId>,
) -> TypeId {
    // Snapshot.
    let (orig_obj, orig_rhs, orig_tparams) = match arena.get(orig) {
        TypeData::Alias(a) => {
            let tparams_list: Vec<TypeId> = a
                .tparams
                .as_ref()
                .map(|l| l.list().to_vec())
                .unwrap_or_default();
            (a.obj(), a.rhs(), tparams_list)
        }
        _ => return orig,
    };
    if targs.len() != orig_tparams.len() {
        return orig; // mismatch — error reported elsewhere
    }

    // Substitute in the RHS.
    let new_rhs = match orig_rhs {
        Some(r) => {
            let smap = make_subst_map(&orig_tparams, &targs);
            Some(subst(arena, oarena, &smap, None, ctxt, r))
        }
        None => None,
    };

    // Create a fresh TypeName for the instance (sharing the origin's
    // name; the resulting instance still reports orig.obj as its
    // Origin().Obj() via the orig back-pointer).
    //
    // Go's `newAliasInstance` builds it as `NewTypeName(pos, orig.obj.pkg,
    // orig.obj.name, nil)`: the package and position come across too. Leaving
    // `pkg` unset makes the instance indistinguishable from a predeclared
    // type — `Object.Pkg() == nil` is exactly how callers spell "builtin", so
    // e.g. revive's `exportedType` waves through every instance of an
    // unexported generic alias.
    let name = orig_obj.name(oarena).to_string();
    let inst_typename = crate::object::type_name::new_type_name(oarena, name, None);
    if let Some(pkg) = orig_obj.pkg(oarena) {
        inst_typename.set_pkg(oarena, pkg);
    }
    inst_typename.set_pos(oarena, orig_obj.pos(oarena));
    let new_id = crate::alias::new_alias(arena, oarena, inst_typename, new_rhs);

    // Snapshot origin's tparams.
    let orig_tparams_list = match arena.get(orig) {
        TypeData::Alias(o) => o.tparams.clone(),
        _ => unreachable!(),
    };
    // Attach instance metadata.
    let targs_list = new_type_list(targs.clone()).expect("non-empty");
    if let TypeData::Alias(a) = arena.get_mut(new_id) {
        a.orig = Some(orig);
        a.targs = Some(targs_list);
        a.tparams = orig_tparams_list;
    }

    ctxt.update(orig, targs, new_id);
    new_id
}

/// Construct a new Signature instance: `orig[targs...]`.
///
/// Equivalent to `(*Checker).newSignatureInstance` (Go's actual path is
/// via `subst.go`'s direct return of a substituted `*Signature` with
/// `tparams=nil`).
pub fn new_signature_instance(
    arena: &mut TypeArena,
    oarena: &mut ObjectArena,
    ctxt: &mut Context,
    orig: TypeId,
    targs: Vec<TypeId>,
) -> TypeId {
    // Snapshot.
    let (recv, params, results, variadic, tparams) = match arena.get(orig) {
        TypeData::Signature(s) => {
            let tparams: Vec<TypeId> = s
                .tparams
                .as_ref()
                .map(|l| l.list().to_vec())
                .unwrap_or_default();
            (s.recv(), s.params(), s.results(), s.variadic(), tparams)
        }
        _ => return orig,
    };
    if targs.len() != tparams.len() {
        return orig; // mismatch — error reported elsewhere
    }

    let smap = make_subst_map(&tparams, &targs);
    let new_params = match params {
        Some(p) => Some(subst(arena, oarena, &smap, None, ctxt, p)),
        None => None,
    };
    let new_results = match results {
        Some(r) => Some(subst(arena, oarena, &smap, None, ctxt, r)),
        None => None,
    };
    // Instantiated signatures lose their type parameters (Go drops them).
    let new_id = crate::signature::new_signature_type(
        arena,
        recv,
        &[],
        &[],
        new_params,
        new_results,
        variadic,
    );
    ctxt.update(orig, targs, new_id);
    new_id
}
