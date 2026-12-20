//! SA9005 — trying to marshal a struct with no public fields.
//!
//! Port of `honnef.co/go/tools/staticcheck/sa9005`.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use guff_analysis::callcheck::{self, render_type, Call, CallContext};
use guff_analysis::passes::buildir;
use guff_analysis::{AnalysisResult, Analyzer, RunError, RunFn, Pass};
use guff_types::alias::unalias_readonly;
use guff_types::arena::{ObjectArena, ObjectData, TypeArena, TypeData};
use guff_types::lookup::{lookup_field_or_method, LookupResult};
use guff_types::object::is_exported;
use guff_types::TypeId;

fn has_method(ctx: &CallContext<'_>, typ: TypeId, name: &str) -> bool {
    let mut types = ctx.prog.type_arena.clone();
    match lookup_field_or_method(
        &mut types,
        &ctx.prog.object_arena,
        &ctx.prog.package_arena,
        typ,
        true,
        None,
        name,
    ) {
        LookupResult::Found { obj, .. } => {
            matches!(ctx.prog.object_arena.get(obj), ObjectData::Func(_))
        }
        _ => false,
    }
}

fn has_custom_marshaling(ctx: &CallContext<'_>, typ: TypeId, meths: &[&str]) -> bool {
    meths.iter().any(|m| has_method(ctx, typ, m))
}

/// `typeutil.Dereference`: a pointer's element, anything else unchanged.
fn dereference(arena: &TypeArena, typ: TypeId) -> TypeId {
    match arena.get(unalias_readonly(arena, typ).underlying(arena)) {
        TypeData::Pointer(p) => p.elem(),
        _ => typ,
    }
}

/// Is any field of `typeutil.FlattenFields(st)` exported? An embedded struct
/// (or pointer to one) is replaced by its own fields, recursively, so its
/// *name* never counts: `struct{ OnlyHidden }` has no exported field and
/// `struct{ inner }` has `inner.Method`. Any other embedded field is a field
/// like the rest. A struct already seen contributes nothing (`type R struct{ *R }`).
fn any_exported_flattened(
    arena: &TypeArena,
    objects: &ObjectArena,
    st: TypeId,
    seen: &mut HashSet<TypeId>,
) -> bool {
    if !seen.insert(st) {
        return false;
    }
    let TypeData::Struct(s) = arena.get(st) else {
        return false;
    };
    for i in 0..s.num_fields() {
        let ObjectData::Var(v) = objects.get(s.field(i)) else {
            continue;
        };
        if v.embedded() {
            let inner = unalias_readonly(arena, dereference(arena, v.typ())).underlying(arena);
            if matches!(arena.get(inner), TypeData::Struct(_)) {
                if any_exported_flattened(arena, objects, inner, seen) {
                    return true;
                }
                continue;
            }
        }
        if is_exported(v.name()) {
            return true;
        }
    }
    false
}

fn check_marshal(call: &mut Call<'_>, ctx: &CallContext<'_>, arg_idx: usize, meths: &[&str]) {
    let Some(arg) = call.args.get_mut(arg_idx) else {
        return;
    };
    let typ = callcheck::ssa_value_type(ctx.prog, ctx.caller, arg.value);
    let arena = &ctx.prog.type_arena;
    let objects = &ctx.prog.object_arena;
    // Custom marshaling (MarshalJSON / …) lives on the named type / pointer
    // method set — check before looking at struct fields (upstream SA9005).
    if has_custom_marshaling(ctx, typ, meths) {
        return;
    }
    // `typeutil.Dereference(T).Underlying().(*types.Struct)`: a pointer to a
    // struct is checked as the struct — `json.Unmarshal(b, &v)` is the
    // common shape, and the message names the struct, not the pointer.
    let typ = dereference(arena, typ);
    let u = unalias_readonly(arena, typ).underlying(arena);
    let TypeData::Struct(s) = arena.get(u) else {
        return;
    };
    if s.num_fields() == 0 {
        return;
    }
    let mut seen = HashSet::new();
    if any_exported_flattened(arena, objects, u, &mut seen) {
        return;
    }
    let name = render_type(arena, objects, &ctx.prog.package_arena, typ);
    arg.invalid(format!(
        "struct type '{name}' doesn't have any exported fields, nor custom marshaling"
    ));
}

fn check_json0(call: &mut Call<'_>, ctx: &CallContext<'_>) {
    check_marshal(call, ctx, 0, &["MarshalJSON", "MarshalText"]);
}

fn check_xml0(call: &mut Call<'_>, ctx: &CallContext<'_>) {
    check_marshal(call, ctx, 0, &["MarshalXML", "MarshalText"]);
}

fn check_json_unmarshal(call: &mut Call<'_>, ctx: &CallContext<'_>) {
    check_marshal(call, ctx, 1, &["UnmarshalJSON", "UnmarshalText"]);
}

fn check_xml_unmarshal(call: &mut Call<'_>, ctx: &CallContext<'_>) {
    check_marshal(call, ctx, 1, &["UnmarshalXML", "UnmarshalText"]);
}

fn check_json_decode(call: &mut Call<'_>, ctx: &CallContext<'_>) {
    check_marshal(call, ctx, 0, &["UnmarshalJSON", "UnmarshalText"]);
}

fn check_xml_decode(call: &mut Call<'_>, ctx: &CallContext<'_>) {
    check_marshal(call, ctx, 0, &["UnmarshalXML", "UnmarshalText"]);
}

fn rules() -> &'static HashMap<&'static str, callcheck::CheckFn> {
    static RULES: OnceLock<HashMap<&'static str, callcheck::CheckFn>> = OnceLock::new();
    RULES.get_or_init(|| {
        HashMap::from([
            ("encoding/json.Marshal", check_json0 as callcheck::CheckFn),
            ("encoding/json.MarshalIndent", check_json0 as callcheck::CheckFn),
            ("encoding/xml.Marshal", check_xml0 as callcheck::CheckFn),
            ("encoding/xml.MarshalIndent", check_xml0 as callcheck::CheckFn),
            ("(*encoding/json.Encoder).Encode", check_json0 as callcheck::CheckFn),
            ("(*encoding/xml.Encoder).Encode", check_xml0 as callcheck::CheckFn),
            ("encoding/json.Unmarshal", check_json_unmarshal as callcheck::CheckFn),
            ("encoding/xml.Unmarshal", check_xml_unmarshal as callcheck::CheckFn),
            ("(*encoding/json.Decoder).Decode", check_json_decode as callcheck::CheckFn),
            ("(*encoding/xml.Decoder).Decode", check_xml_decode as callcheck::CheckFn),
        ])
    })
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    if pass
        .result_of::<buildir::BuildIrResult>(buildir::analyzer())
        .is_none()
    {
        return Err("SA9005 requires buildir analyzer".into());
    }
    let start = pass.diagnostics().len();
    callcheck::run(pass, rules());
    // Upstream's `check` opens with `if code.IsGenerated(call.Pass,
    // call.Instr.Pos()) { return }` — honnef's whole-file scan, so a call in a
    // file with a `// Code generated … DO NOT EDIT.` line anywhere is not
    // checked. The callcheck driver has no `Pass` to ask, so the filter runs on
    // what it reported: a call's diagnostics sit in the call's own file.
    for d in pass.take_diagnostics_from(start) {
        if !guff_analysis::code::is_generated_file_physically_at(pass, d.pos) {
            pass.report(d);
        }
    }
    Ok(None)
}

fn sa9005_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA9005",
        doc: "trying to marshal a struct with no public fields nor custom marshaling",
        url: "https://staticcheck.dev/docs/checks/#SA9005",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![buildir::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa9005_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa9005_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
