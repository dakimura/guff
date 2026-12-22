//! The method-set half of honnef's `(*graph).entry`: what a named type uses
//! because of the methods it has.
//!
//! Upstream asks each named type of the package — `processMethodSet`, once for
//! `T` and once for `*T` — two questions, and answers both with
//! `readSelection(sel, named)`: an edge from the *type* to the selected method
//! and to every embedded field on the path.
//!
//! - (2.1)/(6.4) the exported methods in its method set;
//! - (8.2)/(6.3) for every interface written in the package that it implements
//!   ([`crate::lenient_implements`]), the methods that implement it.
//!
//! Both are questions about the *type*, not about a method's receiver type:
//! `type s struct{ t }` can satisfy an interface with one method of its own and
//! one of `t`'s, where `t` alone satisfies nothing. And both go through the
//! method set, so a method that is shadowed, or ambiguous at its depth, keeps
//! nothing alive.

use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};

use guff_types::arena::{
    ObjectArena, ObjectData, ObjectId, PackageArena, PackageId, TypeArena, TypeData, TypeId,
};
use guff_types::interface::{interface_method, interface_num_methods};
use guff_types::lookup::lookup_field_or_method;
use guff_types::named::named_origin;
use guff_types::unalias_readonly;

use crate::lenient_implements::lenient_implements;
use crate::{is_exported, origin_of};

/// One method of an interface's method set.
pub struct IfaceMethod<'a> {
    pub name: &'a str,
    /// The package that wrote it: an unexported name is only the same
    /// identifier inside that package.
    pub pkg: Option<PackageId>,
    pub sig: TypeId,
}

/// Upstream's `allInterfaces`, reduced to those that can add an edge.
///
/// An interface whose methods are all exported adds none: every method that
/// implements it is an exported method of the type's method set, which rule
/// (2.1) already uses together with its path.
struct Interfaces<'a> {
    methods: Vec<Vec<IfaceMethod<'a>>>,
    /// First unexported method name → indexes into `methods`. A type without
    /// a method of that name cannot implement the interface.
    by_name: HashMap<&'a str, Vec<usize>>,
}

impl<'a> Interfaces<'a> {
    fn new(
        types: &mut TypeArena,
        objects: &'a ObjectArena,
        packages: &PackageArena,
        ifaces: &[TypeId],
    ) -> Self {
        let mut out = Self { methods: Vec::new(), by_name: HashMap::default() };
        let mut seen: HashSet<TypeId> = HashSet::default();
        for &iface in ifaces {
            let under = unalias_readonly(types, iface).underlying(types);
            if !matches!(types.get(under), TypeData::Interface(_)) || !seen.insert(under) {
                continue;
            }
            let n = interface_num_methods(types, objects, packages, under);
            let mut methods = Vec::with_capacity(n);
            for i in 0..n {
                let m = interface_method(types, objects, packages, under, i);
                if let Some(sig) = m.typ(objects) {
                    methods.push(IfaceMethod { name: m.name(objects), pkg: m.pkg(objects), sig });
                }
            }
            if methods.len() != n {
                continue; // ill-typed
            }
            if let Some(first) = methods.iter().find(|m| !is_exported(m.name)) {
                out.by_name.entry(first.name).or_default().push(out.methods.len());
                out.methods.push(methods);
            }
        }
        out
    }
}

/// The methods declared by `typ` or, recursively, by a type it embeds —
/// candidates for its method set, before shadowing and ambiguity.
///
/// The walk is over the *origin* of every generic type: an instance has the
/// same method names, and its own may not have been expanded yet.
fn declared_methods(
    types: &TypeArena,
    objects: &ObjectArena,
    typ: TypeId,
    seen: &mut HashSet<TypeId>,
    out: &mut Vec<ObjectId>,
) {
    let mut t = unalias_readonly(types, typ);
    if let TypeData::Pointer(p) = types.get(t) {
        t = unalias_readonly(types, p.elem());
    }
    if matches!(types.get(t), TypeData::Named(_)) {
        t = named_origin(types, t);
    }
    if !seen.insert(t) {
        return;
    }
    if let TypeData::Named(n) = types.get(t) {
        out.extend((0..n.num_methods()).map(|i| n.method(i)));
    }
    match types.get(t.underlying(types)) {
        TypeData::Interface(iface) => {
            out.extend((0..iface.num_explicit_methods()).map(|i| iface.explicit_method(i)));
            for i in 0..iface.num_embeddeds() {
                declared_methods(types, objects, iface.embedded_type(i), seen, out);
            }
        }
        TypeData::Struct(st) => {
            for i in 0..st.num_fields() {
                if let ObjectData::Var(v) = objects.get(st.field(i)) {
                    if v.embedded() {
                        declared_methods(types, objects, v.typ(), seen, out);
                    }
                }
            }
        }
        _ => {}
    }
}

/// The struct fields a selection crosses, as declared: all of `index` but its
/// last step, starting at `recv` (`readSelection`).
///
/// The fields are read off the struct types themselves, so a defined type over
/// another struct (`type d mid`) and an instance both come back to the field
/// objects the source declares.
pub fn path_fields(
    types: &TypeArena,
    objects: &ObjectArena,
    recv: TypeId,
    steps: &[i32],
) -> Vec<ObjectId> {
    let mut out = Vec::with_capacity(steps.len());
    let mut cur = recv;
    for &step in steps {
        let Some(st) = crate::struct_type_of(types, cur) else {
            break;
        };
        let TypeData::Struct(st) = types.get(st) else {
            break;
        };
        let idx = step as usize;
        if idx >= st.num_fields() {
            break;
        }
        let field = st.field(idx);
        out.push(origin_of(objects, field));
        let Some(next) = field.typ(objects) else {
            break;
        };
        cur = next;
    }
    out
}

/// The edges `processMethodSet` draws from each of `named`, except those to
/// the exported methods a type declares itself.
///
/// `pending_fields` are the fields whose use is still undecided; the others
/// need no edge.
pub fn method_set_edges(
    types: &TypeArena,
    objects: &ObjectArena,
    packages: &PackageArena,
    named: &[(ObjectId, TypeId)],
    ifaces: &[TypeId],
    pending_fields: &HashSet<ObjectId>,
) -> Vec<(ObjectId, ObjectId)> {
    let mut out = Vec::new();
    // Lookups expand instances, so they need an arena of their own. The clone
    // shares its storage until something is appended.
    let mut arena = types.clone();
    let ifaces = Interfaces::new(&mut arena, objects, packages, ifaces);

    let mut seen: HashSet<TypeId> = HashSet::default();
    let mut methods: Vec<ObjectId> = Vec::new();
    for &(obj, typ) in named {
        let under = typ.underlying(types);

        // (6.4) structs use embedded fields that have exported methods.
        //
        // One method per embedded field is enough: the rest of the path, and
        // the method, hang off the embedded type, whose method set has the
        // same method.
        if let TypeData::Struct(st) = types.get(under) {
            for i in 0..st.num_fields() {
                let field = st.field(i);
                let ObjectData::Var(v) = objects.get(field) else {
                    continue;
                };
                if !v.embedded() || !pending_fields.contains(&origin_of(objects, field)) {
                    continue;
                }
                seen.clear();
                methods.clear();
                declared_methods(types, objects, v.typ(), &mut seen, &mut methods);
                let selected = methods.iter().any(|m| {
                    let name = m.name(objects);
                    is_exported(name)
                        && lookup_field_or_method(
                            &mut arena,
                            objects,
                            packages,
                            typ,
                            true,
                            m.pkg(objects),
                            name,
                        )
                        .found()
                        .is_some_and(|(found, index, _)| {
                            index.len() > 1
                                && index[0] as usize == i
                                && matches!(objects.get(found), ObjectData::Func(_))
                        })
                });
                if selected {
                    out.push((obj, origin_of(objects, field)));
                }
            }
        }

        // (8.0) "We don't care about interfaces implementing interfaces; all
        // their methods are already used, anyway".
        if ifaces.methods.is_empty() || matches!(types.get(under), TypeData::Interface(_)) {
            continue;
        }
        seen.clear();
        methods.clear();
        declared_methods(types, objects, typ, &mut seen, &mut methods);
        // Two declarations of one name lead to the same interfaces.
        let mut names: Vec<&str> =
            methods.iter().map(|m| m.name(objects)).filter(|n| !is_exported(n)).collect();
        names.sort_unstable();
        names.dedup();
        for name in names {
            for &i in ifaces.by_name.get(name).into_iter().flatten() {
                let Some(sels) =
                    lenient_implements(&mut arena, objects, packages, typ, &ifaces.methods[i])
                else {
                    continue;
                };
                for (method, index) in sels {
                    let steps = &index[..index.len().saturating_sub(1)];
                    // (6.3) structs use embedded fields that help implement
                    // interfaces.
                    out.extend(
                        path_fields(&arena, objects, typ, steps).into_iter().map(|f| (obj, f)),
                    );
                    // (8.2) any concrete type implements all known interfaces.
                    out.push((obj, origin_of(objects, method)));
                }
            }
        }
    }
    out
}
