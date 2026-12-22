//! Port of `honnef.co/go/tools/unused/implements.go` (staticcheck v0.8.1).
//!
//! `unused` does **not** ask `types.Implements`. It carries its own relation:
//! each interface method's signature is *unified* with the concrete method's
//! ([`crate::unify`]), one type-parameter mapping shared across the interface,
//! and the bindings are checked against their constraints at the end.
//!
//! v0.7.0 (golangci-lint 2.12.2) had a `methodsChecker` that matched a *bare*
//! type parameter only, and that difference was two corpus targets:
//!
//! - opentofu's `ResultRef[T any]` declares `resultPlaceholderSigil(T)`, a bare
//!   `T`, so `valueResultRef`'s method was used under both versions;
//! - dapr's `streamer[T item]` declares `list() ([]T, error)`: `[]T` is not a
//!   `*types.TypeParam`, so under v0.7.0 `(*components).list() ([]int, error)`
//!   was *not* compatible and all forty of dapr's methods were findings. Under
//!   v0.8.1 `[]T` unifies with `[]int` and they are used.
//!
//! Matching interface methods by name cannot separate either case from a real
//! mismatch: the names are identical. That is why this file exists.

use guff_types::arena::{ObjectArena, ObjectData, PackageArena, TypeArena, TypeData, TypeId};
use guff_types::check_lookup::implements_ok as strict_implements;
use guff_types::lookup::{lookup_field_or_method, LookupResult};
use guff_types::ObjectId;

use crate::method_sets::IfaceMethod;
use crate::unify::{unify, Unifier};

/// `implements(V, T, msV)` — the methods of `v` that satisfy every method of
/// an interface, or `None` when `v` does not implement it.
///
/// Each comes back with its selection index, which is what upstream reads
/// through `g.readSelection(sel, named)`.
///
/// The lookup is addressable, so the method set is `*V`'s. Upstream asks for
/// `V`'s too, but that one is a subset with the same selections.
pub fn lenient_implements(
    types: &mut TypeArena,
    objects: &ObjectArena,
    packages: &PackageArena,
    v: TypeId,
    iface_methods: &[IfaceMethod<'_>],
) -> Option<Vec<(ObjectId, Vec<i32>)>> {
    // `mapping := map[*types.TypeParam]types.Type{}`, shared by every method.
    let mut mapping = Unifier::new();
    let mut out = Vec::with_capacity(iface_methods.len());
    for m in iface_methods {
        // `msV.Lookup(m.Pkg(), m.Name())`. A method set holds methods only: a
        // field of that name hides the deeper methods and is not one itself.
        let LookupResult::Found { obj, index, .. } =
            lookup_field_or_method(types, objects, packages, v, true, m.pkg, m.name)
        else {
            return None;
        };
        if !matches!(objects.get(obj), ObjectData::Func(_)) {
            return None;
        }
        let impl_sig = obj.typ(objects)?;
        if !unify(types, objects, impl_sig, m.sig, &mut mapping) {
            return None;
        }
        out.push((obj, index));
    }
    // "This checks constraints on a best-effort basis, erring on the side of
    // accepting too many types." A parameter unified only with another
    // parameter has no type (`t == nil`) and passes.
    let bound: Vec<(TypeId, TypeId)> =
        mapping.into_iter().filter_map(|(tp, t)| t.map(|t| (tp, t))).collect();
    for (tp, targ) in bound {
        let constraint = match types.get(tp) {
            TypeData::TypeParam(p) => p.constraint(),
            _ => None,
        };
        if let Some(c) = constraint {
            if !strict_implements(types, objects, packages, targ, c, true) {
                return None;
            }
        }
    }
    Some(out)
}
