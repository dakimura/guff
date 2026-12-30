//! Lock-path analysis for the `copylocks` pass.

use std::collections::{HashMap, HashSet};

use guff_analysis::Pass;
use guff_types::arena::{ObjectArena, ObjectData, PackageArena, TypeArena, TypeData, TypeId};
use guff_types::lookup::lookup_field_or_method;
use guff_types::predicates::is_type_param;
use guff_types::tuple::tuple_len;
use guff_types::typeset::typeparams_type_set_of;
use guff_types::typestring::type_string;
use guff_types::{
    as_named, concat, deref, func_has_ptr_recv, is_interface, named_lookup_method,
    unalias_readonly, LookupResult, ObjectId,
};

use crate::govet_util::ExprFormatter;

/// A path describing where a lock lives inside a type.
pub type LockPath = Vec<String>;

/// Per-package scratch + memo for lock-path queries.
///
/// `copylocks` calls [`LockChecker::lock_path`] at every assignment,
/// declaration, literal, return, call argument, parameter and range variable in
/// a package — thousands of sites in a large package. Each query recurses over a
/// type's fields, and every field previously re-cloned the *entire* type arena
/// (once per visited node) so `lookup_field_or_method` could intern method sets.
/// On big packages (e.g. Prometheus `tsdb`, ~40k LoC with large test files) that
/// made `copylocks` take tens of seconds and dominated the analyze phase.
///
/// `LockChecker` fixes this three ways:
/// * `is_lock_by_value` first tries a *read-only* method-set probe
///   ([`find_method_ro`]) against the shared package arena, so the common lock
///   shapes (named types like `sync.Mutex`, structs embedding them) never clone
///   the arena at all. With R24.3's shared export seed the type arena holds the
///   union of every root package's dependencies, so a single clone was ~1.6s and
///   many concurrent clones dominated peak memory on a full run.
/// * `scratch` clones the type arena *once per package* (lazily) only as a
///   fallback for the rare shapes the read-only probe can't resolve (embedded
///   interfaces, generic instances, constraints with a struct term),
///   reusing that single mutable copy.
/// * `memo` caches each type's resolved lock path, so shared types across the
///   thousands of call sites are computed only once.
#[derive(Default)]
pub struct LockChecker {
    /// One mutable clone of the package type arena, created on first fallback.
    scratch: Option<TypeArena>,
    /// Memoized lock paths keyed by type id.
    memo: HashMap<TypeId, Option<LockPath>>,
    /// Renders the expressions the messages name.
    pub(crate) fmt: ExprFormatter,
}

/// State of one top-level query: upstream's `seen` map, which starts empty at
/// every report site and never forgets a type.
#[derive(Default)]
struct Query {
    seen: HashSet<TypeId>,
    /// A type was skipped because it was in `seen` with no memoized answer, so
    /// the answers being computed around it depend on where the query started.
    cut: bool,
}

impl LockChecker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Upstream `lockPath(pkg, typ, nil)`.
    pub fn lock_path(&mut self, pass: &Pass<'_>, typ: TypeId) -> Option<LockPath> {
        self.lock_path_seen(pass, typ, &mut Query::default())
    }

    fn lock_path_seen(
        &mut self,
        pass: &Pass<'_>,
        typ: TypeId,
        q: &mut Query,
    ) -> Option<LockPath> {
        if let Some(cached) = self.memo.get(&typ) {
            return cached.clone();
        }
        if !q.seen.insert(typ) {
            q.cut = true;
            return None;
        }
        let outer_cut = std::mem::take(&mut q.cut);
        let result = self.lock_path_uncached(pass, typ, q);
        if !q.cut {
            self.memo.insert(typ, result.clone());
        }
        q.cut |= outer_cut;
        result
    }

    fn lock_path_uncached(
        &mut self,
        pass: &Pass<'_>,
        typ: TypeId,
        q: &mut Query,
    ) -> Option<LockPath> {
        let artifacts = pass.pkg().type_artifacts.as_ref()?;
        let types = &artifacts.types;
        let objects = &artifacts.objects;
        let packages = &artifacts.packages;
        let name = |t: TypeId| type_string(types, objects, packages, t, None);

        if is_type_param(types, typ) {
            for (tilde, term) in self.lockable_terms(pass, typ) {
                if let Some(mut sub) = self.lock_path_seen(pass, term, q) {
                    if tilde {
                        // `subpath[len(subpath)-1]`: the outermost type.
                        if let Some(outermost) = sub.last_mut() {
                            outermost.insert(0, '~');
                        }
                    }
                    sub.push(name(typ));
                    return Some(sub);
                }
            }
            return None;
        }

        // Upstream replaces `typ` itself, so the path names the element type
        // and not the array. An instance of an invalid `type G[P any] [2]G[P]`
        // is an array of itself; upstream never sees one.
        let mut typ = typ;
        let mut peeled = Vec::new();
        while let TypeData::Array(a) = types.get(typ.underlying(types)) {
            if peeled.contains(&typ) {
                return None;
            }
            peeled.push(typ);
            typ = a.elem();
        }

        let u = typ.underlying(types);
        let members: Vec<TypeId> = match types.get(u) {
            // The value of a comma-ok expression: `(T, bool)`.
            TypeData::Tuple(t) => (0..t.len()).filter_map(|i| t.at(i).typ(objects)).collect(),
            TypeData::Struct(s) => {
                if self.is_lock_by_value(pass, typ)
                    || is_named_type(types, objects, packages, typ, "sync", "noCopy")
                {
                    return Some(vec![name(typ)]);
                }
                (0..s.num_fields()).filter_map(|i| s.field(i).typ(objects)).collect()
            }
            _ => return None,
        };
        for m in members {
            if let Some(mut sub) = self.lock_path_seen(pass, m, q) {
                sub.push(name(typ));
                return Some(sub);
            }
        }
        None
    }

    /// `typeparams.TypeSetOf(tpar).Terms()`, or nothing when no term could hold
    /// a lock — the usual constraints (`any`, `comparable`, `cmp.Ordered`) are
    /// settled without the mutable arena the term algebra needs.
    fn lockable_terms(&mut self, pass: &Pass<'_>, tpar: TypeId) -> Vec<(bool, TypeId)> {
        let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
            return Vec::new();
        };
        let types = &artifacts.types;
        let TypeData::TypeParam(tp) = types.get(unalias_readonly(types, tpar)) else {
            return Vec::new();
        };
        let Some(bound) = tp.constraint() else {
            return Vec::new();
        };
        if !mentions_aggregate(types, bound, &mut HashSet::new()) {
            return Vec::new();
        }
        let scratch = self
            .scratch
            .get_or_insert_with(|| artifacts.types.clone());
        typeparams_type_set_of(scratch, &artifacts.objects, &artifacts.packages, tpar)
            .unwrap_or_default()
    }

    /// `types.Implements(*T, Locker) && !types.Implements(T, Locker)` for a
    /// `typ` whose underlying type is a struct — the lock methods take a
    /// pointer receiver, so copying the value is a bug.
    ///
    /// Addressable method set of `T` == method set of `*T` (value + pointer
    /// receivers); non-addressable == value receivers only. This reproduces
    /// `new_pointer` + double lookup without materializing `*T`.
    fn is_lock_by_value(&mut self, pass: &Pass<'_>, typ: TypeId) -> bool {
        let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
            return false;
        };
        let types = &artifacts.types;
        let objects = &artifacts.objects;
        let packages = &artifacts.packages;
        // Read-only fast path: no arena clone. `find_method_ro` returns `None`
        // only for shapes it can't resolve read-only (embedded interfaces,
        // generic instances), where we fall back to the cloned mutable lookup.
        let ro = |addressable| {
            is_locker(types, objects, |name| {
                find_method_ro(types, objects, packages, typ, addressable, name)
            })
        };
        if let (Some(addr), Some(val)) = (ro(true), ro(false)) {
            return addr && !val;
        }

        let scratch = self
            .scratch
            .get_or_insert_with(|| artifacts.types.clone());
        let mut full = |addressable| {
            is_locker(types, objects, |name| {
                Some(lookup_field_or_method(
                    scratch, objects, packages, typ, addressable, None, name,
                ))
            })
        };
        full(true) == Some(true) && full(false) == Some(false)
    }
}

/// Does the method set behind `lookup` implement `sync.Locker`, i.e. are both
/// `Lock` and `Unlock` methods of type `func()`? `None` when `lookup` cannot
/// tell.
fn is_locker(
    types: &TypeArena,
    objects: &ObjectArena,
    mut lookup: impl FnMut(&str) -> Option<LookupResult>,
) -> Option<bool> {
    for name in ["Lock", "Unlock"] {
        if !lookup(name)?
            .found()
            .is_some_and(|(obj, ..)| is_nullary_method(types, objects, obj))
        {
            return Some(false);
        }
    }
    Some(true)
}

/// Is `obj` a method (not a field) of type `func()`?
fn is_nullary_method(types: &TypeArena, objects: &ObjectArena, obj: ObjectId) -> bool {
    if !matches!(objects.get(obj), ObjectData::Func(_)) {
        return false;
    }
    let Some(TypeData::Signature(sig)) = obj.typ(objects).map(|t| types.get(t)) else {
        return false;
    };
    tuple_len(types, sig.params()) == 0
        && tuple_len(types, sig.results()) == 0
        && sig.type_params().map_or(true, |tps| tps.is_empty())
}

/// Can a term of the constraint `t` be a struct or an array of structs? Every
/// term of a type set is one of the terms spelled in it, so `false` rules out a
/// lock.
fn mentions_aggregate(types: &TypeArena, t: TypeId, seen: &mut HashSet<TypeId>) -> bool {
    let u = t.underlying(types);
    if !seen.insert(u) {
        return false;
    }
    match types.get(u) {
        TypeData::Struct(_) => true,
        TypeData::Array(a) => mentions_aggregate(types, a.elem(), seen),
        TypeData::Interface(i) => {
            (0..i.num_embeddeds()).any(|k| mentions_aggregate(types, i.embedded_type(k), seen))
        }
        TypeData::Union(un) => {
            (0..un.len()).any(|k| mentions_aggregate(types, un.term(k).typ(), seen))
        }
        _ => false,
    }
}

/// One BFS frontier entry, mirroring `lookup::EmbeddedType`.
struct EmbeddedRo {
    typ: TypeId,
    index: Vec<i32>,
    indirect: bool,
    multiples: bool,
}

/// Read-only port of `lookup_field_or_method` restricted to what `copylocks`
/// needs: find a field or method named `name` on `typ`'s method set. Returns
/// `Some(result)` when it can decide by structural reads alone, or `None` when
/// it hits a shape whose resolution needs the mutable arena — an embedded
/// interface (its method set requires computing a type set) or a generic
/// instance (dedup across the BFS frontier uses `identical`). Callers fall back
/// to the cloned mutable [`lookup_field_or_method`] for those.
///
/// The frontier dedup ([`consolidate_ro`]) compares unaliased `TypeId`s, not
/// `identical`; the two differ only for siblings embedded through aliases of
/// distinct but structurally identical type literals.
fn find_method_ro(
    type_arena: &TypeArena,
    object_arena: &ObjectArena,
    package_arena: &PackageArena,
    t: TypeId,
    addressable: bool,
    name: &str,
) -> Option<LookupResult> {
    // Named pointer type (`type T *X`): methods of `*X` aren't visible here.
    // This is subtle enough that we defer to the mutable lookup.
    if as_named(type_arena, t).is_some() {
        let u = t.underlying(type_arena);
        if matches!(type_arena.get(u), TypeData::Pointer(_)) {
            return None;
        }
    }

    // Dereference once if `t` is a `*Pointer` (not a named pointer).
    let (typ0, is_ptr0) = deref(type_arena, t);
    if is_ptr0 && is_interface(type_arena, typ0) {
        return Some(LookupResult::NotFound);
    }

    let mut current = vec![EmbeddedRo {
        typ: typ0,
        index: Vec::new(),
        indirect: is_ptr0,
        multiples: false,
    }];
    let mut seen: HashSet<TypeId> = HashSet::new();

    let mut found_obj = None;
    let mut found_index: Vec<i32> = Vec::new();
    let mut found_indirect = false;

    while !current.is_empty() {
        let mut next: Vec<EmbeddedRo> = Vec::new();

        for e in &current {
            let typ = e.typ;

            // Named-type methods first.
            if let Some(named_id) = as_named(type_arena, typ) {
                if let TypeData::Named(n) = type_arena.get(named_id) {
                    if n.instance().is_some() {
                        return None; // generic instance: needs `identical` dedup
                    }
                }
                if !seen.insert(named_id) {
                    continue;
                }
                if let Some((i, m)) = named_lookup_method(
                    type_arena,
                    object_arena,
                    package_arena,
                    named_id,
                    None,
                    name,
                    false,
                ) {
                    let idx = concat(&e.index, i as i32);
                    if found_obj.is_some() || e.multiples {
                        return Some(LookupResult::Ambiguous { index: idx });
                    }
                    found_obj = Some(m);
                    found_index = idx;
                    found_indirect = e.indirect;
                    continue;
                }
            }

            // Underlying: struct fields (recurse) or interface (bail).
            let u = typ.underlying(type_arena);
            let fields: Vec<guff_types::ObjectId> = match type_arena.get(u) {
                TypeData::Struct(s) => {
                    let n = s.num_fields();
                    (0..n).map(|i| s.field(i)).collect()
                }
                TypeData::Interface(_) => return None,
                _ => continue,
            };
            for (i, f) in fields.into_iter().enumerate() {
                if f.same_id(object_arena, package_arena, None, name, false) {
                    let idx = concat(&e.index, i as i32);
                    if found_obj.is_some() || e.multiples {
                        return Some(LookupResult::Ambiguous { index: idx });
                    }
                    found_obj = Some(f);
                    found_index = idx;
                    found_indirect = e.indirect;
                    continue;
                }
                if found_obj.is_none() {
                    let embedded = matches!(
                        object_arena.get(f),
                        ObjectData::Var(v) if v.embedded()
                    );
                    if embedded {
                        let ftyp = match object_arena.get(f) {
                            ObjectData::Var(v) => v.typ(),
                            _ => unreachable!("embedded field is a Var"),
                        };
                        let (etyp, eis_ptr) = deref(type_arena, ftyp);
                        next.push(EmbeddedRo {
                            typ: etyp,
                            index: concat(&e.index, i as i32),
                            indirect: e.indirect || eis_ptr,
                            multiples: e.multiples,
                        });
                    }
                }
            }
        }

        if let Some(obj) = found_obj {
            if let ObjectData::Func(_) = object_arena.get(obj) {
                if func_has_ptr_recv(type_arena, object_arena, obj)
                    && !found_indirect
                    && !addressable
                {
                    return Some(LookupResult::PtrRecvRequired);
                }
            }
            return Some(LookupResult::Found {
                obj,
                index: found_index,
                indirect: found_indirect,
            });
        }

        current = consolidate_ro(type_arena, next);
    }

    Some(LookupResult::NotFound)
}

/// Deduplicate a BFS frontier by unaliased `TypeId`, marking `multiples` on collisions —
/// the read-only analog of `lookup::consolidate_multiples` without `identical`.
fn consolidate_ro(types: &TypeArena, list: Vec<EmbeddedRo>) -> Vec<EmbeddedRo> {
    if list.len() <= 1 {
        return list;
    }
    let mut out: Vec<EmbeddedRo> = Vec::with_capacity(list.len());
    for e in list {
        let typ = unalias_readonly(types, e.typ);
        if let Some(j) = out
            .iter()
            .position(|x| unalias_readonly(types, x.typ) == typ)
        {
            out[j].multiples = true;
        } else {
            out.push(e);
        }
    }
    out
}

pub fn lock_path_display(path: &LockPath) -> String {
    path.iter()
        .rev()
        .cloned()
        .collect::<Vec<_>>()
        .join(" contains ")
}

/// `typesinternal.IsTypeNamed`.
fn is_named_type(
    types: &TypeArena,
    objects: &ObjectArena,
    packages: &PackageArena,
    typ: TypeId,
    pkg: &str,
    name: &str,
) -> bool {
    let TypeData::Named(n) = types.get(unalias_readonly(types, typ)) else {
        return false;
    };
    let obj = n.obj();
    let Some(pid) = obj.pkg(objects) else {
        return false;
    };
    packages.get(pid).path() == pkg && obj.name(objects) == name
}
