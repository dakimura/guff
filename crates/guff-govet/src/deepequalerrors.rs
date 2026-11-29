//! `deepequalerrors` — `reflect.DeepEqual` with two error-containing values.
//!
//! Port of `golang.org/x/tools/go/analysis/passes/deepequalerrors`
//! (x/tools v0.52.0).
//!
//! The pass is skipped for a package that does not import `reflect` directly
//! (`typesinternal.Imports`). A call whose static callee is
//! `reflect.DeepEqual` is reported when *both* arguments "contain" an error:
//! upstream's `containsError` compares each type it visits with
//! `types.Universe.Lookup("error").Type().Underlying()` by **pointer**, so only
//! the universe `error` (and defined or alias types whose underlying is that
//! very interface, `type E error`) match — a structurally identical
//! `interface{ Error() string }` literal, or a concrete type that merely
//! implements `error`, does not. The walk descends through pointer, slice,
//! array, map key and element, struct fields, and named/alias underlying
//! types; channels, signatures, tuples, other interfaces and type parameters
//! stop it.

use std::collections::HashSet;
use std::sync::OnceLock;

use guff::ast::Expr;
use guff::node_mask;
use guff::walk::NodeRef;
use guff_analysis::code::callee_full_name;
use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_types::arena::{ObjectArena, ObjectData, TypeArena, TypeData};
use guff_types::TypeId;

/// `types.Universe.Lookup("error").Type().Underlying()`: the interface the
/// universe `error` (the one `error` type name with no package) is defined as.
fn universe_error_underlying(pass: &Pass<'_>) -> Option<TypeId> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    for oid in artifacts.objects.ids() {
        let ObjectData::TypeName(tn) = artifacts.objects.get(oid) else {
            continue;
        };
        if tn.name() != "error" || oid.pkg(&artifacts.objects).is_some() {
            continue;
        }
        return Some(tn.typ()?.underlying(&artifacts.types));
    }
    None
}

/// `containsError`: whether any type `typ` could store, and that could be
/// compared, is the error interface itself.
fn contains_error(types: &TypeArena, objects: &ObjectArena, error_iface: TypeId, typ: TypeId) -> bool {
    fn check(
        types: &TypeArena,
        objects: &ObjectArena,
        error_iface: TypeId,
        t: TypeId,
        in_progress: &mut HashSet<TypeId>,
    ) -> bool {
        if t == error_iface {
            return true;
        }
        if !in_progress.insert(t) {
            return false;
        }
        match types.get(t) {
            TypeData::Pointer(p) => check(types, objects, error_iface, p.elem(), in_progress),
            TypeData::Slice(s) => check(types, objects, error_iface, s.elem(), in_progress),
            TypeData::Array(a) => check(types, objects, error_iface, a.elem(), in_progress),
            TypeData::Map(m) => {
                let (key, elem) = (m.key(), m.elem());
                check(types, objects, error_iface, key, in_progress)
                    || check(types, objects, error_iface, elem, in_progress)
            }
            TypeData::Struct(s) => (0..s.num_fields()).any(|i| {
                s.field(i)
                    .typ(objects)
                    .is_some_and(|ft| check(types, objects, error_iface, ft, in_progress))
            }),
            TypeData::Named(_) | TypeData::Alias(_) => {
                let u = t.underlying(types);
                // An incomplete Named/Alias is its own underlying in guff
                // (Go: nil); it is already in progress, so this is false.
                check(types, objects, error_iface, u, in_progress)
            }
            // Basic, Chan (not comparable), Signature and Tuple (not stored),
            // Interface (methods are not stored), Union, TypeParam.
            _ => false,
        }
    }
    check(types, objects, error_iface, typ, &mut HashSet::new())
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    if !pass.pkg().imports.contains_key("reflect") {
        return Ok(None); // doesn't directly import reflect
    }
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "deepequalerrors requires inspect analyzer".to_string())?
        .clone();

    // Looked up on the first `reflect.DeepEqual` call only.
    let mut error_iface: Option<Option<TypeId>> = None;
    let mut pending = Vec::new();
    inspect.preorder_typed(node_mask!(CallExpr), pass.files(), |n| {
        let NodeRef::CallExpr(call) = n else {
            return;
        };
        if callee_full_name(pass, call).as_deref() != Some("reflect.DeepEqual") {
            return;
        }
        // Upstream indexes Args[0] and Args[1] unchecked; a well-typed call
        // always has both (a two-result call spread into it does not).
        let [a, b, ..] = call.args.as_slice() else {
            return;
        };
        let Some(err) = *error_iface.get_or_insert_with(|| universe_error_underlying(pass)) else {
            return;
        };
        if has_error(pass, err, a) && has_error(pass, err, b) {
            // `ReportRangef(call, …)`: a call starts at its function.
            pending.push(call.fun.pos().0 as u32);
        }
    });

    for pos in pending {
        pass.reportf(pos, "avoid using reflect.DeepEqual with errors");
    }
    Ok(None)
}

/// `hasError`: no type info for `e` means "assume good".
fn has_error(pass: &Pass<'_>, error_iface: TypeId, e: &Expr) -> bool {
    let Some(info) = pass.types_info() else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(tv) = info.types.get(&e.id()) else {
        return false;
    };
    contains_error(&artifacts.types, &artifacts.objects, error_iface, tv.typ)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "deepequalerrors",
        doc: "check for calls of reflect.DeepEqual on error values",
        url: "https://pkg.go.dev/golang.org/x/tools/go/analysis/passes/deepequalerrors",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}
