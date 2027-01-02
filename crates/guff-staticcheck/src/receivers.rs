//! The methods ST1006 and ST1016 look at.
//!
//! Upstream walks `typeutil.IntuitiveMethodSet(T)` for every non-alias type
//! name of the package, and skips "embedded methods" with
//! `typeutil.Dereference(recv.Type()) != T.Type()`. That is a pointer
//! comparison between types, so it skips more than embedded methods:
//!
//! - every method of a generic type, whose receiver is an *instantiation*
//!   `G[T']` and never the origin `G`;
//! - a receiver spelled through an alias (`type A = T`): `A` and `*A` hold the
//!   `Alias`, not the `Named`.
//!
//! `Dereference` looks through `Underlying()` for the pointer itself, so an
//! alias *of a pointer* (`type P = *T`) does count, unless its element is again
//! an alias (`type P = *A`).
//!
//! A method named `_` is in no method set at all.

use guff::ast::FuncDecl;
use guff_analysis::code::object_of;
use guff_analysis::Pass;
use guff_types::alias::unalias_readonly;
use guff_types::arena::{ObjectData, TypeData, TypeId};

/// The declared type whose method set upstream finds `fd` in, or `None` when
/// `fd` is not a method or is one of those upstream skips.
pub(crate) fn counted_receiver(pass: &Pass<'_>, fd: &FuncDecl) -> Option<TypeId> {
    if fd.recv.is_none() || fd.name.name == "_" {
        return None;
    }
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let (types, objects) = (&artifacts.types, &artifacts.objects);
    let ObjectData::Func(f) = objects.get(object_of(pass, &fd.name)?) else {
        return None;
    };
    let TypeData::Signature(sig) = types.get(f.typ()?) else {
        return None;
    };
    // `G[T]`: an instantiation, see above.
    if sig.recv_type_params().is_some_and(|l| !l.list().is_empty()) {
        return None;
    }
    let recv = sig.recv()?.typ(objects)?;
    let base = match types.get(unalias_readonly(types, recv)) {
        TypeData::Pointer(p) => p.elem(),
        _ => recv,
    };
    matches!(types.get(base), TypeData::Named(_)).then_some(base)
}
