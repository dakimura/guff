//! Type-set utilities.
//!
//! Port of go/ssa's `typeset.go`. These helpers reason about the *type set*
//! implied by a type — the set of concrete types a value of that type may
//! take. For a type parameter that is the type set of its constraint; for an
//! interface it is the interface's own type set; for any other type it is just
//! the type itself.
//!
//! # Divergence from go/ssa
//!
//! go/ssa exposes `typeset` as a `yield`-callback iterator over
//! `(type, underlying)` pairs. In Rust the callback cannot borrow the type
//! arena while `typeset` itself holds it `&mut` (computing an interface's type
//! set is lazy and mutating). We therefore expose [`typeset_pairs`], which
//! collects the pairs into an owned `Vec` first; consumers then iterate freely
//! with read access to the arena. [`typeset`] is kept as a thin
//! yield-callback wrapper for API parity (its callback does *not* receive the
//! arena, matching `guff_types::under::typeset_iter`).
//!
//! Note this is genuinely a separate port from `guff_types::under`'s
//! `typeset_iter`/`under_is`: the go/types version (`under.go`) only expands
//! the type set for *type parameters*, yielding `(iface, under(iface))` for a
//! bare interface, whereas go/ssa's `typeset` expands bare interfaces into
//! their term list too. `isBytestring`/`indexType` rely on that behaviour.
//!
//! The `debug`-gated `types.Identical` sanity checks in go/ssa (behind the
//! file-level `const debug = false`) are omitted.

use guff_types::{
    ChanDir, array_elem, interface_typeset, is_string, lookup_basic, map_elem, pointer_elem, slice_elem,
    type_param_iface, unalias, BasicKind, ObjectArena, PackageArena, TypeArena, TypeData, TypeId,
};

/// Collect the `(type, underlying)` pairs of the specific type terms of the
/// type set implied by `typ`.
///
/// - If `typ` is a type parameter, the implied type set is the type set of
///   its constraint. If there are no specific terms, returns a single
///   `(None, None)` pair.
/// - If `typ` is an interface, likewise over the interface's own type set.
/// - Otherwise the implied type set is just `typ`, yielding
///   `(Some(typ), Some(underlying))`.
///
/// The returned `Vec` is always non-empty. (Go: `typeset`, but materialised.)
pub fn typeset_pairs(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    typ: TypeId,
) -> Vec<(Option<TypeId>, Option<TypeId>)> {
    let t = unalias(arena, typ);
    match arena.get(t) {
        TypeData::TypeParam(_) | TypeData::Interface(_) => {
            let terms = term_list_of(arena, oarena, parena, t);
            if terms.is_empty() {
                return vec![(None, None)];
            }
            terms
                .into_iter()
                .map(|(tilde, term_ty)| {
                    // u = Unalias(term.Type()); if !term.Tilde() { u = u.Underlying() }
                    let ua = unalias(arena, term_ty);
                    let u = if tilde { ua } else { ua.underlying(arena) };
                    (Some(term_ty), Some(u))
                })
                .collect()
        }
        _ => {
            let u = t.underlying(arena);
            vec![(Some(t), Some(u))]
        }
    }
}

/// Whether the type set of `typ` has specific terms: a type parameter that does
/// cannot be instantiated as an interface.
/// (Go: `terms, err := typeparams.NormalTerms(c); err == nil && len(terms) > 0`.)
pub fn has_terms(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    typ: TypeId,
) -> bool {
    typeset_pairs(arena, oarena, parena, typ).iter().any(|(t, _)| t.is_some())
}

/// Whether `*new(typ) == nil` is legal. This looks at underlying types, not at
/// the core type, and an interface is nillable. [`Const::is_nil`] is the first
/// half of go/ssa's `IsNil`; this is the second: the zero value of a struct has
/// no constant value either, and is not nil. (Go: `nillable`.)
///
/// [`Const::is_nil`]: crate::const_val::Const::is_nil
pub fn nillable(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    typ: TypeId,
) -> bool {
    let under = |arena: &TypeArena, u: TypeId| match arena.get(u) {
        TypeData::Pointer(_)
        | TypeData::Slice(_)
        | TypeData::Chan(_)
        | TypeData::Map(_)
        | TypeData::Signature(_)
        | TypeData::Interface(_) => true,
        // `unsafe.Pointer` joined in x/tools v0.50.
        TypeData::Basic(b) => b.kind() == BasicKind::UnsafePointer,
        _ => false,
    };
    if guff_types::predicates::is_type_param(arena, typ) {
        // Empty type set (u == nil) => any underlying type => not nillable.
        let pairs = typeset_pairs(arena, oarena, parena, typ);
        return pairs.iter().all(|&(_, u)| u.is_some_and(|u| under(arena, u)));
    }
    under(arena, typ.underlying(arena))
}

/// Iterate the type set of `typ`, calling `yield_` once per `(type,
/// underlying)` pair (or once with `(None, None)` for an empty term set).
/// Returning `false` from `yield_` stops iteration. (Go: `typeset`.)
pub fn typeset(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    typ: TypeId,
    mut yield_: impl FnMut(Option<TypeId>, Option<TypeId>) -> bool,
) {
    for (t, u) in typeset_pairs(arena, oarena, parena, typ) {
        if !yield_(t, u) {
            break;
        }
    }
}

/// The type set of `typ` as a normalized term list: `(tilde, type)` per term.
/// Returns an empty `Vec` when the term set is empty *or* is the set of all
/// types (both of which go/ssa's `termListOf` surfaces as a zero-length slice,
/// via `NormalTerms` returning `ErrEmptyTypeSet` / `nil` respectively).
///
/// `typ` must be a type parameter or an interface (Go's `termListOf` is only
/// called on those); any other type yields an empty list. (Go: `termListOf`.)
fn term_list_of(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    typ: TypeId,
) -> Vec<(bool, TypeId)> {
    let iface = match arena.get(typ) {
        TypeData::TypeParam(_) => type_param_iface(arena, oarena, parena, typ),
        TypeData::Interface(_) => typ,
        _ => return Vec::new(),
    };
    let tset = interface_typeset(arena, oarena, parena, iface);
    let mut out = Vec::new();
    tset.is(|tilde, ty| {
        if let Some(t) = ty {
            out.push((tilde, t));
        }
        true
    });
    out
}

/// The normalized term list of `typ` as `(tilde, type)` pairs, for printing a
/// [`MultiConvert`](crate::instr::MultiConvert). A type parameter or an
/// interface (also through a named type) yields its specific terms; any
/// other type is the single non-tilde term `typ`. An empty term set, or the
/// set of all types, yields an empty `Vec`. (Go: `termListOf`, i.e.
/// `typeparams.NormalTerms` with errors mapped to no terms.)
pub fn normal_terms(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    typ: TypeId,
) -> Vec<(bool, TypeId)> {
    let mut t = unalias(arena, typ);
    if matches!(arena.get(t), TypeData::Named(_)) {
        t = t.underlying(arena);
    }
    match arena.get(t) {
        TypeData::TypeParam(_) | TypeData::Interface(_) => term_list_of(arena, oarena, parena, t),
        _ => vec![(false, typ)],
    }
}

/// Reports whether the type set of `typ` is empty. (Go: `typeSetIsEmpty`.)
pub fn typeset_is_empty(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    typ: TypeId,
) -> bool {
    // Go yields once and stops, inspecting the first term: `empty = t == nil`.
    typeset_pairs(arena, oarena, parena, typ)
        .first()
        .is_some_and(|(t, _)| t.is_none())
}

/// Calls `f` with the underlying type of each type term of the type set of
/// `typ` and reports whether *all* calls returned true. If there are no
/// specific terms, returns `f(None)`. (Go: `underIs`.)
pub fn under_is(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    typ: TypeId,
    mut f: impl FnMut(&TypeArena, Option<TypeId>) -> bool,
) -> bool {
    let pairs = typeset_pairs(arena, oarena, parena, typ);
    let mut ok = false;
    for (_, u) in pairs {
        ok = f(arena, u);
        if !ok {
            break;
        }
    }
    ok
}

/// Reports whether `t` has the same terms as `interface{ []byte | string }`.
/// These act like a core type for slice expressions, `append`, and `copy`.
/// (Go: `isBytestring`.)
pub fn is_bytestring(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    t: TypeId,
) -> bool {
    let u = t.underlying(arena);
    if !matches!(arena.get(u), TypeData::Interface(_)) {
        return false;
    }
    let mut has_bytes = false;
    let mut has_string = false;
    let ok = under_is(arena, oarena, parena, u, |arena, tt| match tt {
        Some(x) if is_string(arena, x) => {
            has_string = true;
            true
        }
        Some(x) if is_byte_slice(arena, x) => {
            has_bytes = true;
            true
        }
        _ => false,
    });
    ok && has_bytes && has_string
}

/// Reports whether `t`'s underlying type is `[]byte`. (Go: `isByteSlice`.)
fn is_byte_slice(arena: &TypeArena, t: TypeId) -> bool {
    let u = t.underlying(arena);
    if matches!(arena.get(u), TypeData::Slice(_)) {
        let elem_u = slice_elem(arena, u).underlying(arena);
        return matches!(arena.get(elem_u), TypeData::Basic(b) if b.kind() == BasicKind::Uint8);
    }
    false
}

/// The (addressing) mode of an index operand, derived from the set of
/// underlying types of the indexed value.
///
/// Meet semi-lattice (Hasse diagram; within the non-map chain, meet is min,
/// which is why the discriminants are ordered `Invalid < Value < ArrVar <
/// Var`):
/// ```text
///   Var       Map
///    |         |
///  ArrVar      |
///    |         |
///  Value       |
///     \       /
///     Invalid
/// ```
/// (Go: `indexMode`.)
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum IndexMode {
    /// Index is invalid.
    Invalid,
    /// Index is a computed value (not addressable).
    Value,
    /// Like `Var`, but the index operand contains an array.
    ArrVar,
    /// Index is an addressable variable.
    Var,
    /// Map index expression (variable-like on lhs, comma-ok on rhs).
    Map,
}

/// Returns the element type and index mode of an index expression over `typ`.
/// Returns `(None, IndexMode::Invalid)` if `typ` is not indexable (which
/// should never occur in a well-typed program). (Go: `indexType`.)
pub fn index_type(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    typ: TypeId,
) -> (Option<TypeId>, IndexMode) {
    index_type_impl(arena, oarena, parena, typ, false)
}

/// [`index_type`] as honnef go/ir v0.8.2 (staticcheck's IR) and x/tools
/// v0.52.0 compute it: a type set's terms are folded with `meet`, which
/// returns the **maximum** of the non-map modes despite its "return min"
/// comment, so `~string | ~[]byte` and `~[N]T | ~[]T` are both ixVar. Used
/// by builds under [`BuilderMode::IR_INDEX_MEET_MAX`](crate::mode::BuilderMode::IR_INDEX_MEET_MAX)
/// (`buildir`).
pub fn index_type_meet_max(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    typ: TypeId,
) -> (Option<TypeId>, IndexMode) {
    index_type_impl(arena, oarena, parena, typ, true)
}

/// go/ir v0.8.2 `indexMode.meet`.
fn meet_max(x: IndexMode, y: IndexMode) -> IndexMode {
    if (x == IndexMode::Map || y == IndexMode::Map) && x != y {
        return IndexMode::Invalid;
    }
    x.max(y)
}

fn index_type_impl(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    typ: TypeId,
    meet_max_mode: bool,
) -> (Option<TypeId>, IndexMode) {
    let u = typ.underlying(arena);
    match arena.get(u) {
        TypeData::Array(_) => (Some(array_elem(arena, u)), IndexMode::ArrVar),
        TypeData::Pointer(_) => {
            let elem = pointer_elem(arena, u);
            let elem_u = elem.underlying(arena);
            if matches!(arena.get(elem_u), TypeData::Array(_)) {
                (Some(array_elem(arena, elem_u)), IndexMode::Var)
            } else {
                (None, IndexMode::Invalid)
            }
        }
        TypeData::Slice(_) => (Some(slice_elem(arena, u)), IndexMode::Var),
        TypeData::Map(_) => (Some(map_elem(arena, u)), IndexMode::Map),
        // Must be a string: element type is byte, index is a computed value.
        TypeData::Basic(_) => (lookup_basic(arena, BasicKind::Uint8), IndexMode::Value),
        // A type parameter's underlying is its constraint interface in Go;
        // guff's can still be the TypeParam itself until `type_param_iface`
        // has run, so take both arms (the term-set helpers accept either).
        TypeData::Interface(_) | TypeData::TypeParam(_) if meet_max_mode => {
            // (go/ir v0.8.2: `typeset` over NormalTerms, folded with `meet`.)
            let mut elem: Option<TypeId> = None;
            let mut mode = IndexMode::Invalid;
            for (t, _) in typeset_pairs(arena, oarena, parena, typ) {
                let Some(tt) = t else {
                    break; // empty set
                };
                let (e, m) = index_type_impl(arena, oarena, parena, tt, true);
                if elem.is_none() {
                    elem = e;
                    mode = m;
                }
                mode = meet_max(mode, m);
                if mode == IndexMode::Invalid {
                    break;
                }
            }
            (elem, mode)
        }
        TypeData::Interface(_) | TypeData::TypeParam(_) => {
            // In well-typed code the (non-interface) terms all have identical
            // element types, and are all maps or all non-maps.
            //
            // x/tools v0.53.0 iterates `typeparams.TypeSetOf(typ).Terms()` and
            // takes the minimum mode, starting from the top of the non-map
            // chain. v0.52.0 folded with `meet`, which returned the *maximum*
            // (so `~string | ~[]byte` was ixVar and `~[2]T | ~[]T` ixVar).
            let terms =
                guff_types::typeset::typeparams_type_set_of(arena, oarena, parena, typ)
                    .unwrap_or_default();
            let mut elem: Option<TypeId> = None;
            let mut mode = IndexMode::Var; // top of the non-map chain
            for (_, tt) in terms {
                let (e, m) = index_type_impl(arena, oarena, parena, tt, false);
                if m == IndexMode::Map {
                    return (e, IndexMode::Map);
                }
                if elem.is_none() {
                    elem = e;
                }
                // Update the mode to the most constrained address type.
                mode = mode.min(m);
            }
            if elem.is_none() {
                return (None, IndexMode::Invalid); // no specific terms
            }
            (elem, mode)
        }
        _ => (None, IndexMode::Invalid),
    }
}

/// The key type of the map that `typ` (a map, or a type parameter or
/// interface whose type set is maps) denotes; `None` if it is not one. Stands
/// for go/ssa's `typeparams.CoreType(xt).(*types.Map).Key()` at map index
/// expressions: well-typed code guarantees the terms share a key type, so the
/// first term's suffices.
pub fn map_key_of(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    typ: TypeId,
) -> Option<TypeId> {
    let u = typ.underlying(arena);
    match arena.get(u) {
        TypeData::Map(_) => Some(guff_types::map_key(arena, u)),
        TypeData::Interface(_) | TypeData::TypeParam(_) => {
            let terms = guff_types::typeset::typeparams_type_set_of(arena, oarena, parena, typ)?;
            let (_, t) = *terms.first()?;
            let tu = t.underlying(arena);
            matches!(arena.get(tu), TypeData::Map(_)).then(|| guff_types::map_key(arena, tu))
        }
        _ => None,
    }
}

/// The constant length of a value of type `typ` when every term of its type
/// set, pointers stripped, is an array of one length: an array, a pointer to
/// an array, or a type parameter such as `~[3]int | ~*[3]int` or
/// `~[3]int | ~[3]int8`. `None` for anything else, including an unrestricted
/// or empty type set. (Go: x/tools v0.53 `arrayLen`.)
pub fn array_len_of(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    typ: TypeId,
) -> Option<i64> {
    let terms = guff_types::typeset::typeparams_type_set_of(arena, oarena, parena, typ)?;
    let mut n: Option<i64> = None;
    for (_, t) in terms {
        // typesinternal.Unpointer(u).Underlying(), u = term.Type().Underlying().
        let u = unalias(arena, t.underlying(arena));
        let elem = match arena.get(u) {
            TypeData::Pointer(_) => pointer_elem(arena, u),
            _ => u,
        };
        let arr = elem.underlying(arena);
        if !matches!(arena.get(arr), TypeData::Array(_)) {
            return None;
        }
        let len = guff_types::array_len(arena, arr);
        if n.is_some_and(|n| n != len) {
            return None;
        }
        n = Some(len);
    }
    n
}

/// [`array_len_of`] as x/tools v0.52's go/ssa and honnef go/ir v0.8.2 decide
/// it: the core type of `typ` dereferenced (through its core type when that
/// is a pointer) must be an array. `~[3]int | ~*[3]int` and
/// `~[3]int | ~[3]int8` have no core type, so they are not folded. Used by
/// builds under [`BuilderMode::IR_LEN_CORE_TYPE`](crate::mode::BuilderMode::IR_LEN_CORE_TYPE)
/// (`buildir`). (Go: `typeparams.CoreType(typeparams.Deref(t)).(*types.Array)`.)
pub fn array_len_of_core_type(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    typ: TypeId,
) -> Option<i64> {
    let mut t = typ;
    if let Some(c) = core_type(arena, oarena, parena, t) {
        if matches!(arena.get(c), TypeData::Pointer(_)) {
            t = pointer_elem(arena, c);
        }
    }
    let c = core_type(arena, oarena, parena, t)?;
    matches!(arena.get(c), TypeData::Array(_)).then(|| guff_types::array_len(arena, c))
}

/// The one underlying type every term of the type set of `typ` shares; for a
/// type that is not a type parameter or interface, its underlying type.
/// `None` for an unrestricted or empty type set, or terms whose underlying
/// types differ — except for channels of one element type, where the core type
/// takes the direction of the directional terms if those agree. (Go:
/// `typeparams.CoreType`.)
pub(crate) fn core_type(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    typ: TypeId,
) -> Option<TypeId> {
    let terms = guff_types::typeset::typeparams_type_set_of(arena, oarena, parena, typ)?;
    let mut core: Option<TypeId> = None;
    for (_, t) in terms {
        let u = t.underlying(arena);
        match core {
            None => core = Some(u),
            Some(c) if guff_types::identical(arena, oarena, parena, c, u) => {}
            Some(c) => core = Some(chan_core(arena, oarena, parena, c, u)?),
        }
    }
    core
}

/// The core type of two channel types that are not identical: the directional
/// one, or `None` if both are, or the element types differ.
fn chan_core(
    arena: &mut TypeArena,
    oarena: &ObjectArena,
    parena: &PackageArena,
    a: TypeId,
    b: TypeId,
) -> Option<TypeId> {
    let (TypeData::Chan(ca), TypeData::Chan(cb)) = (arena.get(a), arena.get(b)) else {
        return None;
    };
    let (da, ea, db, eb) = (ca.dir(), ca.elem(), cb.dir(), cb.elem());
    if !guff_types::identical(arena, oarena, parena, ea, eb) {
        return None;
    }
    match (da, db) {
        (ChanDir::SendRecv, _) => Some(b),
        (_, ChanDir::SendRecv) => Some(a),
        _ => None,
    }
}
