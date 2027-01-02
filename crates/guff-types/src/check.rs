//! Port of the `Checker` core from `cmd/compile/internal/types2/check.go`.
//!
//! The [`Checker`] is the state machine that drives type-checking. In Go it
//! relies on the garbage-collected heap and global predeclared tables; here it
//! *owns* the four arenas (types/objects/scopes/packages) — this is the single
//! biggest structural difference from upstream. Existing free functions that
//! take `&mut TypeArena` / `&ObjectArena` / `&PackageArena` are called by
//! `Checker` methods via direct field projection (Rust permits disjoint
//! borrows of distinct fields, so `&mut self.types` + `&self.objects`
//! coexist).
//!
//! This chunk (18c) lands the struct, [`Checker::new`], and the delayed-action
//! machinery ([`Checker::later`] / [`Checker::process_delayed`]). The engine
//! (resolver/decl/typexpr/expr/stmt/call/…) is built on top in later chunks.
//!
//! ## Deferrals (chunk-18c, see §8 / D15)
//!
//! - `handleBailout` (panic recovery), `initFiles` version processing,
//!   `_aliasAny` legacy state, `cleaners`, `pkgPathMap`/`seenPkgMap`,
//!   `recordTypeAndValueInSyntax` (StoreTypesInSyntax) — all omitted.
//! - `files`/`obj_map`/`obj_list`/`methods` land here in chunk 22 (the
//!   resolver phase). `imports`/`untyped`/`used_vars` are added when
//!   `expr.go` (chunk 25) needs them; `ExprInfo` isn't defined yet.

use crate::hash::HashMap;
use std::sync::Arc;

use guff_constant::Value;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::api::{Config, Info, TypeCheckError};
use crate::arena::{ObjectArena, ObjectData, PackageArena, ScopeArena, TypeArena, TypeData};
use crate::basic::BasicKind;
use crate::context::Context;
use crate::merge::Remapper;
use crate::object::builtin::BuiltinId;
use crate::package::{new_package, Package};
use crate::scope::Scope;
use crate::universe::init_universe_full;
use crate::{ObjectId, PackageId, ScopeId, TypeId};

/// A (delayed) action, the Rust analogue of Go's `action`.
///
/// Go stores a bare `func()` closure that captures `check`. Because our
/// closures can't capture `&mut Checker` for longer than a call, the closure
/// instead *takes* `&mut Checker` as its argument when run.
pub struct Action {
    /// Effective Go language version captured when the action was queued.
    pub version: String,
    /// The work to run later. Receives the checker so it can mutate state.
    pub f: Box<dyn FnOnce(&mut Checker)>,
}

/// The environment within which the current object is type-checked.
///
/// Valid only for the duration of checking a specific object. Equivalent to
/// Go's embedded `environment` struct (`check.go`). Only the fields needed so
/// far are present; `errpos`, `has_label`, etc. are added on
/// demand.
#[derive(Debug, Default)]
pub struct Environment {
    /// Topmost scope for lookups.
    pub scope: Option<ScopeId>,
    /// Accepted Go version while checking this object.
    pub version: String,
    /// Value of `iota` while checking a constant declaration, if any.
    pub iota: Option<Value>,
    /// Signature of the function whose body is being checked, if any.
    pub sig: Option<TypeId>,
    /// The package-level declaration whose init expression or function body is
    /// currently being checked, keyed by its object (the `obj_map` key).
    /// `None` outside a package-level init expression. Equivalent to Go's
    /// `environment.decl` (`*declInfo`); we key by `ObjectId` because our
    /// `DeclInfo`s live in `Checker::obj_map`.
    pub decl: Option<ObjectId>,
    /// Set when an expression contains a function call or a channel receive
    /// (Go's `environment.hasCallOrRecv`). `len`/`cap` clear it around their
    /// argument: the length of an array is a constant only when the argument
    /// has neither. Part of the environment so that a declaration checked
    /// lazily from inside an expression (`obj_decl`) or a function body
    /// starts from `false` and cannot leak its calls into the caller.
    pub(crate) has_call_or_recv: bool,
    /// Set while the constraints of a type parameter list are being
    /// resolved (Go's `environment.inTParamList`). `valid_cycle` accepts a
    /// cycle through a generic type reached from there (go.dev/issue/68162).
    /// Part of the environment so a declaration checked lazily from inside
    /// the list (`obj_decl`) or a function body starts from `false`.
    pub(crate) in_tparam_list: bool,
}

/// The type checker state.
///
/// Created with [`Checker::new`]. Equivalent to `types2.Checker`, but it owns
/// the arenas — see the module docs.
pub struct Checker {
    // ---- arenas (moved out of the universe at construction) --------------
    pub types: TypeArena,
    pub objects: ObjectArena,
    pub scopes: ScopeArena,
    pub packages: PackageArena,

    // ---- universe-derived predeclared data -------------------------------
    /// Predeclared `Basic` table, indexed by `BasicKind as usize`
    /// (so `self.typ[BasicKind::Invalid as usize]` is `Typ[Invalid]`), then
    /// `universeRune` at [`crate::predicates::UNIVERSE_RUNE_SLOT`].
    pub typ: Vec<TypeId>,
    /// The universe scope (predeclared identifiers).
    pub universe_scope: ScopeId,
    /// The `unsafe` package.
    pub unsafe_pkg: PackageId,
    /// Predeclared `error` type.
    pub universe_error: TypeId,
    /// Predeclared `any` type (alias of empty interface).
    pub universe_any: TypeId,
    /// Predeclared `comparable` type.
    pub universe_comparable: TypeId,
    /// Predeclared `nil` object.
    pub universe_nil: ObjectId,
    /// Builtin functions, keyed by id.
    pub builtins: HashMap<BuiltinId, ObjectId>,

    // ---- package information (valid for the checker's lifetime) ----------
    pub conf: Config,
    /// Resolves non-`unsafe` import paths to packages, allocating them into the
    /// checker's arenas. `None` means unresolvable imports are skipped (D16).
    /// Set via [`Checker::set_importer`]. (Go: `Config.Importer`.)
    pub importer: Option<Box<dyn crate::importer::Importer>>,
    /// Caches imported packages by path so each is imported at most once and
    /// `import`ing the same path twice yields the same package.
    ///
    /// Shared with [`ExportSeed`] via [`Arc`] so [`Checker::from_seed`] is an
    /// Arc bump rather than a HashMap deep clone (≈1455 entries × N workers).
    /// Mutations go through [`Arc::make_mut`] (CoW).
    pub import_cache: Arc<HashMap<String, PackageId>>,
    /// Source files of dependency packages, keyed by import path. When an
    /// `import "path"` names an entry here, the checker type-checks it
    /// recursively into the shared arenas (a built-in source importer), taking
    /// precedence over the pluggable [`Importer`]. Set via
    /// [`Checker::add_dependency_source`].
    pub sources: HashMap<String, Vec<guff::ast::File>>,
    /// Imports that fail, with what the importer says of each. Such an import
    /// is reported as `could not import P (…)` and binds a fake package
    /// (`imp.fake` in go/types' `importPackage`), even when the package could be
    /// resolved here: whoever fills this knows that the importer being
    /// reproduced gives up on it.
    pub broken_imports: HashMap<String, String>,
    /// The fake packages made for [`Self::broken_imports`]. Nothing is looked up
    /// in them, so a name they lack is no error, and neither is an unused import.
    pub(crate) fake_packages: crate::hash::HashSet<PackageId>,
    /// Import paths currently being checked, for import-cycle detection during
    /// recursive source importing.
    pub importing: Vec<String>,
    /// Context for de-duplicating instances.
    pub ctxt: Context,
    /// Methods of generic-type instances, expanded once per (instance,
    /// method) — go/types' lazily expanded `Named.Method(i)` on an instance.
    pub instance_methods: HashMap<(TypeId, ObjectId), ObjectId>,
    /// The package being checked.
    pub pkg: PackageId,
    /// Where results are recorded.
    pub info: Info,
    /// Unique id source for type parameters (first valid id is 1).
    pub next_id: u64,

    // ---- diagnostics -----------------------------------------------------
    /// Collected errors. Go reports eagerly; we collect (§6.6).
    pub errors: Vec<TypeCheckError>,
    /// Whether a body was found to have an error for a branch (`branches.rs`).
    pub(crate) branch_errors: bool,
    /// First error encountered (message), mirroring Go's `firstErr`.
    pub first_err: Option<String>,

    // ---- file-checking-phase state (populated by the resolver, chunk 22) -
    /// The source files of the package being checked.
    pub files: Vec<guff::ast::File>,
    /// Stamped-id → pointer index into [`Self::files`] (C-1 Phase 2). Cleared
    /// and rebuilt by [`Self::collect_objects`].
    pub syntax: crate::syntax_index::SyntaxIndex,
    /// Maps each package-level (and method) object to its declaration info.
    pub obj_map: HashMap<ObjectId, crate::resolver::DeclInfo>,
    /// `obj_map`'s keys, sorted by source order (filled by `sort_objects`).
    pub obj_list: Vec<ObjectId>,
    /// Methods collected per receiver base `TypeName`, awaiting type-checking.
    pub methods: HashMap<ObjectId, Vec<ObjectId>>,
    /// Local variables that have been read (used). A local `Var` of the
    /// checker's own package not in this set at the end of its function body
    /// triggers a "declared and not used" error. Equivalent to `usedVars`.
    pub used_vars: crate::hash::HashSet<ObjectId>,
    /// The `PkgName` objects bound by this package's `import` declarations, in
    /// source order. Any not in `used_pkg_names` at the end of checking is
    /// reported as an unused import. Equivalent to `check.imports`.
    pub imports: Vec<ObjectId>,
    /// The set of `PkgName` objects referred to by a qualified identifier
    /// (`pkg.X`). Equivalent to `check.usedPkgNames`.
    pub used_pkg_names: crate::hash::HashSet<ObjectId>,
    /// Go's `dotImportMap`, keyed the way Go keys it: `(file scope, name)` ->
    /// the `PkgName` that dot-imported the name. Keying on the *package*
    /// instead — which this map used to do — collapses two files that dot-import
    /// the same package into one entry, so the file whose `PkgName` lost the
    /// race was reported as "imported and not used" even though it used the
    /// import. That is per-file bookkeeping in Go, and it has to be here too.
    pub dot_imported: HashMap<(crate::arena::ScopeId, String), ObjectId>,
    /// Map of expressions that do not yet have a final (typed) type, keyed on
    /// the AST node id (see `guff::ast::Ident::id`). Entries are narrowed
    /// in place by `update_expr_type` as their context becomes known and
    /// flushed by `record_untyped` at the end of checking. Equivalent to Go's
    /// `check.untyped`.
    pub untyped: crate::hash::HashMap<u32, crate::recording::ExprInfo>,

    // ---- delayed actions and cycle path ----------------------------------
    /// Stack of delayed action segments; processed in FIFO order.
    pub delayed: Vec<Action>,
    /// Path of object dependencies during checking (for cycle reporting).
    pub obj_path: Vec<ObjectId>,
    /// The head name of the expression [`Checker::typ_probe`] is probing
    /// (as an address), where go/types' `ident` has `wantType = false`.
    pub(crate) probe_head: Option<usize>,
    /// Package-level constants and variables whose declaration has been
    /// checked (go/types' black color). Their type alone cannot tell: the
    /// resolver seeds them with `Typ[Invalid]`, and a failed initializer
    /// leaves that in place, so without this every use of `var v = undef`
    /// checked the declaration again and repeated its errors.
    pub(crate) decl_done: crate::hash::HashSet<ObjectId>,
    /// The `obj_path` entries pushed by `has_var_size` for a `Named` type,
    /// as `(index into obj_path, the Named)`. go/types gives every instance
    /// its own `TypeName`, so `objPathIdx[t.obj]` tells `T[int]` from `T`;
    /// guff's instances share the origin's object, so an instance is found
    /// on the path by its type instead.
    pub(crate) var_size_path: Vec<(usize, TypeId)>,
    /// `Named.varSize` (go1.27): the `has_var_size` result per `Named`.
    pub(crate) var_size: HashMap<TypeId, bool>,
    /// `type T U` whose `U` was still being declared when `T`'s RHS was
    /// checked (`type A s; type B s; type C struct{ a *A; b *B }; type s
    /// struct{ c *C }` reaches `B` from inside `s`): `U` → the `T`s waiting
    /// for its underlying. Go keeps `T.underlying = U` and resolves the chain
    /// later; guff fills the waiting types in when `U` gets its underlying.
    pub pending_underlying: HashMap<TypeId, Vec<TypeId>>,

    // ---- per-object environment ------------------------------------------
    pub env: Environment,

    /// Monomorphization flow graph (cycle detection for unbounded recursive
    /// instantiation). Populated during instantiation via
    /// `mono.record_instance`, analyzed by `monomorph()` at the end of
    /// `check_files`. Equivalent to Go's `check.mono`.
    pub mono: crate::mono::MonoGraph,
    /// When set, function and method bodies are not queued for checking
    /// (Go's `Config.IgnoreFuncBodies`). Signatures are still resolved, so the
    /// package's exported API is complete. Used for dependency packages in the
    /// source-seed path: importers only need exported types, and skipping bodies
    /// is a large speedup. Never set for target packages (they need full body
    /// checks to produce findings).
    pub ignore_func_bodies: bool,
    /// When false, skip writing [`Info`] maps (and `init_order`). Matches Go's
    /// nil-map gates on `check.Types` / `Defs` / … Seed workers discard `Info`
    /// via [`Self::into_worker_overlays`], so recording there is pure waste.
    pub record_info: bool,
    /// The receiver a method value or method expression of a *generic*
    /// method dropped, keyed on the (still generic) signature the selector
    /// produced: go/types' `Signature.recvold`. Upstream reads it only in
    /// `recordInstance` (go.dev/issue/79657), so guff keeps it beside the
    /// signature rather than in it — a field would join the hash-cons key and
    /// the seed's serialized form for no other observable effect.
    pub(crate) recvold: HashMap<TypeId, crate::recording::RecvOld>,
}

/// Shared, already-decoded export-data graph for parallel type-checks (R24.3).
///
/// Built once via [`Checker::capture_export_seed`] after preloading dependency
/// `.a` files; each parallel worker clones into a fresh [`Checker`] with
/// [`Checker::from_seed`] so stdlib/common deps are not re-decoded per package.
#[derive(Clone)]
pub struct ExportSeed {
    types: TypeArena,
    objects: ObjectArena,
    scopes: ScopeArena,
    packages: PackageArena,
    universe: Arc<Predeclared>,
    /// Shared with workers via [`Checker::from_seed`] (Arc bump, CoW on write).
    import_cache: Arc<HashMap<String, PackageId>>,
}

/// The predeclared handles of a set of arenas (the universe they were built
/// with): what [`Checker::reopen`] needs besides the arenas themselves.
#[derive(Clone, Debug)]
pub struct Predeclared {
    typ: Vec<TypeId>,
    universe_scope: ScopeId,
    unsafe_pkg: PackageId,
    universe_error: TypeId,
    universe_any: TypeId,
    universe_comparable: TypeId,
    universe_nil: ObjectId,
    builtins: HashMap<BuiltinId, ObjectId>,
}

/// One finished worker's own arena allocations (its overlays), extracted via
/// [`Checker::into_worker_overlays`] for merging into a shared seed (R25).
///
/// Serializable (with [`WorkerOverlays::encode`] / [`WorkerOverlays::decode`])
/// so a completed worker's contribution can be persisted to disk and reused
/// across process runs without re-type-checking (seed persistence).
#[derive(Debug, Serialize, Deserialize)]
pub struct WorkerOverlays {
    types: Vec<TypeData>,
    objects: Vec<ObjectData>,
    scopes: Vec<Scope>,
    packages: Vec<Package>,
    /// Import-cache entries this worker added (its own package path → id). The
    /// `PackageId` is worker-local and relocated during [`ExportSeed::merge_wave`].
    cache_delta: Vec<(String, PackageId)>,
}

/// On-disk schema version for encoded [`WorkerOverlays`] blobs. Bump this
/// whenever the shape of `WorkerOverlays` (or any type reachable from it)
/// changes in a way that would make old bytes misinterpreted rather than
/// cleanly fail to decode; callers should treat a schema mismatch as a cache
/// miss and fall back to rebuilding from source.
///
/// Bump it for a change in the *values* too when those values are part of a
/// type's identity. 6 → 7 covers two: `Checker.tag` learning to
/// `strconv.Unquote` — a cached overlay written before it carries
/// `json:\"name\"` where a freshly checked package now has `json:"name"`, two
/// structs that no longer compare identical — and `index_expr` learning to
/// instantiate `T[A]` in expression position, which turns a cached `invalid`
/// into a real type.
///
/// 7 → 8: a type declared by an instance of a type still being declared
/// (`type Bar[Q any] Foo[Q]`) was cached with an invalid underlying, and its
/// right-hand side is now kept.
pub const SEED_OVERLAY_SCHEMA: u32 = 8;

/// On-disk envelope wrapping a [`WorkerOverlays`] payload with a schema tag,
/// so [`WorkerOverlays::decode`] can reject stale/foreign blobs up front
/// instead of failing deep inside bincode with a confusing error.
///
/// `Cow`-free: `Encode` borrows the payload (so [`WorkerOverlays::encode`]
/// doesn't need to clone), while `Decode` owns it.
#[derive(Serialize)]
struct EncodeEnvelope<'a> {
    schema: u32,
    overlay: &'a WorkerOverlays,
}

#[derive(Deserialize)]
struct DecodeEnvelope {
    schema: u32,
    overlay: WorkerOverlays,
}

impl WorkerOverlays {
    /// Clear FileSet-absolute source positions (`ObjectMeta::{pos,scope_pos}`,
    /// `Scope::{pos,end}`) to `nopos` (0).
    ///
    /// Seed overlays are reused across process runs whose `FileSet` bases
    /// differ; absolute offsets would resolve to the wrong files (or nowhere).
    /// Callers should invoke this immediately before [`Self::encode`]. Target
    /// packages are always type-checked from source with a fresh FileSet, so
    /// findings positions on roots are unaffected.
    pub fn clear_source_positions(&mut self) {
        use crate::arena::ObjectData;
        use crate::object::HasMeta;
        for o in &mut self.objects {
            let meta = match o {
                ObjectData::Var(v) => v.meta_mut(),
                ObjectData::Func(f) => f.meta_mut(),
                ObjectData::TypeName(t) => t.meta_mut(),
                ObjectData::Const(c) => c.meta_mut(),
                ObjectData::Nil(n) => n.meta_mut(),
                ObjectData::Builtin(b) => b.meta_mut(),
                ObjectData::PkgName(p) => p.meta_mut(),
            };
            meta.pos = 0;
            meta.scope_pos = 0;
        }
        for s in &mut self.scopes {
            s.clear_positions();
        }
    }

    /// Serialize this worker's overlay to bytes (bincode of a schema-tagged
    /// envelope), suitable for writing to disk.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let envelope = EncodeEnvelope {
            schema: SEED_OVERLAY_SCHEMA,
            overlay: self,
        };
        bincode::serialize(&envelope).map_err(|e| format!("encode WorkerOverlays: {e}"))
    }

    /// Deserialize bytes produced by [`WorkerOverlays::encode`]. Returns an
    /// `Err` (rather than panicking) on a schema mismatch or corrupt/truncated
    /// bytes; callers should treat any `Err` as a cache miss and fall back to
    /// rebuilding the overlay from source.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let envelope: DecodeEnvelope =
            bincode::deserialize(bytes).map_err(|e| format!("decode WorkerOverlays: {e}"))?;
        if envelope.schema != SEED_OVERLAY_SCHEMA {
            return Err(format!(
                "WorkerOverlays schema mismatch: expected {}, got {}",
                SEED_OVERLAY_SCHEMA, envelope.schema
            ));
        }
        Ok(envelope.overlay)
    }
}

impl ExportSeed {
    /// The predeclared handles of the seed's arenas (shared, an `Arc` bump).
    pub fn universe(&self) -> Arc<Predeclared> {
        Arc::clone(&self.universe)
    }

    /// Number of packages present in the import cache (deps + unsafe if any).
    pub fn cached_import_count(&self) -> usize {
        self.import_cache.len()
    }

    /// Arena lengths after freeze — used as a cheap S0 fingerprint input for
    /// cross-run seed overlay reuse (Task 4). Identical lengths alone are not
    /// sufficient; callers must also hash [`Self::sorted_import_paths`].
    pub fn arena_lens(&self) -> (usize, usize, usize, usize) {
        (
            self.types.len(),
            self.objects.len(),
            self.scopes.len(),
            self.packages.len(),
        )
    }

    /// Frozen type arena (B-5 structural-dup measurement).
    pub fn types(&self) -> &TypeArena {
        &self.types
    }

    /// Sorted import-cache keys (deterministic; HashMap iteration order is not).
    pub fn sorted_import_paths(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.import_cache.keys().cloned().collect();
        keys.sort();
        keys
    }

    /// Fold one topological wave of independently-checked worker packages into
    /// this seed (R25).
    ///
    /// Every worker in `workers` was cloned from *this same* seed (via
    /// [`Checker::from_seed`]) before the wave ran, so each numbers its own
    /// allocations starting just past the seed's current length. We append the
    /// overlays back-to-back and shift each worker's own ids by the total length
    /// of the overlays merged ahead of it (`delta`); ids that point into the
    /// shared base (`<= base_len`) are left untouched. Ordering of `workers`
    /// must be deterministic (callers pass a stable, path-sorted wave) so the
    /// merged arena layout — and therefore all downstream findings — is
    /// reproducible.
    ///
    /// Correctness rests on wave independence: a wave never contains both a
    /// package and one of its dependencies, so a worker's overlay references
    /// only the shared base and its own overlay, never a sibling's.
    pub fn merge_wave(&mut self, workers: Vec<WorkerOverlays>) {
        // Base lengths are fixed for the whole wave (all workers cloned from the
        // seed as it was on entry); only the deltas accumulate.
        let ty_base = self.types.len() as u32;
        let ob_base = self.objects.len() as u32;
        let sc_base = self.scopes.len() as u32;
        let pk_base = self.packages.len() as u32;

        // Prefix sums of overlay lengths → per-worker Remapper deltas. Remaps
        // are independent across workers, so they run in parallel; only the
        // subsequent arena extend + import_cache insert must stay ordered.
        let mut prefixes: Vec<(u32, u32, u32, u32)> = Vec::with_capacity(workers.len());
        let (mut ty_delta, mut ob_delta, mut sc_delta, mut pk_delta) = (0u32, 0u32, 0u32, 0u32);
        for w in &workers {
            prefixes.push((ty_delta, ob_delta, sc_delta, pk_delta));
            ty_delta += w.types.len() as u32;
            ob_delta += w.objects.len() as u32;
            sc_delta += w.scopes.len() as u32;
            pk_delta += w.packages.len() as u32;
        }

        let remapped: Vec<WorkerOverlays> = workers
            .into_par_iter()
            .zip(prefixes)
            .map(|(mut w, (ty_d, ob_d, sc_d, pk_d))| {
                let r = Remapper {
                    ty_base,
                    ty_delta: ty_d,
                    ob_base,
                    ob_delta: ob_d,
                    sc_base,
                    sc_delta: sc_d,
                    pk_base,
                    pk_delta: pk_d,
                };
                for t in &mut w.types {
                    crate::merge::remap_type(t, &r);
                }
                for o in &mut w.objects {
                    crate::merge::remap_object(o, &r);
                }
                for s in &mut w.scopes {
                    crate::merge::remap_scope(s, &r);
                }
                for p in &mut w.packages {
                    crate::merge::remap_package(p, &r);
                }
                for (_path, id) in &mut w.cache_delta {
                    *id = r.pkg(*id);
                }
                w
            })
            .collect();

        for w in remapped {
            let WorkerOverlays {
                types,
                objects,
                scopes,
                packages,
                cache_delta,
            } = w;
            for (path, id) in cache_delta {
                Arc::make_mut(&mut self.import_cache).insert(path, id);
            }
            self.types.extend_base(types);
            self.objects.extend_base(objects);
            self.scopes.extend_base(scopes);
            self.packages.extend_base(packages);
        }

        // Accounting tripwire (debug/test builds): the seed must have grown by
        // exactly the merged overlays. A mismatch means the extend/delta math
        // drifted. Semantic remap completeness is covered by the regress gate.
        debug_assert_eq!(self.types.len(), (ty_base + ty_delta) as usize);
        debug_assert_eq!(self.objects.len(), (ob_base + ob_delta) as usize);
        debug_assert_eq!(self.scopes.len(), (sc_base + sc_delta) as usize);
        debug_assert_eq!(self.packages.len(), (pk_base + pk_delta) as usize);
    }
}

impl Checker {
    /// Create a fresh checker. Takes ownership of a freshly-built universe
    /// (arenas + predeclared tables) and allocates an (initially empty)
    /// package to check.
    ///
    /// Equivalent to `NewChecker` (`check.go`), but it also seeds the arenas
    /// from [`init_universe_full`]. The package path/name start empty and are
    /// set from the package clause during object collection (chunk 22).
    pub fn new(conf: Config) -> Checker {
        let mut u = init_universe_full();

        // Pull the predeclared handles out first (all Copy, or moved).
        let mut typ = u.typ.to_vec();
        typ.push(crate::basic::lookup_rune(&u.type_arena).expect("universe defines rune"));
        let universe_scope = u.universe_scope;
        let unsafe_pkg = u.unsafe_pkg;
        let universe_error = u.error;
        let universe_any = u.any;
        let universe_comparable = u.comparable;
        let universe_nil = u.nil;
        let builtins = std::mem::take(&mut u.builtins);

        // Move the arenas out of the universe (partial move; Universe has no
        // Drop impl, so this is allowed). Only `scopes`/`packages` are mutated
        // here (to allocate the package); `types`/`objects` are moved as-is.
        let types = u.type_arena;
        let objects = u.object_arena;
        let mut scopes = u.scope_arena;
        let mut packages = u.package_arena;

        // Allocate the package being checked, parented at the universe scope.
        let pkg = new_package(&mut packages, &mut scopes, universe_scope, "", "");

        Checker {
            types,
            objects,
            scopes,
            packages,
            typ,
            universe_scope,
            unsafe_pkg,
            universe_error,
            universe_any,
            universe_comparable,
            universe_nil,
            builtins,
            conf,
            importer: None,
            import_cache: Arc::new(HashMap::default()),
            sources: HashMap::default(),
            broken_imports: HashMap::default(),
            fake_packages: crate::hash::HashSet::default(),
            importing: Vec::new(),
            ctxt: Context::new(),
            instance_methods: HashMap::default(),
            pkg,
            info: Info::default(),
            next_id: 1,
            errors: Vec::new(),
            branch_errors: false,
            first_err: None,
            files: Vec::new(),
            syntax: crate::syntax_index::SyntaxIndex::default(),
            used_vars: crate::hash::HashSet::default(),
            imports: Vec::new(),
            used_pkg_names: crate::hash::HashSet::default(),
            dot_imported: HashMap::default(),
            untyped: crate::hash::HashMap::default(),
            obj_map: HashMap::default(),
            obj_list: Vec::new(),
            methods: HashMap::default(),
            delayed: Vec::new(),
            obj_path: Vec::new(),
            probe_head: None,
            decl_done: crate::hash::HashSet::default(),
            var_size_path: Vec::new(),
            var_size: HashMap::default(),
            pending_underlying: HashMap::default(),
            env: Environment::default(),
            mono: crate::mono::MonoGraph::default(),
            ignore_func_bodies: false,
            record_info: true,
            recvold: HashMap::default(),
        }
    }

    /// Install the [`Importer`](crate::importer::Importer) used to resolve
    /// non-`unsafe` import paths. (Go sets this via `Config.Importer`; here it
    /// lives on the checker so `Config` stays a plain data struct.)
    pub fn set_importer(&mut self, importer: Box<dyn crate::importer::Importer>) {
        self.importer = Some(importer);
    }

    /// Snapshot arenas + import cache after preloading export data, for reuse
    /// across parallel package checks (R24.3).
    ///
    /// The captured package under check (`self.pkg`) is intentionally *not*
    /// reused — each [`Self::from_seed`] allocates a fresh package.
    pub fn capture_export_seed(mut self) -> ExportSeed {
        // Freeze in place so seed capture does not deep-clone overlay arenas
        // (which would briefly double peak RSS during hybrid seed build).
        self.types.freeze();
        self.objects.freeze();
        self.scopes.freeze();
        self.packages.freeze();
        ExportSeed {
            types: self.types,
            objects: self.objects,
            scopes: self.scopes,
            universe: Arc::new(Predeclared {
                typ: self.typ,
                universe_scope: self.universe_scope,
                unsafe_pkg: self.unsafe_pkg,
                universe_error: self.universe_error,
                universe_any: self.universe_any,
                universe_comparable: self.universe_comparable,
                universe_nil: self.universe_nil,
                builtins: self.builtins,
            }),
            packages: self.packages,
            import_cache: self.import_cache,
        }
    }

    /// Extract a finished worker's own arena allocations for merging into a
    /// shared seed (R25 wave-parallel seed build).
    ///
    /// The worker was cloned from a shared frozen seed via [`Self::from_seed`],
    /// so its four arenas are `{ shared base, private overlay }`; we keep only
    /// the overlays (the worker's own contribution) and drop the base — which is
    /// the seed we cloned from (and may be a diverged copy-on-write copy if the
    /// worker touched a base element's lazy cache; that mutation is idempotent
    /// and recomputed later). `own_path`/`own_pkg` are this package's import path
    /// and the (worker-local) package id it allocated, forming the single new
    /// import-cache entry the worker added; the id is relocated during merge.
    pub fn into_worker_overlays(self, own_path: String, own_pkg: PackageId) -> WorkerOverlays {
        WorkerOverlays {
            types: self.types.into_overlay(),
            objects: self.objects.into_overlay(),
            scopes: self.scopes.into_overlay(),
            packages: self.packages.into_overlay(),
            cache_delta: vec![(own_path, own_pkg)],
        }
    }

    /// Build a checker from a shared [`ExportSeed`], skipping re-decode of the
    /// preloaded dependency graph.
    pub fn from_seed(seed: &ExportSeed, conf: Config) -> Checker {
        // Share the seed's frozen bases (Arc bumps); the checker appends this
        // package's own types/objects/scopes/packages into private overlays.
        Self::from_parts(
            seed.types.shared_clone(),
            seed.objects.shared_clone(),
            seed.scopes.shared_clone(),
            seed.packages.shared_clone(),
            &seed.universe,
            Arc::clone(&seed.import_cache),
            conf,
        )
    }

    /// The predeclared handles of this checker's arenas, for
    /// [`Self::reopen`].
    pub fn universe(&self) -> Predeclared {
        Predeclared {
            typ: self.typ.clone(),
            universe_scope: self.universe_scope,
            unsafe_pkg: self.unsafe_pkg,
            universe_error: self.universe_error,
            universe_any: self.universe_any,
            universe_comparable: self.universe_comparable,
            universe_nil: self.universe_nil,
            builtins: self.builtins.clone(),
        }
    }

    /// A checker over the arenas of a finished check (types, objects, scopes
    /// and packages it left behind, e.g. a package's `TypecheckArtifacts`),
    /// checking a new package in them.
    ///
    /// The arenas are cloned by the caller (their overlays are `Arc`s, so the
    /// clone is cheap and copy-on-write); `universe` must be the one those
    /// arenas were built with. There is no importer: an import path resolves
    /// only when `import_cache` has it, and any other path is left unbound.
    /// This is how revive's own type check — whose importer resolves the
    /// standard library and nothing else — is replayed (`guff-revive`).
    pub fn reopen(
        types: TypeArena,
        objects: ObjectArena,
        scopes: ScopeArena,
        packages: PackageArena,
        universe: &Predeclared,
        import_cache: HashMap<String, PackageId>,
        conf: Config,
    ) -> Checker {
        Self::from_parts(
            types,
            objects,
            scopes,
            packages,
            universe,
            Arc::new(import_cache),
            conf,
        )
    }

    fn from_parts(
        types: TypeArena,
        objects: ObjectArena,
        mut scopes: ScopeArena,
        mut packages: PackageArena,
        u: &Predeclared,
        import_cache: Arc<HashMap<String, PackageId>>,
        conf: Config,
    ) -> Checker {
        let pkg = new_package(&mut packages, &mut scopes, u.universe_scope, "", "");
        Checker {
            types,
            objects,
            scopes,
            packages,
            typ: u.typ.clone(),
            universe_scope: u.universe_scope,
            unsafe_pkg: u.unsafe_pkg,
            universe_error: u.universe_error,
            universe_any: u.universe_any,
            universe_comparable: u.universe_comparable,
            universe_nil: u.universe_nil,
            builtins: u.builtins.clone(),
            conf,
            importer: None,
            import_cache,
            sources: HashMap::default(),
            broken_imports: HashMap::default(),
            fake_packages: crate::hash::HashSet::default(),
            importing: Vec::new(),
            ctxt: Context::new(),
            instance_methods: HashMap::default(),
            pkg,
            info: Info::default(),
            next_id: 1,
            errors: Vec::new(),
            branch_errors: false,
            first_err: None,
            files: Vec::new(),
            syntax: crate::syntax_index::SyntaxIndex::default(),
            used_vars: crate::hash::HashSet::default(),
            imports: Vec::new(),
            used_pkg_names: crate::hash::HashSet::default(),
            dot_imported: HashMap::default(),
            untyped: crate::hash::HashMap::default(),
            obj_map: HashMap::default(),
            obj_list: Vec::new(),
            methods: HashMap::default(),
            delayed: Vec::new(),
            obj_path: Vec::new(),
            probe_head: None,
            decl_done: crate::hash::HashSet::default(),
            var_size_path: Vec::new(),
            var_size: HashMap::default(),
            pending_underlying: HashMap::default(),
            env: Environment::default(),
            mono: crate::mono::MonoGraph::default(),
            // A from_seed checker always checks a *target* package fully.
            ignore_func_bodies: false,
            record_info: true,
            recvold: HashMap::default(),
        }
    }

    /// Enable/disable skipping of function and method bodies
    /// (`Config.IgnoreFuncBodies`). See the field docs on [`Checker`].
    pub fn set_ignore_func_bodies(&mut self, ignore: bool) {
        self.ignore_func_bodies = ignore;
    }

    /// Enable/disable writing into [`Info`] (Go: nil `Info` maps). Seed workers
    /// that only keep arena overlays should disable this.
    pub fn set_record_info(&mut self, record: bool) {
        self.record_info = record;
    }

    /// Borrow an expression from [`Self::files`] by stamped id.
    ///
    /// # Safety of the lifetime
    /// The returned reference points into `self.files`. Callers must not
    /// mutate `files` / `syntax` while it is live. Typecheck never mutates the
    /// AST after `collect_objects`, so this is sound for checker internals.
    pub(crate) fn expr_ref(&self, id: guff::NodeId) -> &guff::ast::Expr {
        let e = self
            .syntax
            .expr(id)
            .unwrap_or_else(|| panic!("syntax index missing expr id {}", id.as_u32()));
        unsafe { &*(e as *const guff::ast::Expr) }
    }

    pub(crate) fn type_spec_ref(&self, id: guff::NodeId) -> &guff::ast::TypeSpec {
        let ts = self
            .syntax
            .type_spec(id)
            .unwrap_or_else(|| panic!("syntax index missing TypeSpec id {}", id.as_u32()));
        unsafe { &*(ts as *const guff::ast::TypeSpec) }
    }

    pub(crate) fn func_decl_ref(&self, id: guff::NodeId) -> &guff::ast::FuncDecl {
        let fd = self
            .syntax
            .func_decl(id)
            .unwrap_or_else(|| panic!("syntax index missing FuncDecl id {}", id.as_u32()));
        unsafe { &*(fd as *const guff::ast::FuncDecl) }
    }

    pub(crate) fn block_ref(&self, id: guff::NodeId) -> &guff::ast::BlockStmt {
        let b = self
            .syntax
            .block(id)
            .unwrap_or_else(|| panic!("syntax index missing BlockStmt id {}", id.as_u32()));
        unsafe { &*(b as *const guff::ast::BlockStmt) }
    }

    /// Register the source files of a dependency package under its import path.
    /// When the checked package (or a transitive dependency) imports `path`, the
    /// checker type-checks these files into the shared arenas and uses the
    /// resulting package. This built-in source importer takes precedence over
    /// any [`Importer`](crate::importer::Importer) installed via
    /// [`set_importer`](Self::set_importer).
    pub fn add_dependency_source(
        &mut self,
        path: impl Into<String>,
        files: Vec<guff::ast::File>,
    ) {
        self.sources.insert(path.into(), files);
    }

    /// Type-check a dependency package from its registered source files,
    /// recursively (its own imports resolve the same way), into the shared
    /// arenas. Per-package checker state is saved and restored around the nested
    /// run so the enclosing package's in-progress check is unaffected; any
    /// diagnostics found in the dependency are appended to `self.errors`.
    /// Returns `None` on an import cycle.
    fn check_dependency(
        &mut self,
        path: &str,
        files: Vec<guff::ast::File>,
    ) -> Option<PackageId> {
        // Import-cycle guard: if `path` is already being checked, bail.
        if self.importing.iter().any(|p| p == path) {
            return None;
        }
        self.importing.push(path.to_string());

        // Allocate the dependency's package and swap in fresh per-package state.
        let dep_pkg = new_package(
            &mut self.packages,
            &mut self.scopes,
            self.universe_scope,
            path,
            "",
        );
        let saved_pkg = std::mem::replace(&mut self.pkg, dep_pkg);
        let saved_info = std::mem::take(&mut self.info);
        let saved_files = std::mem::take(&mut self.files);
        let saved_syntax = std::mem::take(&mut self.syntax);
        let saved_used = std::mem::take(&mut self.used_vars);
        let saved_imports = std::mem::take(&mut self.imports);
        let saved_used_pkg_names = std::mem::take(&mut self.used_pkg_names);
        let saved_dot_imported = std::mem::take(&mut self.dot_imported);
        let saved_untyped = std::mem::take(&mut self.untyped);
        let saved_obj_map = std::mem::take(&mut self.obj_map);
        let saved_obj_list = std::mem::take(&mut self.obj_list);
        let saved_methods = std::mem::take(&mut self.methods);
        let saved_delayed = std::mem::take(&mut self.delayed);
        let saved_obj_path = std::mem::take(&mut self.obj_path);
        let saved_env = std::mem::take(&mut self.env);
        let saved_mono = std::mem::take(&mut self.mono);
        let saved_errors = std::mem::take(&mut self.errors);
        let saved_first_err = self.first_err.take();

        // Cache before the recursive run so a diamond dependency resolves to the
        // same package (and a cycle back to us hits the `importing` guard).
        Arc::make_mut(&mut self.import_cache).insert(path.to_string(), dep_pkg);

        self.check_files(files);

        // Collect the dependency's diagnostics, then restore the caller's state.
        let dep_errors = std::mem::replace(&mut self.errors, saved_errors);
        self.pkg = saved_pkg;
        self.info = saved_info;
        self.files = saved_files;
        self.syntax = saved_syntax;
        self.used_vars = saved_used;
        self.imports = saved_imports;
        self.used_pkg_names = saved_used_pkg_names;
        self.dot_imported = saved_dot_imported;
        self.untyped = saved_untyped;
        self.obj_map = saved_obj_map;
        self.obj_list = saved_obj_list;
        self.methods = saved_methods;
        self.delayed = saved_delayed;
        self.obj_path = saved_obj_path;
        self.env = saved_env;
        self.mono = saved_mono;
        // Surface dependency diagnostics alongside the caller's.
        // A dependency is its own go/types `Checker`: its errors do not make
        // the caller's later follow-on messages droppable (`report`).
        self.errors.extend(dep_errors);
        self.first_err = saved_first_err;

        self.importing.pop();
        Some(dep_pkg)
    }

    /// Preload a dependency package into the checker's arenas (typically from
    /// export data via the installed [`Importer`](crate::importer::Importer)).
    /// Used by `guff-packages` to load transitive dependencies before
    /// type-checking an initial package.
    pub fn preload_import(&mut self, path: &str) -> Option<PackageId> {
        self.import_package(path)
    }

    /// The fake package bound to an import of `path` that fails, reported at
    /// `pos` the first time. `None` when the import does not fail.
    ///
    /// Equivalent to the `err != nil` branch of `Checker.importPackage`. The
    /// name is a guess from the path, as there: `gopkg.in/yaml.v3` is `yaml.v3`,
    /// so `yaml.F` is undefined.
    pub(crate) fn import_broken(&mut self, pos: u32, path: &str) -> Option<PackageId> {
        let reason = self.broken_imports.get(path)?;
        let cached = self.import_cache.get(path).copied();
        if let Some(pkg) = cached.filter(|pkg| self.fake_packages.contains(pkg)) {
            return Some(pkg);
        }
        let msg = format!("could not import {path} ({reason})");
        self.error(pos, guff_types_errors::Code::BrokenImport, msg);
        let name = path.strip_suffix('/').unwrap_or(path);
        let name = name.rsplit('/').next().unwrap_or(name);
        let pkg = new_package(&mut self.packages, &mut self.scopes, self.universe_scope, path, name);
        self.fake_packages.insert(pkg);
        Arc::make_mut(&mut self.import_cache).insert(path.to_string(), pkg);
        Some(pkg)
    }

    /// Resolve an import path to a package, allocating it into the checker's
    /// arenas on first use and caching it by path. `unsafe` is resolved
    /// directly; every other path goes through the installed
    /// [`Importer`](crate::importer::Importer). Returns `None` when there is no
    /// importer or it cannot resolve the path.
    pub(crate) fn import_package(&mut self, path: &str) -> Option<PackageId> {
        if path == "unsafe" {
            return Some(self.unsafe_pkg);
        }
        if path == "C" {
            if !self.conf.fake_import_c {
                return None;
            }
            if let Some(&pkg) = self.import_cache.get(path) {
                return Some(pkg);
            }
            let pkg = new_package(
                &mut self.packages,
                &mut self.scopes,
                self.universe_scope,
                "C",
                "C",
            );
            self.packages.get_mut(pkg).mark_complete();
            Arc::make_mut(&mut self.import_cache).insert(path.to_string(), pkg);
            return Some(pkg);
        }
        if let Some(&pkg) = self.import_cache.get(path) {
            return Some(pkg);
        }
        // Built-in source importer: if the path's source is registered, check it
        // recursively (this takes precedence over the pluggable importer).
        // Take ownership so the AST is not retained in `sources` after type-check
        // (hybrid seed otherwise doubles peak RSS by keeping both the map entry
        // and the in-flight `files` Vec during `check_dependency`).
        if let Some(files) = self.sources.remove(path) {
            return self.check_dependency(path, files);
        }
        // Take the importer out so its `import` call can borrow the arenas
        // (disjoint fields) without also borrowing `self.importer`.
        let mut importer = self.importer.take()?;
        let mut ctx = crate::importer::ImportCtx {
            types: &mut self.types,
            objects: &mut self.objects,
            scopes: &mut self.scopes,
            packages: &mut self.packages,
            universe_scope: self.universe_scope,
        };
        let result = importer.import(&mut ctx, path);
        self.importer = Some(importer);
        if let Some(pkg) = result {
            Arc::make_mut(&mut self.import_cache).insert(path.to_string(), pkg);
        }
        result
    }

    /// The predeclared `Typ[Invalid]` type.
    pub fn invalid_type(&self) -> TypeId {
        self.typ[BasicKind::Invalid as usize]
    }

    /// A predeclared `Basic` type by kind (e.g. `self.basic(BasicKind::Int)`).
    pub fn basic(&self, kind: BasicKind) -> TypeId {
        self.typ[kind as usize]
    }

    /// Push `f` onto the stack of actions to run later (at the end of the
    /// current statement, or before a local const/var enters scope).
    ///
    /// Equivalent to `Checker.later`. The action captures the effective Go
    /// version at queue time.
    pub fn later<F>(&mut self, f: F)
    where
        F: FnOnce(&mut Checker) + 'static,
    {
        let version = self.env.version.clone();
        self.delayed.push(Action {
            version,
            f: Box::new(f),
        });
    }

    /// Run delayed actions in `self.delayed[top..]`, in FIFO order. Actions
    /// may append further actions, which are also processed (the loop tracks
    /// the growing length). Afterwards the segment is truncated back to `top`.
    ///
    /// Equivalent to `Checker.processDelayed`.
    pub fn process_delayed(&mut self, top: usize) {
        let saved_version = self.env.version.clone();
        let mut i = top;
        while i < self.delayed.len() {
            // Take the closure out (leaving a no-op behind) so we can call it
            // without holding a borrow on `self.delayed`.
            let version = self.delayed[i].version.clone();
            let noop: Box<dyn FnOnce(&mut Checker)> = Box::new(|_: &mut Checker| {});
            let f = std::mem::replace(&mut self.delayed[i].f, noop);
            self.env.version = version; // re-establish captured version
            f(self); // may append to self.delayed
            i += 1;
        }
        assert!(top <= self.delayed.len(), "delayed stack must not shrink");
        self.delayed.truncate(top);
        self.env.version = saved_version;
    }

    /// Type-check `files` as the package being checked.
    ///
    /// Equivalent to `Checker.checkFiles` (the acyclic core): collect objects,
    /// sort them, type-check all package objects, then run delayed actions
    /// (function bodies). Marks the package complete.
    ///
    /// **Deferred**: `initFiles` multi-file version reconciliation (a later
    /// chunk). Returns nothing; errors accumulate in
    /// `self.errors`.
    pub fn check_files(&mut self, files: Vec<guff::ast::File>) {
        let _positions = crate::util::PositionsGuard::new(self.conf.go_types_positions);
        let first_type = self.types.len() + 1;
        self.files = files;
        self.collect_objects();
        self.sort_objects();
        self.direct_cycles(); // report direct name-chain type cycles (cycles.go)
        self.package_objects();
        self.process_delayed(0); // includes all function bodies (once stmt.go lands)
        self.cleanup(first_type);
        self.record_untyped(); // flush still-untyped expressions into Info.Types
        // init_order only fills Info.init_order (+ soft cycle errors). Seed
        // workers discard Info, so skip the graph walk when not recording.
        if self.record_info {
            self.init_order();
        }
        self.unused_imports(); // report imports never referred to (resolver.go)

        // Detect unbounded recursive instantiation (non-monomorphizable
        // packages). Go only runs this when no error has been reported yet.
        if self.first_err.is_none() {
            self.monomorph();
        }
        self.report_branches();

        // Record the package's directly imported packages (Go:
        // `Package.Imports()`). Decoded (export-data) packages get this from
        // `ureader`; a source-checked package sets it here from its import
        // PkgNames. SSA uses it to walk the transitive import closure instead of
        // scanning the whole (seed-inflated) object arena.
        let mut import_ids: Vec<PackageId> = Vec::new();
        let mut seen_imports: crate::hash::HashSet<PackageId> =
            crate::hash::HashSet::default();
        for &obj in &self.imports {
            if let crate::arena::ObjectData::PkgName(p) = self.objects.get(obj) {
                let imported = p.imported();
                if seen_imports.insert(imported) {
                    import_ids.push(imported);
                }
            }
        }
        self.packages.get_mut(self.pkg).set_imports(import_ids);

        let go_version = self.conf.go_version.clone();
        let pkg = self.packages.get_mut(self.pkg);
        pkg.set_go_version(go_version);
        pkg.mark_complete();
    }

    /// Give every type parameter made since `first_type` its constraint
    /// interface.
    ///
    /// Equivalent to `Checker.cleanup` as far as `TypeParam.cleanup` goes,
    /// which calls `iface()`: a constraint that is not an interface
    /// (`[P int]`) is replaced by the implicit interface around it, and the
    /// type set is computed. During checking that happens on first use, so
    /// without this pass the bound of a type parameter that nothing
    /// instantiates or operates on stays `int`, and an analyzer (which cannot
    /// mutate the arena) finds neither the interface nor its type set.
    ///
    /// Go keeps a list of the types to clean up. Here the types the package
    /// allocated are walked instead, which also reaches the copies made by
    /// `rename_tparams` and by substituting a generic method.
    fn cleanup(&mut self, first_type: usize) {
        // Wrapping a bound appends interfaces, never type parameters.
        for i in first_type..=self.types.len() {
            let id = TypeId::from_index(i);
            let crate::arena::TypeData::TypeParam(tp) = self.types.get(id) else {
                continue;
            };
            let Some(bound) = tp.constraint() else {
                continue;
            };
            // A bound whose own underlying was never settled (an instance that
            // expands without end) says nothing about being an interface.
            if matches!(
                self.types.get(bound.underlying(&self.types)),
                crate::arena::TypeData::Named(_)
                    | crate::arena::TypeData::Alias(_)
                    | crate::arena::TypeData::TypeParam(_)
            ) {
                continue;
            }
            crate::typeparam::type_param_iface(
                &mut self.types,
                &self.objects,
                &self.packages,
                id,
            );
        }
    }

    /// Fill in the underlying of generic instances that were created before
    /// their origin's right-hand side existed.
    ///
    /// `new_named_instance` expands `orig.from_rhs` by substitution, and in a
    /// reference cycle that field is still empty at the moment the instance is
    /// made:
    ///
    /// ```go
    /// type TaskFunc[T any, U any] func(ctx context.Context, t *Task, args T) (U, error)
    /// type Task struct{ taskFunction TaskFunc[any, any] }
    /// ```
    ///
    /// Resolving `TaskFunc`'s own right-hand side reaches `*Task`, whose field
    /// instantiates `TaskFunc[any, any]` — and `TaskFunc` has no right-hand
    /// side yet, so the instance is left with **no underlying at all**. It is
    /// then neither assignable from a matching func literal nor callable, and
    /// scaleway-cli's `internal/tasks` was ill-typed for exactly that: a whole
    /// package guff analysed not at all.
    ///
    /// go/types has no such window — `Named.underlying` is computed on demand
    /// by `resolve()`. guff expands eagerly, so the instances that lost the
    /// race are filled in here: as soon as the declaration they lost it to is
    /// done, and once more after every package-level type is resolved, before
    /// any constant, variable or function body is checked. Looks only at the
    /// types from `first` on.
    pub(crate) fn resolve_deferred_instances(&mut self, first: TypeId) {
        // Substituting may itself create instances, so repeat until nothing
        // changes. The bound is a guard against a pathological cycle, not an
        // expected limit — one pass settles every case measured.
        for _ in 0..8 {
            let mut pending: Vec<(TypeId, TypeId, Vec<TypeId>)> = Vec::new();
            debug_assert!(
                self.types
                    .instances_without_underlying(first)
                    .eq((first.index()..=self.types.len()).map(TypeId::from_index).filter(|&id| {
                        matches!(self.types.get(id), crate::arena::TypeData::Named(n)
                            if n.underlying().is_none() && n.is_instance())
                    })),
                "the arena lost track of a base instance without an underlying"
            );
            for id in self.types.instances_without_underlying(first) {
                if self.ctxt.unexpanded.contains(&id) {
                    continue;
                }
                let crate::arena::TypeData::Named(n) = self.types.get(id) else {
                    continue;
                };
                let Some(inst) = n.instance() else {
                    continue;
                };
                let (orig, targs) = (inst.orig, inst.targs.list().to_vec());
                let crate::arena::TypeData::Named(o) = self.types.get(orig) else {
                    continue;
                };
                // Still unresolved, or an origin whose right-hand side is
                // itself a Named (`type A[P] B[P]`) — `TypeId::underlying`
                // re-dispatches for the latter, so leave it alone.
                let Some(rhs) = o.from_rhs() else {
                    continue;
                };
                let tparams: Vec<TypeId> = o
                    .tparams
                    .as_ref()
                    .map(|l| l.list().to_vec())
                    .unwrap_or_default();
                if tparams.len() != targs.len() {
                    continue;
                }
                pending.push((id, rhs, tparams));
            }
            if pending.is_empty() {
                return;
            }
            let mut changed = false;
            for (id, rhs, tparams) in pending {
                let targs = match self.types.get(id) {
                    crate::arena::TypeData::Named(n) => match n.instance() {
                        Some(inst) => inst.targs.list().to_vec(),
                        None => continue,
                    },
                    _ => continue,
                };
                let orig = crate::named::named_origin(&self.types, id);
                // Expanded by now as part of another one.
                if crate::named::named_underlying(&self.types, id).is_some() {
                    changed = true;
                    continue;
                }
                crate::instantiate::expand_named(
                    &mut self.types,
                    &mut self.objects,
                    &mut self.ctxt,
                    id,
                    orig,
                    rhs,
                    tparams,
                    targs,
                );
                changed |= crate::named::named_underlying(&self.types, id).is_some();
                // (An endless expansion stops somewhere; the next pass does
                // not take it up again, see `unexpanded` above.)
            }
            if !changed {
                return;
            }
        }
    }

    /// Report imported packages that are never referred to.
    ///
    /// Equivalent to `Checker.unusedImports` + `errorUnusedPkg`
    /// (resolver.go). Blank (`_`) and dot (`.`) imports are never bound
    /// (deferred, D16), so they never enter `self.imports` and are correctly
    /// never reported. Go skips this entirely when function bodies are not
    /// checked (`IgnoreFuncBodies`); we match that.
    /// A soft error is used to match Go's `softErrorf` (checking continues).
    fn unused_imports(&mut self) {
        // If function bodies are not checked, packages' uses are likely missing.
        if self.ignore_func_bodies {
            return;
        }
        // Snapshot (pos, path, name) for each unused import before reporting to
        // avoid borrowing `self` while iterating `self.imports`.
        let unused: Vec<(u32, String, String)> = self
            .imports
            .iter()
            .filter(|obj| !self.used_pkg_names.contains(obj))
            .filter_map(|&obj| match self.objects.get(obj) {
                // A blank import (`_`) is intentionally unused — skip it.
                crate::arena::ObjectData::PkgName(p) if p.name() != "_" => {
                    let path = self.packages.get(p.imported()).path().to_string();
                    Some((obj.pos(&self.objects), path, p.name().to_string()))
                }
                _ => None,
            })
            .collect();

        for (pos, path, name) in unused {
            // Show the local name only if it differs from the final path
            // element (a renamed import, or an unconventional package name).
            let elem = path.rsplit('/').next().unwrap_or(path.as_str());
            let msg = if name.is_empty() || name == "." || name == elem {
                format!("{:?} imported and not used", path)
            } else {
                format!("{:?} imported as {} and not used", path, name)
            };
            self.error(pos, guff_types_errors::Code::UnusedImport, msg);
        }
    }

    /// If `name` resolved in `scope` to a dot-imported object, mark that
    /// import's `PkgName` as used so it is not reported as unused. Called
    /// wherever a bare identifier resolves to an object (Go marks
    /// `usedPkgNames` via `dotImportMap` in `expr.go`/`typexpr.go`).
    pub fn mark_dot_import_use(&mut self, scope: Option<crate::arena::ScopeId>, name: &str) {
        if self.dot_imported.is_empty() {
            return;
        }
        let Some(scope) = scope else {
            return;
        };
        if let Some(&pname) = self.dot_imported.get(&(scope, name.to_string())) {
            self.used_pkg_names.insert(pname);
        }
    }

    /// Push `obj` onto the object-dependency path (for cycle reporting).
    ///
    /// Equivalent to `Checker.push` (the `objPathIdx` map is deferred until a
    /// cycle check needs it).
    pub fn push(&mut self, obj: ObjectId) {
        self.obj_path.push(obj);
    }

    /// Pop the most-recently-pushed object off the dependency path.
    ///
    /// Equivalent to `Checker.pop`.
    pub fn pop(&mut self) -> Option<ObjectId> {
        self.obj_path.pop()
    }

    /// Add the dependency edge `check.decl -> to` if `check.decl` exists and
    /// `to` is a package-level object (in `obj_map`).
    ///
    /// Equivalent to `Checker.addDeclDep` (`check.go`). Called when an
    /// identifier in a package-level init expression (or function body) denotes
    /// a constant, variable, or function — these edges drive `init_order`.
    pub fn add_decl_dep(&mut self, to: ObjectId) {
        let from = match self.env.decl {
            Some(f) => f,
            None => return, // not in a package-level init expression
        };
        if !self.obj_map.contains_key(&to) {
            return; // `to` is not a package-level object
        }
        if let Some(d) = self.obj_map.get_mut(&from) {
            d.add_dep(to);
        }
    }
}

#[cfg(test)]
mod seed_persistence_tests {
    use super::{EncodeEnvelope, WorkerOverlays, SEED_OVERLAY_SCHEMA};

    /// A minimal (empty) overlay — no allocations of any kind, matching what
    /// a worker that touched nothing new (e.g. a pure re-export) would
    /// produce.
    fn empty_overlay() -> WorkerOverlays {
        WorkerOverlays {
            types: Vec::new(),
            objects: Vec::new(),
            scopes: Vec::new(),
            packages: Vec::new(),
            cache_delta: Vec::new(),
        }
    }

    #[test]
    fn encode_decode_roundtrip_empty() {
        let overlay = empty_overlay();
        let bytes = overlay.encode().expect("encode should succeed");
        let decoded = WorkerOverlays::decode(&bytes).expect("decode should succeed");
        assert_eq!(decoded.types.len(), 0);
        assert_eq!(decoded.objects.len(), 0);
        assert_eq!(decoded.scopes.len(), 0);
        assert_eq!(decoded.packages.len(), 0);
        assert_eq!(decoded.cache_delta.len(), 0);
    }

    #[test]
    fn encode_decode_roundtrip_with_cache_delta() {
        // `cache_delta` carries a worker-local `PackageId`; round-trip it
        // through a fresh checker so we exercise the arena-backed types too.
        let checker = super::Checker::new(crate::api::Config::default());
        let pkg = checker.pkg;
        let overlay = checker.into_worker_overlays("example.com/pkg".to_string(), pkg);

        let bytes = overlay.encode().expect("encode should succeed");
        let decoded = WorkerOverlays::decode(&bytes).expect("decode should succeed");

        assert_eq!(decoded.cache_delta.len(), 1);
        assert_eq!(decoded.cache_delta[0].0, "example.com/pkg");
        assert_eq!(decoded.cache_delta[0].1, pkg);
    }

    #[test]
    fn decode_rejects_schema_mismatch() {
        let overlay = empty_overlay();
        // Hand-encode with a schema tag that doesn't match the current one,
        // bypassing `WorkerOverlays::encode` (which always writes the current
        // schema) to simulate an old/foreign blob.
        let stale_schema = SEED_OVERLAY_SCHEMA + 1;
        let envelope = EncodeEnvelope {
            schema: stale_schema,
            overlay: &overlay,
        };
        let bytes = bincode::serialize(&envelope).expect("encode should succeed");

        let err = WorkerOverlays::decode(&bytes).expect_err("schema mismatch must be rejected");
        assert!(err.contains("schema mismatch"), "unexpected error: {err}");
    }

    #[test]
    fn decode_rejects_corrupt_bytes() {
        let err = WorkerOverlays::decode(&[0xff, 0x00, 0x01, 0x02])
            .expect_err("corrupt bytes must be rejected");
        assert!(!err.is_empty());
    }
}

/// [`TypeArena::instances_without_underlying`] answers for the base from a
/// list kept as the base grows; these compare it with a walk of every type
/// over each way a base comes about.
#[cfg(test)]
mod open_instance_tests {
    use super::{Checker, WorkerOverlays};
    use crate::api::Config;
    use crate::arena::{TypeArena, TypeData, TypeId};

    /// Instances that lead to ever larger ones: the expansion is cut short, and
    /// those it stops at keep no underlying.
    const OPEN: &str = "package p\n\
        type E[P any] struct{ next *E[[]P] }\n\
        var e E[int]\n";
    const OPEN_MAP: &str = "package p\n\
        type M[K comparable, V any] struct{ next *M[K, map[K]V] }\n\
        var m M[string, int]\n";
    const CLOSED: &str = "package p\n\
        type B[P any] struct{ v P }\n\
        type S struct{ b B[int] }\n";

    fn check(mut c: Checker, src: &str) -> Checker {
        let fset = guff::FileSet::new();
        let file = guff::parser::parse_file(&fset, "p.go", src.as_bytes(), guff::parser::Mode::NONE)
            .expect("parse should succeed");
        c.check_files(vec![file]);
        c
    }

    fn walk(types: &TypeArena) -> Vec<TypeId> {
        (1..=types.len())
            .map(TypeId::from_index)
            .filter(|&id| {
                matches!(types.get(id), TypeData::Named(n)
                    if n.underlying().is_none() && n.instance().is_some())
            })
            .collect()
    }

    fn listed(types: &TypeArena) -> Vec<TypeId> {
        types.instances_without_underlying(TypeId::from_index(1)).collect()
    }

    fn overlay(c: Checker, path: &str) -> WorkerOverlays {
        let pkg = c.pkg;
        c.into_worker_overlays(path.to_string(), pkg)
    }

    #[test]
    fn freezing_keeps_the_open_instances() {
        for (src, open) in [(OPEN, true), (OPEN_MAP, true), (CLOSED, false)] {
            let mut types = check(Checker::new(Config::default()), src).types;
            let before = walk(&types);
            assert_eq!(!before.is_empty(), open, "{src}");
            assert_eq!(listed(&types), before);
            types.freeze();
            assert_eq!(listed(&types), before);
            types.freeze();
            assert_eq!(listed(&types), before, "a second freeze adds nothing");
        }
    }

    #[test]
    fn merged_waves_and_their_clones_list_what_a_walk_finds() {
        let mut seed = Checker::new(Config::default()).capture_export_seed();
        assert_eq!(listed(&seed.types), []);
        let mut last = 0;
        for wave in [[OPEN, CLOSED], [OPEN_MAP, OPEN]] {
            let workers = wave
                .iter()
                .enumerate()
                .map(|(i, src)| {
                    let c = check(Checker::from_seed(&seed, Config::default()), src);
                    assert_eq!(listed(&c.types), walk(&c.types));
                    overlay(c, &format!("example.com/{i}"))
                })
                .collect();
            seed.merge_wave(workers);
            let open = walk(&seed.types);
            assert!(open.len() > last, "each wave leaves some open");
            assert_eq!(listed(&seed.types), open);
            last = open.len();
        }
    }

    /// Filling in a base instance happens in the reader's private patch: that
    /// reader stops listing it, the others do not.
    #[test]
    fn an_instance_filled_in_by_a_patch_is_no_longer_listed() {
        let mut c = check(Checker::new(Config::default()), OPEN);
        let int = c.typ[crate::basic::BasicKind::Int as usize];
        c.types.freeze();
        let open = walk(&c.types);
        let mut child = c.types.shared_clone();
        crate::named::set_underlying(&mut child, open[0], int);
        assert_eq!(listed(&child), open[1..]);
        assert_eq!(listed(&child), walk(&child));
        assert_eq!(listed(&c.types), open);
        child.freeze();
        assert_eq!(listed(&child), open[1..]);
    }
}

#[cfg(test)]
mod cleanup_tests {
    fn check(src: &str) -> super::Checker {
        let fset = guff::position::FileSet::new();
        let file =
            guff::parser::parse_file(&fset, "p.go", src.as_bytes(), guff::parser::Mode::NONE)
                .expect("parse");
        let mut c = super::Checker::new(crate::api::Config::default());
        c.check_files(vec![file]);
        c
    }

    /// `Checker.cleanup`: a constraint that is not an interface ends up inside an
    /// implicit one with its type set computed, whether or not anything used the
    /// type parameter. It still prints as it was written.
    #[test]
    fn unused_type_params_get_their_constraint_interface() {
        let check = check(
            "package p\n\
             type N int\n\
             type T[P int] struct{ f P }\n\
             func (t T[Q]) m() {}\n\
             func f[A, B string, C []A, D N, E interface{ int }, F any](A, B, C, D, E, F) {}\n",
        );
        assert!(check.errors.is_empty(), "{:?}", check.errors);

        let mut seen = Vec::new();
        for i in 1..=check.types.len() {
            let id = crate::TypeId::from_index(i);
            let crate::TypeData::TypeParam(tp) = check.types.get(id) else {
                continue;
            };
            let bound = tp.constraint().expect("a constraint");
            let crate::TypeData::Interface(iface) =
                check.types.get(bound.underlying(&check.types))
            else {
                panic!("the constraint of type {i} is not an interface");
            };
            let terms = iface
                .cached_typeset()
                .expect("a computed type set")
                .term_types()
                .map_or(0, |t| t.len());
            let bound = crate::typestring::type_string(
                &check.types,
                &check.objects,
                &check.packages,
                bound,
                None,
            );
            let name = tp.obj().name(&check.objects).to_string();
            seen.push(format!("{name} {bound} {terms}"));
        }
        seen.sort();
        assert_eq!(
            seen,
            [
                "A string 1",
                "B string 1",
                "C []A 1",
                "D N 1",
                "E interface{int} 1",
                "F any 0",
                "P int 1",
                "Q int 1",
            ]
        );
    }
}
