//! Arena-based storage for Go types and objects.
//!
//! Types and objects form a cyclic, mutable graph in `go/types` — Named's
//! underlying may be a Struct whose fields are Vars whose `typ` may point back
//! to that Named. We model this with two arenas (`TypeArena`, `ObjectArena`)
//! and `TypeId` / `ObjectId` indices in place of Go's `*T` pointers.
//!
//! - `TypeId` and `ObjectId` use `NonZeroU32` so `Option<TypeId>` stays 4
//!   bytes (matching the size of a bare ID and avoiding tag overhead).
//! - IDs are 1-indexed internally; index 0 is reserved as the niche.

use std::num::NonZeroU32;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::alias::Alias;
use crate::array::Array;
use crate::basic::Basic;
use crate::chan::{Chan, ChanDir};
use crate::hash::HashMap;
use crate::interface::Interface;
use crate::map::Map;
use crate::named::Named;
use crate::object::builtin::Builtin;
use crate::object::const_::Const;
use crate::object::func::Func;
use crate::object::nil_::Nil;
use crate::object::pkgname::PkgName;
use crate::object::type_name::TypeName;
use crate::object::var::Var;
use crate::package::Package;
use crate::pointer::Pointer;
use crate::r#struct::Struct;
use crate::scope::Scope;
use crate::signature::Signature;
use crate::slice::Slice;
use crate::tuple::Tuple;
use crate::typeparam::TypeParam;
use crate::union::Union;

/// Handle to a type stored in a [`TypeArena`].
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TypeId(NonZeroU32);

impl TypeId {
    /// Construct a `TypeId` from a 1-based arena index. Crate-internal helper
    /// for the few places that iterate an arena by position (e.g.
    /// [`crate::basic::lookup_basic`]).
    ///
    /// # Panics
    /// Panics if `index` is 0.
    pub(crate) fn from_index(index: usize) -> Self {
        TypeId(NonZeroU32::new(index as u32).expect("arena index never 0"))
    }

    /// The 1-based arena index.
    pub(crate) fn index(self) -> usize {
        self.0.get() as usize
    }

    /// Relocate an id when merging a worker overlay into a shared base (R25).
    /// Ids `<= base_len` point into the shared frozen base and are unchanged;
    /// worker-local ids (into the overlay) shift by `delta` elements.
    #[inline]
    pub(crate) fn remapped(self, base_len: u32, delta: u32) -> Self {
        if self.0.get() <= base_len {
            self
        } else {
            TypeId(NonZeroU32::new(self.0.get() + delta).expect("remap never 0"))
        }
    }
}

/// Handle to an object stored in an [`ObjectArena`].
#[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ObjectId(NonZeroU32);

impl ObjectId {
    /// See [`TypeId::remapped`].
    #[inline]
    pub(crate) fn remapped(self, base_len: u32, delta: u32) -> Self {
        if self.0.get() <= base_len {
            self
        } else {
            ObjectId(NonZeroU32::new(self.0.get() + delta).expect("remap never 0"))
        }
    }
}

/// Handle to a [`Scope`] stored in a [`ScopeArena`].
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ScopeId(NonZeroU32);

impl ScopeId {
    /// See [`TypeId::remapped`].
    #[inline]
    pub(crate) fn remapped(self, base_len: u32, delta: u32) -> Self {
        if self.0.get() <= base_len {
            self
        } else {
            ScopeId(NonZeroU32::new(self.0.get() + delta).expect("remap never 0"))
        }
    }
}

/// Handle to a [`Package`] stored in a [`PackageArena`].
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PackageId(NonZeroU32);

impl PackageId {
    /// See [`TypeId::remapped`].
    #[inline]
    pub(crate) fn remapped(self, base_len: u32, delta: u32) -> Self {
        if self.0.get() <= base_len {
            self
        } else {
            PackageId(NonZeroU32::new(self.0.get() + delta).expect("remap never 0"))
        }
    }
}

/// Storage for all Go types in a type-checking session. Types reference each
/// other by [`TypeId`]; the arena owns the underlying data.
///
/// Mutation is performed via [`TypeArena::get_mut`]. Concurrent access is not
/// supported (matching `go/types`' single-threaded `Checker`).
///
/// Structural types (Pointer / Slice / Array / Map / Chan / Signature) are
/// hash-consed via [`InternKey`] so identical shapes reuse one [`TypeId`]
/// (B-5). Named / Interface / etc. are never interned.
#[derive(Debug, Default, Clone)]
pub struct TypeArena {
    types: Layered<TypeData, true>,
    /// Intern table for the frozen base (shared across [`TypeArena::shared_clone`]).
    intern_base: Arc<HashMap<InternKey, TypeId>>,
    /// Intern table for types appended after the last freeze / shared_clone.
    ///
    /// `Arc` for the same reason as [`Layered::overlay`] — see V1-1 there. A
    /// scratch clone that asks a question without interning never touches it.
    intern_overlay: Arc<HashMap<InternKey, TypeId>>,
    /// The base elements that were instances without an underlying when they
    /// entered the base, in id order. A superset of those that still are: a
    /// private patch may have filled one in, and nothing takes an underlying
    /// away again. Read through [`TypeArena::instances_without_underlying`].
    base_open_instances: Arc<Vec<TypeId>>,
}

/// Is `t` an instance whose underlying was not filled in?
fn is_open_instance(t: &TypeData) -> bool {
    matches!(t, TypeData::Named(n) if n.underlying().is_none() && n.is_instance())
}

/// Storage for all Go objects (variables, functions, type names, etc.).
#[derive(Debug, Default, Clone)]
pub struct ObjectArena {
    objects: Layered<ObjectData>,
}

/// Storage for all [`Scope`]s in a type-checking session.
#[derive(Debug, Default, Clone)]
pub struct ScopeArena {
    scopes: Layered<Scope>,
}

/// Storage for all [`Package`]s in a type-checking session.
#[derive(Debug, Default, Clone)]
pub struct PackageArena {
    packages: Layered<Package>,
}

/// A copy-on-write, append-friendly backing store shared across arena clones.
///
/// The `base` prefix is an `Arc`-shared, effectively read-only run of elements;
/// `overlay` holds elements appended after the base was frozen. Element ids are
/// stable positions into `base` then `overlay`, so existing ids keep working as
/// the overlay grows.
///
/// **Both layers are `Arc`, so cloning is two refcount bumps regardless of size**
/// (PERF_TASKS_V3 V1-1). The overlay used to be an owned `Vec`, which made
/// `TypeArena::clone` deep-copy every type the package had allocated. That
/// mattered because `identical` / `implements` / `lookup_field_or_method` take
/// `&mut TypeArena` (interning can append), so ~30 check sites clone the arena
/// *per call* just to ask a question:
///
/// ```ignore
/// let mut types = artifacts.types.clone();   // was: whole overlay, per call
/// identical(&mut types, &artifacts.objects, &artifacts.packages, a, b)
/// ```
///
/// On prometheus `./...` that put `TypeArena::clone` at 1.36s of self CPU (6.8%
/// of the run), before counting the `memmove`, the allocator traffic and the
/// `Vec<TypeData>` drop it dragged behind it. With a shared overlay the clone is
/// free and the copy happens only if the callee actually appends — which is the
/// rare case, and costs exactly what the unconditional clone used to.
///
/// Mutating an element of a shared base promotes the whole base to a private
/// copy (`Arc::make_mut`) — unless `PATCH`, where it copies that one element
/// into `patch`, which shadows the base from then on (PERF_TASKS_V9 §V9-3).
///
/// The type arena is `PATCH`. "Rare" was true of its base writes but did not
/// make them free: on prometheus `./...` five root packages each wrote one or
/// two seed types — the lazily cached type set of a seed interface, the lazy
/// method expansion of a seed instance (`expand_instance_methods`) — and each
/// write copied all 751k seed types, `Box<Named>` / `Box<Interface>` payloads
/// included: 6 bases and 4.5M type slots where one base and 0.75M do, peak RSS
/// about 300 MiB.
///
/// The other arenas are not `PATCH`, so their `get` compiles to exactly what
/// it was. Do not make them `PATCH` without measuring: `get` is inlined at
/// every arena read, and each shape of the patch test tried there moved
/// prometheus by +1% to +3% instructions retired.
#[derive(Debug, Clone)]
struct Layered<T, const PATCH: bool = false> {
    base: Arc<Vec<T>>,
    overlay: Arc<Vec<T>>,
    /// Private replacements for elements of a shared `base`, by base index.
    /// Always `None` unless `PATCH`.
    patch: Option<Arc<Patch<T>>>,
}

/// The shadowing elements of a [`Layered`] whose base is shared.
///
/// `bits` has one bit per base index and is checked before `map`: an arena
/// that patched anything reads every base element through here (about 15M
/// reads on prometheus `./...`), so the common miss is a bit test rather than
/// a hash probe. The base cannot grow while a patch exists
/// ([`Layered::freeze`] and [`Layered::extend_base`] fold it first), so the
/// bitmap never needs resizing.
#[derive(Debug, Clone)]
struct Patch<T> {
    bits: Vec<u64>,
    map: HashMap<usize, T>,
}

impl<T> Patch<T> {
    fn new(base_len: usize) -> Self {
        Self {
            bits: vec![0; base_len.div_ceil(64)],
            map: HashMap::default(),
        }
    }

    #[inline]
    fn has(&self, idx: usize) -> bool {
        (self.bits[idx / 64] >> (idx % 64)) & 1 != 0
    }

    #[inline]
    fn get(&self, idx: usize) -> Option<&T> {
        if self.has(idx) {
            self.map.get(&idx)
        } else {
            None
        }
    }

    fn insert(&mut self, idx: usize, v: T) -> &mut T {
        self.bits[idx / 64] |= 1 << (idx % 64);
        self.map.entry(idx).or_insert(v)
    }
}

impl<T, const PATCH: bool> Default for Layered<T, PATCH> {
    fn default() -> Self {
        Self {
            base: Arc::new(Vec::new()),
            overlay: Arc::new(Vec::new()),
            patch: None,
        }
    }
}

impl<T: Clone, const PATCH: bool> Layered<T, PATCH> {
    #[inline]
    fn len(&self) -> usize {
        self.base.len() + self.overlay.len()
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.base.is_empty() && self.overlay.is_empty()
    }

    #[inline]
    fn get(&self, idx: usize) -> &T {
        let b = self.base.len();
        if idx < b {
            if PATCH && self.patch.is_some() {
                return self.get_patched(idx);
            }
            &self.base[idx]
        } else {
            &self.overlay[idx - b]
        }
    }

    /// `get` for a base index once a patch exists. Out of line: `get` is
    /// inlined at every arena read, and only the few arenas that patched
    /// anything come here.
    #[cold]
    #[inline(never)]
    fn get_patched(&self, idx: usize) -> &T {
        match self.patch.as_ref().and_then(|p| p.get(idx)) {
            Some(v) => v,
            None => &self.base[idx],
        }
    }

    #[inline]
    fn get_mut(&mut self, idx: usize) -> &mut T {
        let b = self.base.len();
        if idx < b {
            if !PATCH {
                // Copy-on-write of the whole base: promote it to a private copy.
                // One-shot per arena (later writes reuse the owned copy).
                return &mut Arc::make_mut(&mut self.base)[idx];
            }
            // An element already patched stays patched: it shadows the base,
            // so writing the base underneath it would be lost.
            if self.patch.as_ref().is_some_and(|p| p.has(idx)) {
                let patch = Arc::make_mut(self.patch.as_mut().expect("checked above"));
                return patch.map.get_mut(&idx).expect("bit set iff mapped");
            }
            // Sole owner of the base: write it in place, as before.
            if Arc::get_mut(&mut self.base).is_some() {
                return &mut Arc::get_mut(&mut self.base).expect("checked above")[idx];
            }
            // Shared base: copy-on-write this one element, not the whole base.
            let v = self.base[idx].clone();
            let patch = Arc::make_mut(self.patch.get_or_insert_with(|| Arc::new(Patch::new(b))));
            patch.insert(idx, v)
        } else {
            &mut Arc::make_mut(&mut self.overlay)[idx - b]
        }
    }

    /// Append `data`, returning its 0-based index. Appends always land in the
    /// overlay, so they never disturb the shared base.
    ///
    /// `Arc::make_mut` is a uniqueness check, not a copy, on the type-checking
    /// path: the checker owns its overlay alone while it builds a package. It
    /// only copies when a *scratch* clone appends — exactly the case the old
    /// unconditional deep clone paid for every time.
    #[inline]
    fn push(&mut self, data: T) -> usize {
        let idx = self.len();
        Arc::make_mut(&mut self.overlay).push(data);
        idx
    }

    /// Fold the overlay into the base so the whole store can subsequently be
    /// shared read-only via [`Layered::shared_clone`].
    fn freeze(&mut self) {
        if !self.overlay.is_empty() || self.patch.is_some() {
            self.fold_patch();
            let base = Arc::make_mut(&mut self.base);
            base.append(Arc::make_mut(&mut self.overlay));
        }
    }

    /// Write `patch` back into the base (copying the base if it is shared —
    /// the one copy `get_mut` deferred) and drop it.
    fn fold_patch(&mut self) {
        if let Some(patch) = self.patch.take() {
            let base = Arc::make_mut(&mut self.base);
            let patch = Arc::try_unwrap(patch).unwrap_or_else(|shared| (*shared).clone());
            for (idx, v) in patch.map {
                base[idx] = v;
            }
        }
    }

    /// Number of elements appended after the base was shared (the worker's own
    /// contribution). Used to size the per-worker relocation delta (R25).
    #[inline]
    fn overlay_len(&self) -> usize {
        self.overlay.len()
    }

    /// Consume the store and return only the overlay, dropping the (possibly
    /// copy-on-write-diverged) base. Used to extract a finished worker's own
    /// allocations for merging into a shared seed (R25); the base is the shared
    /// frozen seed the worker was cloned from and is discarded.
    fn into_overlay(self) -> Vec<T> {
        // Uniquely owned on this path (the worker is finished and its scratch
        // clones are gone), so this unwraps without copying.
        Arc::try_unwrap(self.overlay).unwrap_or_else(|shared| (*shared).clone())
    }

    /// Append already-relocated elements directly into the base. The caller must
    /// hold the only reference to the base (all worker clones dropped) so
    /// `Arc::make_mut` mutates in place. Keeps the overlay empty so the store
    /// stays shareable via [`Layered::shared_clone`] (R25).
    fn extend_base(&mut self, items: Vec<T>) {
        debug_assert!(
            self.overlay.is_empty(),
            "extend_base requires a frozen store (empty overlay)"
        );
        self.fold_patch();
        let base = Arc::make_mut(&mut self.base);
        base.extend(items);
    }

    /// Share the (frozen) base with a fresh empty overlay — an `Arc` refcount
    /// bump, no element copies. Requires [`Layered::freeze`] to have run.
    fn shared_clone(&self) -> Self {
        debug_assert!(
            self.overlay.is_empty(),
            "shared_clone requires a frozen arena (empty overlay)"
        );
        Self {
            base: Arc::clone(&self.base),
            overlay: Arc::new(Vec::new()),
            patch: self.patch.clone(),
        }
    }

    /// Borrow the shared base and the overlay (RSS attribution, C-8).
    ///
    /// The overlay is `Arc`-shared since V1-1, so a scratch clone that never
    /// appended charges its (shared) overlay again here. That over-counts only
    /// under `GUFF_DEBUG_RSS`, and only while a scratch clone is alive.
    pub(crate) fn parts(&self) -> (&Arc<Vec<T>>, &Vec<T>) {
        (&self.base, &self.overlay)
    }

    /// Number of base elements shadowed by a private copy (RSS attribution).
    pub(crate) fn patch_len(&self) -> usize {
        self.patch.as_ref().map_or(0, |p| p.map.len())
    }

    /// Add this store's shape to `out` (RSS attribution, PERF_TASKS_V9 §V9-3).
    /// Call before the base pointer is inserted into `seen`: a base already in
    /// `seen` was counted by an earlier clone that shares it.
    pub(crate) fn note_layout(
        &self,
        seen: &crate::hash::HashSet<usize>,
        overlay_only: bool,
        out: &mut crate::retained::SlotLayout,
    ) {
        out.overlay_len += self.overlay.len();
        out.overlay_cap += self.overlay.capacity();
        out.patched += self.patch_len();
        if !overlay_only && !seen.contains(&(Arc::as_ptr(&self.base) as usize)) {
            out.bases += 1;
            out.base_len += self.base.len();
            out.base_cap += self.base.capacity();
        }
    }
}

/// Backing data for each [`TypeId`]. One variant per Go type kind.
///
/// Chunks 1–3 cover every type kind. The Checker proper (which animates them)
/// is still to come.
///
/// **This enum's size is multiplied by about 5.1M** on prometheus `./...` —
/// it is the single largest thing the process retains (PERF_TASKS_V9 §V9-3).
/// The arena is dominated by the *small* kinds: a `Slice` is 4 bytes and a
/// `Pointer` is 4, and they were each occupying 112 because `Interface` (112)
/// and `Named` (96) are inline. Boxing those two takes the slot to 72 and peak
/// RSS down 150 MiB, with wall and CPU unchanged across two interleaved A/B
/// runs — the indirection is only paid when an interface or named type is read,
/// and the dense kinds got 36% more of them per cache line.
///
/// `Box` is transparent to serde, so seed overlays on disk are unaffected.
///
/// So: **check `size_of::<TypeData>()` before adding or widening a variant.**
/// [`TYPE_DATA_STAYS_SMALL`] fails the build if it grows.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TypeData {
    Basic(Basic),
    Array(Array),
    Slice(Slice),
    Pointer(Pointer),
    Map(Map),
    Chan(Chan),
    Tuple(Tuple),
    Struct(Struct),
    Signature(Signature),
    /// Boxed to keep [`TypeData`] small — see the type's docs before unboxing.
    Interface(Box<Interface>),
    Union(Union),
    /// Boxed to keep [`TypeData`] small — see the type's docs before unboxing.
    Named(Box<Named>),
    Alias(Alias),
    TypeParam(TypeParam),
}

/// Guards the slot size the type arena was tuned to (see [`TypeData`]).
///
/// A ceiling, not an equality: a new small variant stays a non-event. If this
/// fires, `Box` the variant that grew rather than raising the number — every
/// one of ~5.1M slots pays the difference, whether or not it is that kind.
const TYPE_DATA_STAYS_SMALL: () = assert!(
    std::mem::size_of::<TypeData>() <= 80,
    "TypeData grew past 80 bytes; ~5.1M arena slots pay for it (docs/PERF_TASKS_V9.md §V9-3)",
);
const _: () = TYPE_DATA_STAYS_SMALL;

/// Backing data for each [`ObjectId`].
///
/// Chunks 1–6 cover `Var`, `Func`, `TypeName`, `Const`, `Nil`, `Builtin`.
/// `PkgName` arrives with imports (D16). `Label` is still deferred.
///
/// **Multiplied by about 2.3M** on prometheus `./...`, so the same rule as
/// [`TypeData`] applies (PERF_TASKS_V9 §V9-3). `Const` was 104 bytes against
/// ≤ 56 for every other variant — its `guff_constant::Value` carries big-int
/// and rational payloads — and set the slot size by itself. Boxed, the slot is
/// 64 and the attributed object bytes go 230.0 → 145.1 MiB.
///
/// Peak RSS moves less than that (−38 MiB): retained bytes and peak are
/// different quantities, and the peak is set by transient allocation during
/// analyze. Do not quote the attribution's delta as an RSS delta.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ObjectData {
    Var(Var),
    Func(Func),
    TypeName(TypeName),
    /// Boxed to keep [`ObjectData`] small — see the type's docs before unboxing.
    Const(Box<Const>),
    Nil(Nil),
    Builtin(Builtin),
    PkgName(PkgName),
}

/// Guards the slot size the object arena was tuned to (see [`ObjectData`]).
///
/// Same contract as [`TYPE_DATA_STAYS_SMALL`]: a ceiling, and the fix for a
/// failure is to box the variant that grew, not to raise the number.
const OBJECT_DATA_STAYS_SMALL: () = assert!(
    std::mem::size_of::<ObjectData>() <= 72,
    "ObjectData grew past 72 bytes; ~2.3M arena slots pay for it (docs/PERF_TASKS_V9.md §V9-3)",
);
const _: () = OBJECT_DATA_STAYS_SMALL;

/// Shallow structural key for B-5 hash-consing. Pointer / Array / Map / Chan /
/// Signature only — **not Slice**.
///
/// Slice is excluded because some analyzers (revive `var-declaration`) compare
/// `TypeId`s with `==` instead of structural [`identical`](crate::predicates::identical).
/// Interning `[]T` makes the LHS type-expr and RHS composite-lit share an id and
/// flips findings vs golangci on prometheus. Pointer/Array/Map/Chan do not have
/// that regression in the current suite.
///
/// Signature includes `recv` so two methods with the same params/results but
/// different receivers do not incorrectly share a `TypeId` (the `recv` field
/// would otherwise be lost on reuse).
#[derive(Debug, Clone, Eq, PartialEq, Hash)]
enum InternKey {
    Pointer(TypeId),
    Array { len: i64, elem: TypeId },
    Map { key: TypeId, elem: TypeId },
    Chan { dir: ChanDir, elem: TypeId },
    Signature {
        recv: Option<ObjectId>,
        params: Option<TypeId>,
        results: Option<TypeId>,
        variadic: bool,
        rparams: Vec<TypeId>,
        tparams: Vec<TypeId>,
    },
}

impl InternKey {
    fn from_data(data: &TypeData) -> Option<Self> {
        Some(match data {
            TypeData::Pointer(p) => Self::Pointer(p.elem()),
            TypeData::Array(a) => Self::Array {
                len: a.len(),
                elem: a.elem(),
            },
            TypeData::Map(m) => Self::Map {
                key: m.key(),
                elem: m.elem(),
            },
            TypeData::Chan(c) => Self::Chan {
                dir: c.dir(),
                elem: c.elem(),
            },
            TypeData::Signature(s) => Self::Signature {
                recv: s.recv(),
                params: s.params(),
                results: s.results(),
                variadic: s.variadic(),
                rparams: s
                    .recv_type_params()
                    .map(|l| l.list().to_vec())
                    .unwrap_or_default(),
                tparams: s
                    .type_params()
                    .map(|l| l.list().to_vec())
                    .unwrap_or_default(),
            },
            // Slice intentionally not interned — see InternKey docs.
            TypeData::Slice(_) => return None,
            _ => return None,
        })
    }
}

/// B-5 GO/NO-GO: counts of structural types and how many unique shallow keys
/// they would collapse to under hash-consing. Each pair is `(count, unique)`.
#[derive(Debug, Clone, Copy)]
pub struct StructuralDupStats {
    pub total_types: usize,
    pub structural: usize,
    pub unique_structural: usize,
    pub pointer: (usize, usize),
    pub slice: (usize, usize),
    pub array: (usize, usize),
    pub map: (usize, usize),
    pub chan: (usize, usize),
    pub signature: (usize, usize),
}

impl StructuralDupStats {
    /// `1 - unique/structural`. Zero when there are no structural types.
    pub fn dup_rate(&self) -> f64 {
        if self.structural == 0 {
            0.0
        } else {
            1.0 - (self.unique_structural as f64 / self.structural as f64)
        }
    }
}

impl TypeArena {
    /// Create an empty arena. To get the predeclared basic types as well, use
    /// [`crate::basic::init_universe`] which returns a populated arena plus
    /// the lookup table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert `data` and return a stable [`TypeId`] pointing to it.
    ///
    /// Structural shapes (Pointer / Array / Map / Chan / Signature — not Slice)
    /// are hash-consed. Lookup checks overlay then frozen base.
    pub fn alloc(&mut self, data: TypeData) -> TypeId {
        if let Some(key) = InternKey::from_data(&data) {
            if let Some(&id) = self.intern_overlay.get(&key) {
                return id;
            }
            if let Some(&id) = self.intern_base.get(&key) {
                return id;
            }
            let id = self.alloc_fresh(data);
            Arc::make_mut(&mut self.intern_overlay).insert(key, id);
            return id;
        }
        self.alloc_fresh(data)
    }

    /// Re-key the hash-cons entry for `id` around an in-place mutation.
    ///
    /// The intern table is keyed by structure, so mutating an interned type
    /// leaves the old key pointing at a type that no longer has that shape —
    /// and the next `alloc` of something that *does* have that shape gets the
    /// mutated type back. A signature is built before its type parameters are
    /// known ([`crate::signature::signature_set_type_params`]), which is
    /// exactly this: `func[T any]() error` is interned as `func() error`, and
    /// instantiating it then hands back the generic original.
    ///
    /// Only the overlay is repaired; the frozen base holds types from packages
    /// that finished checking, which are never mutated again.
    pub fn remutate<R>(&mut self, id: TypeId, f: impl FnOnce(&mut TypeData) -> R) -> R {
        let old_key = InternKey::from_data(self.get(id));
        if let Some(key) = old_key {
            if self.intern_overlay.get(&key) == Some(&id) {
                Arc::make_mut(&mut self.intern_overlay).remove(&key);
            }
        }
        // The new shape is deliberately *not* re-interned. Hash-consing is an
        // optimization and dropping an entry only costs sharing, while this
        // path runs for every generic signature in the program (including every
        // one read back from export data) — so the cheaper half is the one that
        // keeps the table correct.
        f(self.get_mut(id))
    }

    fn alloc_fresh(&mut self, data: TypeData) -> TypeId {
        // Index is 1-based so Option<TypeId> can use 0 as the niche.
        let raw = (self.types.push(data) + 1) as u32;
        TypeId(NonZeroU32::new(raw).expect("arena index never 0"))
    }

    pub fn get(&self, id: TypeId) -> &TypeData {
        self.types.get((id.0.get() - 1) as usize)
    }

    pub fn get_mut(&mut self, id: TypeId) -> &mut TypeData {
        self.types.get_mut((id.0.get() - 1) as usize)
    }

    pub fn len(&self) -> usize {
        self.types.len()
    }

    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
    }

    /// Shallow structural-duplicate stats for B-5 (Pointer / Slice / Array /
    /// Map / Chan / Signature). Slice is counted even though it is not interned.
    pub fn structural_dup_stats(&self) -> StructuralDupStats {
        #[derive(Hash, Eq, PartialEq)]
        enum StatKey {
            Intern(InternKey),
            Slice(TypeId),
        }

        let mut seen: HashMap<StatKey, u32> = HashMap::default();
        let mut kind_n = [0usize; 6];
        let mut kind_unique = [0usize; 6];

        for i in 1..=self.len() {
            let id = TypeId::from_index(i);
            let (kind, key) = match self.get(id) {
                TypeData::Pointer(p) => (0, StatKey::Intern(InternKey::Pointer(p.elem()))),
                TypeData::Slice(s) => (1, StatKey::Slice(s.elem())),
                TypeData::Array(a) => (
                    2,
                    StatKey::Intern(InternKey::Array {
                        len: a.len(),
                        elem: a.elem(),
                    }),
                ),
                TypeData::Map(m) => (
                    3,
                    StatKey::Intern(InternKey::Map {
                        key: m.key(),
                        elem: m.elem(),
                    }),
                ),
                TypeData::Chan(c) => (
                    4,
                    StatKey::Intern(InternKey::Chan {
                        dir: c.dir(),
                        elem: c.elem(),
                    }),
                ),
                TypeData::Signature(s) => (
                    5,
                    StatKey::Intern(InternKey::Signature {
                        recv: s.recv(),
                        params: s.params(),
                        results: s.results(),
                        variadic: s.variadic(),
                        rparams: s
                            .recv_type_params()
                            .map(|l| l.list().to_vec())
                            .unwrap_or_default(),
                        tparams: s
                            .type_params()
                            .map(|l| l.list().to_vec())
                            .unwrap_or_default(),
                    }),
                ),
                _ => continue,
            };
            kind_n[kind] += 1;
            let e = seen.entry(key).or_insert(0);
            if *e == 0 {
                kind_unique[kind] += 1;
            }
            *e += 1;
        }

        let structural: usize = kind_n.iter().sum();
        let unique_structural: usize = kind_unique.iter().sum();
        StructuralDupStats {
            total_types: self.len(),
            structural,
            unique_structural,
            pointer: (kind_n[0], kind_unique[0]),
            slice: (kind_n[1], kind_unique[1]),
            array: (kind_n[2], kind_unique[2]),
            map: (kind_n[3], kind_unique[3]),
            chan: (kind_n[4], kind_unique[4]),
            signature: (kind_n[5], kind_unique[5]),
        }
    }

    /// Fold appended types into the shared base so this arena can be shared
    /// read-only across packages (see [`TypeArena::shared_clone`]).
    pub fn freeze(&mut self) {
        let (base, overlay) = self.types.parts();
        let start = base.len();
        let open: Vec<TypeId> = (start..)
            .zip(overlay)
            .filter(|(_, t)| is_open_instance(t))
            .map(|(i, _)| TypeId::from_index(i + 1))
            .collect();
        if !open.is_empty() {
            Arc::make_mut(&mut self.base_open_instances).extend(open);
        }
        self.types.freeze();
        if !self.intern_overlay.is_empty() {
            let base = Arc::make_mut(&mut self.intern_base);
            for (k, v) in Arc::make_mut(&mut self.intern_overlay).drain() {
                base.entry(k).or_insert(v);
            }
        }
    }

    /// Clone sharing the frozen base (an `Arc` bump, no element copies).
    pub fn shared_clone(&self) -> Self {
        Self {
            types: self.types.shared_clone(),
            intern_base: Arc::clone(&self.intern_base),
            intern_overlay: Arc::new(HashMap::default()),
            base_open_instances: Arc::clone(&self.base_open_instances),
        }
    }

    /// Every instance from `first` on that has no underlying, in id order.
    ///
    /// The base is not walked: it holds every type of every dependency
    /// (hundreds of thousands), it is the same for each package checked over
    /// it, and only a handful of its elements qualify
    /// (docs/PERF_TASKS_V9.md §V9-128).
    pub(crate) fn instances_without_underlying(&self, first: TypeId) -> impl Iterator<Item = TypeId> + '_ {
        let (base, _) = self.types.parts();
        let overlay = first.index().max(base.len() + 1)..=self.len();
        self.base_open_instances
            .iter()
            .copied()
            .filter(move |id| id.index() >= first.index())
            .chain(overlay.map(TypeId::from_index))
            .filter(|&id| is_open_instance(self.get(id)))
    }

    /// Overlay length — this worker's own allocations (R25).
    pub(crate) fn overlay_len(&self) -> usize {
        self.types.overlay_len()
    }

    /// Consume and return the overlay, discarding the shared base (R25).
    pub(crate) fn into_overlay(self) -> Vec<TypeData> {
        self.types.into_overlay()
    }

    /// Append relocated elements into the base (R25).
    ///
    /// Structural keys that are already interned stay pointing at the first id;
    /// newly seen keys are registered. Parallel-wave duplicates therefore remain
    /// in the arena but do not poison future lookups.
    pub(crate) fn extend_base(&mut self, items: Vec<TypeData>) {
        let start = self.types.len();
        self.types.extend_base(items);
        let intern = Arc::make_mut(&mut self.intern_base);
        for i in start..self.types.len() {
            let id = TypeId::from_index(i + 1);
            let data = self.types.get(i);
            if let Some(key) = InternKey::from_data(data) {
                intern.entry(key).or_insert(id);
            } else if is_open_instance(data) {
                Arc::make_mut(&mut self.base_open_instances).push(id);
            }
        }
    }
}

impl ObjectArena {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn alloc(&mut self, data: ObjectData) -> ObjectId {
        let raw = (self.objects.push(data) + 1) as u32;
        ObjectId(NonZeroU32::new(raw).expect("arena index never 0"))
    }

    pub fn get(&self, id: ObjectId) -> &ObjectData {
        self.objects.get((id.0.get() - 1) as usize)
    }

    pub fn get_mut(&mut self, id: ObjectId) -> &mut ObjectData {
        self.objects.get_mut((id.0.get() - 1) as usize)
    }

    pub fn len(&self) -> usize {
        self.objects.len()
    }

    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    /// Iterates all allocated object ids in creation order.
    pub fn ids(&self) -> impl Iterator<Item = ObjectId> + '_ {
        (0..self.len()).map(|i| ObjectId(NonZeroU32::new((i + 1) as u32).expect("object id")))
    }

    /// Fold appended objects into the shared base (see [`ObjectArena::shared_clone`]).
    pub fn freeze(&mut self) {
        self.objects.freeze();
    }

    /// Clone sharing the frozen base (an `Arc` bump, no element copies).
    pub fn shared_clone(&self) -> Self {
        Self {
            objects: self.objects.shared_clone(),
        }
    }

    /// Overlay length — this worker's own allocations (R25).
    pub(crate) fn overlay_len(&self) -> usize {
        self.objects.overlay_len()
    }

    /// Consume and return the overlay, discarding the shared base (R25).
    pub(crate) fn into_overlay(self) -> Vec<ObjectData> {
        self.objects.into_overlay()
    }

    /// Append relocated elements into the base (R25).
    pub(crate) fn extend_base(&mut self, items: Vec<ObjectData>) {
        self.objects.extend_base(items);
    }
}

impl ScopeArena {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn alloc(&mut self, data: Scope) -> ScopeId {
        let raw = (self.scopes.push(data) + 1) as u32;
        ScopeId(NonZeroU32::new(raw).expect("arena index never 0"))
    }

    pub fn get(&self, id: ScopeId) -> &Scope {
        self.scopes.get((id.0.get() - 1) as usize)
    }

    pub fn get_mut(&mut self, id: ScopeId) -> &mut Scope {
        self.scopes.get_mut((id.0.get() - 1) as usize)
    }

    pub fn len(&self) -> usize {
        self.scopes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.scopes.is_empty()
    }

    /// Fold appended scopes into the shared base (see [`ScopeArena::shared_clone`]).
    pub fn freeze(&mut self) {
        self.scopes.freeze();
    }

    /// Clone sharing the frozen base (an `Arc` bump, no element copies).
    pub fn shared_clone(&self) -> Self {
        Self {
            scopes: self.scopes.shared_clone(),
        }
    }

    /// Overlay length — this worker's own allocations (R25).
    pub(crate) fn overlay_len(&self) -> usize {
        self.scopes.overlay_len()
    }

    /// Consume and return the overlay, discarding the shared base (R25).
    pub(crate) fn into_overlay(self) -> Vec<Scope> {
        self.scopes.into_overlay()
    }

    /// Append relocated elements into the base (R25).
    pub(crate) fn extend_base(&mut self, items: Vec<Scope>) {
        self.scopes.extend_base(items);
    }
}

impl PackageArena {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn alloc(&mut self, data: Package) -> PackageId {
        let raw = (self.packages.push(data) + 1) as u32;
        PackageId(NonZeroU32::new(raw).expect("arena index never 0"))
    }

    pub fn get(&self, id: PackageId) -> &Package {
        self.packages.get((id.0.get() - 1) as usize)
    }

    pub fn get_mut(&mut self, id: PackageId) -> &mut Package {
        self.packages.get_mut((id.0.get() - 1) as usize)
    }

    pub fn len(&self) -> usize {
        self.packages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.packages.is_empty()
    }

    /// Fold appended packages into the shared base (see [`PackageArena::shared_clone`]).
    pub fn freeze(&mut self) {
        self.packages.freeze();
    }

    /// Clone sharing the frozen base (an `Arc` bump, no element copies).
    pub fn shared_clone(&self) -> Self {
        Self {
            packages: self.packages.shared_clone(),
        }
    }

    /// Overlay length — this worker's own allocations (R25).
    pub(crate) fn overlay_len(&self) -> usize {
        self.packages.overlay_len()
    }

    /// Consume and return the overlay, discarding the shared base (R25).
    pub(crate) fn into_overlay(self) -> Vec<Package> {
        self.packages.into_overlay()
    }

    /// Append relocated elements into the base (R25).
    pub(crate) fn extend_base(&mut self, items: Vec<Package>) {
        self.packages.extend_base(items);
    }

    /// Return the package id at `index` (0-based arena position).
    pub fn id_at(&self, index: usize) -> PackageId {
        PackageId(NonZeroU32::new((index + 1) as u32).expect("arena index never 0"))
    }

    /// Look up a package by its import path.
    pub fn find_by_path(&self, path: &str) -> Option<PackageId> {
        (0..self.len()).find_map(|i| {
            let id = self.id_at(i);
            (self.get(id).path() == path).then_some(id)
        })
    }
}

// ---- RSS attribution (PERF_TASKS_V2 C-8) ------------------------------------

impl TypeArena {
    /// Charge this arena's slot storage into `acct` (Arc base deduped).
    pub fn account_retained(&self, acct: &mut crate::retained::RetainedBytes) {
        self.account_retained_inner(acct, false);
    }

    /// Owned overlay only (SSA incremental cost on top of a shared base).
    pub fn account_overlay_only(&self, acct: &mut crate::retained::RetainedBytes) {
        self.account_retained_inner(acct, true);
    }

    fn account_retained_inner(&self, acct: &mut crate::retained::RetainedBytes, overlay_only: bool) {
        use crate::retained::{account_arc_map_approx, account_arc_vec_slots, account_owned_map_approx};
        use std::mem::size_of;

        let (base, overlay) = self.types.parts();
        self.types
            .note_layout(&acct.seen_ptrs, overlay_only, &mut acct.type_layout);
        acct.type_slots = acct
            .type_slots
            .saturating_add(self.types.patch_len().saturating_mul(size_of::<TypeData>()));
        if overlay_only {
            acct.type_slots = acct
                .type_slots
                .saturating_add(overlay.capacity().saturating_mul(size_of::<TypeData>()));
        } else {
            account_arc_vec_slots(
                &mut acct.seen_ptrs,
                base,
                overlay.capacity(),
                &mut acct.type_slots,
            );
            account_arc_map_approx(&mut acct.seen_ptrs, &self.intern_base, &mut acct.intern_tables);
        }
        account_owned_map_approx(&self.intern_overlay, &mut acct.intern_tables);
    }

    /// Bytes in the owned overlay only (no Arc base).
    pub fn overlay_slot_bytes(&self) -> usize {
        let (_, overlay) = self.types.parts();
        overlay.capacity().saturating_mul(std::mem::size_of::<TypeData>())
    }
}

impl ObjectArena {
    pub fn account_retained(&self, acct: &mut crate::retained::RetainedBytes) {
        self.account_retained_inner(acct, false);
    }

    pub fn account_overlay_only(&self, acct: &mut crate::retained::RetainedBytes) {
        self.account_retained_inner(acct, true);
    }

    fn account_retained_inner(&self, acct: &mut crate::retained::RetainedBytes, overlay_only: bool) {
        use crate::retained::account_arc_vec_slots;
        use std::mem::size_of;

        let (base, overlay) = self.objects.parts();
        self.objects
            .note_layout(&acct.seen_ptrs, overlay_only, &mut acct.object_layout);
        let name_len = |obj: &ObjectData| -> usize {
            match obj {
                ObjectData::Var(v) => v.name().len(),
                ObjectData::Func(f) => f.name().len(),
                ObjectData::TypeName(t) => t.name().len(),
                ObjectData::Const(c) => c.name().len(),
                ObjectData::Nil(n) => n.name().len(),
                ObjectData::Builtin(b) => b.name().len(),
                ObjectData::PkgName(p) => p.name().len(),
            }
        };
        // Payload a boxed variant keeps *outside* the slot array, which
        // `capacity * size_of::<ObjectData>()` cannot see. It is small here —
        // 3.6 MiB of `Const` against the 85 MiB boxing takes off the slots —
        // but "small" is a measurement, not something the report should assume:
        // box a common variant and this term is the whole story.
        let boxed_len = |obj: &ObjectData| -> usize {
            match obj {
                ObjectData::Const(_) => size_of::<Const>(),
                _ => 0,
            }
        };
        let mut charge = |acct: &mut crate::retained::RetainedBytes, obj: &ObjectData| {
            acct.name_bytes = acct.name_bytes.saturating_add(name_len(obj));
            acct.object_slots = acct.object_slots.saturating_add(boxed_len(obj));
        };
        if overlay_only {
            acct.object_slots = acct
                .object_slots
                .saturating_add(overlay.capacity().saturating_mul(size_of::<ObjectData>()));
            for obj in overlay.iter() {
                charge(acct, obj);
            }
            return;
        }
        let first = account_arc_vec_slots(
            &mut acct.seen_ptrs,
            base,
            overlay.capacity(),
            &mut acct.object_slots,
        );
        if first {
            for obj in base.iter() {
                charge(acct, obj);
            }
        }
        for obj in overlay.iter() {
            charge(acct, obj);
        }
    }

    pub fn overlay_slot_bytes(&self) -> usize {
        let (_, overlay) = self.objects.parts();
        overlay.capacity().saturating_mul(std::mem::size_of::<ObjectData>())
    }
}

impl ScopeArena {
    pub fn account_retained(&self, acct: &mut crate::retained::RetainedBytes) {
        self.account_retained_inner(acct, false);
    }

    pub fn account_overlay_only(&self, acct: &mut crate::retained::RetainedBytes) {
        self.account_retained_inner(acct, true);
    }

    fn account_retained_inner(&self, acct: &mut crate::retained::RetainedBytes, overlay_only: bool) {
        use crate::retained::account_arc_vec_slots;
        use crate::scope::Scope;
        use std::mem::size_of;

        let (base, overlay) = self.scopes.parts();
        self.scopes
            .note_layout(&acct.seen_ptrs, overlay_only, &mut acct.scope_layout);
        if overlay_only {
            acct.scope_slots = acct
                .scope_slots
                .saturating_add(overlay.capacity().saturating_mul(size_of::<Scope>()));
            return;
        }
        account_arc_vec_slots(
            &mut acct.seen_ptrs,
            base,
            overlay.capacity(),
            &mut acct.scope_slots,
        );
    }
}

impl PackageArena {
    pub fn account_retained(&self, acct: &mut crate::retained::RetainedBytes) {
        self.account_retained_inner(acct, false);
    }

    pub fn account_overlay_only(&self, acct: &mut crate::retained::RetainedBytes) {
        self.account_retained_inner(acct, true);
    }

    fn account_retained_inner(&self, acct: &mut crate::retained::RetainedBytes, overlay_only: bool) {
        use crate::retained::account_arc_vec_slots;
        use std::mem::size_of;

        let (base, overlay) = self.packages.parts();
        let path_bytes = |p: &Package| p.path().len().saturating_add(p.name().len());
        if overlay_only {
            acct.package_slots = acct
                .package_slots
                .saturating_add(overlay.capacity().saturating_mul(size_of::<Package>()));
            for p in overlay.iter() {
                acct.name_bytes = acct.name_bytes.saturating_add(path_bytes(p));
            }
            return;
        }
        let first = account_arc_vec_slots(
            &mut acct.seen_ptrs,
            base,
            overlay.capacity(),
            &mut acct.package_slots,
        );
        if first {
            for p in base.iter() {
                acct.name_bytes = acct.name_bytes.saturating_add(path_bytes(p));
            }
        }
        for p in overlay.iter() {
            acct.name_bytes = acct.name_bytes.saturating_add(path_bytes(p));
        }
    }
}

#[cfg(test)]
mod layered_patch_tests {
    //! Element-level copy-on-write of a shared base (PERF_TASKS_V9 §V9-3).
    use super::Layered;
    use std::sync::Arc;

    /// A frozen store of `0..n` and a second handle sharing its base, as
    /// `TypeArena::shared_clone` hands one to every root package's checker.
    fn shared(n: u32) -> (Layered<u32, true>, Layered<u32, true>) {
        let mut seed = Layered::default();
        for i in 0..n {
            seed.push(i);
        }
        seed.freeze();
        let child = seed.shared_clone();
        (seed, child)
    }

    #[test]
    fn writing_a_shared_base_patches_one_element() {
        let (seed, mut child) = shared(4);
        *child.get_mut(2) = 20;
        assert_eq!(*child.get(2), 20);
        assert_eq!(*seed.get(2), 2, "the other handle must not see the write");
        assert!(Arc::ptr_eq(&seed.base, &child.base), "the base must stay shared");
        assert_eq!(child.patch_len(), 1);
        assert_eq!((0..4).map(|i| *child.get(i)).collect::<Vec<_>>(), [0, 1, 20, 3]);
        child.push(4);
        assert_eq!(*child.get(4), 4, "overlay reads past a patched base");
    }

    #[test]
    fn without_patch_a_shared_base_is_copied_whole() {
        let mut seed: Layered<u32> = Layered::default();
        seed.push(0);
        seed.push(1);
        seed.freeze();
        let mut child = seed.shared_clone();
        *child.get_mut(1) = 10;
        assert!(!Arc::ptr_eq(&seed.base, &child.base));
        assert_eq!((*seed.get(1), *child.get(1)), (1, 10));
        assert_eq!(child.patch_len(), 0);
    }

    #[test]
    fn sole_owner_writes_in_place() {
        let (seed, mut child) = shared(3);
        drop(seed);
        *child.get_mut(1) = 10;
        assert_eq!(child.patch_len(), 0);
        assert_eq!(child.base[1], 10);
    }

    #[test]
    fn a_patched_element_stays_patched_once_the_base_is_unique() {
        let (seed, mut child) = shared(3);
        *child.get_mut(1) = 10;
        drop(seed); // base now uniquely owned by `child`
        *child.get_mut(1) += 1;
        assert_eq!(*child.get(1), 11, "the write must land in the shadowing patch");
        assert_eq!(child.base[1], 1);
    }

    #[test]
    fn a_scratch_clone_does_not_write_through_a_shared_patch() {
        let (_seed, mut child) = shared(3);
        *child.get_mut(0) = 7;
        let mut scratch = child.clone();
        *scratch.get_mut(0) = 8;
        *scratch.get_mut(2) = 9;
        assert_eq!((*child.get(0), *child.get(2)), (7, 2));
        assert_eq!((*scratch.get(0), *scratch.get(2)), (8, 9));
    }

    #[test]
    fn shared_clone_carries_the_patch() {
        let (_seed, mut child) = shared(3);
        *child.get_mut(0) = 7;
        let grandchild = child.shared_clone();
        assert_eq!(*grandchild.get(0), 7);
    }

    #[test]
    fn freeze_and_extend_base_fold_the_patch_back() {
        let (seed, mut child) = shared(3);
        *child.get_mut(1) = 10;
        child.push(3);
        child.freeze();
        assert_eq!(child.patch_len(), 0);
        assert_eq!(*child.base, [0, 10, 2, 3]);
        assert_eq!(*seed.base, [0, 1, 2], "folding copies a still-shared base");

        let (_seed, mut child) = shared(2);
        *child.get_mut(0) = 5;
        child.extend_base(vec![2]);
        assert_eq!(child.patch_len(), 0);
        assert_eq!(*child.base, [5, 1, 2]);
    }

    #[test]
    fn into_overlay_drops_the_patch_with_the_base() {
        let (_seed, mut child) = shared(2);
        *child.get_mut(0) = 5;
        child.push(2);
        assert_eq!(child.into_overlay(), [2]);
    }
}
