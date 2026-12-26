//! What `nilerr` and `nilnesserr` ask about types: both port the same
//! `isErrType` / `IsNil` tests.

use std::collections::HashMap;

use guff_ssa::program::Program;
use guff_ssa::typeset::{has_terms, nillable};
use guff_ssa::value::Value;
use guff_types::api_predicates::api_implements;
use guff_types::arena::ObjectData;
use guff_types::predicates::is_type_param;
use guff_types::TypeId;

/// Answers type questions about the values of one program. It owns a copy of the
/// type arena, because a type set may have to be computed.
pub(crate) struct ErrTypeCache {
    error_typ: TypeId,
    types: guff_types::TypeArena,
    cache: HashMap<TypeId, bool>,
}

impl ErrTypeCache {
    pub(crate) fn new(prog: &Program) -> Option<Self> {
        let error_typ = universe_error(prog)?;
        Some(Self {
            error_typ,
            types: prog.type_arena.clone(),
            cache: HashMap::new(),
        })
    }

    /// `types.Implements(typ, errType)`.
    pub(crate) fn is_err_type(&mut self, prog: &Program, typ: TypeId) -> bool {
        if let Some(&cached) = self.cache.get(&typ) {
            return cached;
        }
        let ok = api_implements(
            &mut self.types,
            &prog.object_arena,
            &prog.package_arena,
            typ,
            self.error_typ,
        );
        self.cache.insert(typ, ok);
        ok
    }

    /// `v.(*ssa.Const)` with `IsNil()`.
    pub(crate) fn is_nil_const(&mut self, prog: &Program, v: Value) -> bool {
        let Value::Const(id) = v else { return false };
        let c = prog.constants.get(id);
        c.is_nil()
            && nillable(&mut self.types, &prog.object_arena, &prog.package_arena, c.typ)
    }

    /// Whether boxing a value of type `typ` cannot give a nil interface: it is
    /// not a type parameter that can be instantiated as an interface (#66835).
    pub(crate) fn boxes_non_nil(&mut self, prog: &Program, typ: TypeId) -> bool {
        !is_type_param(&self.types, typ)
            || has_terms(&mut self.types, &prog.object_arena, &prog.package_arena, typ)
    }
}

fn universe_error(prog: &Program) -> Option<TypeId> {
    for oid in prog.object_arena.ids() {
        let ObjectData::TypeName(tn) = prog.object_arena.get(oid) else {
            continue;
        };
        if tn.name() != "error" {
            continue;
        }
        if oid.pkg(&prog.object_arena).is_some() {
            continue;
        }
        return tn.typ();
    }
    None
}
