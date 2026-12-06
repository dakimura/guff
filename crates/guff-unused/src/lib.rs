//! guff-unused — unused package-level declarations and struct fields.
//!
//! Simplified port of [`honnef.co/go/tools/unused`](https://pkg.go.dev/honnef.co/go/tools/unused)
//! for single-package analysis.
//!
//! Upstream's graph carries two kinds of edge. `use` carries reachability;
//! `own` does not — `colorAndQuieten` marks everything an *unused* node owns
//! **quiet**, neither used nor reported. A named struct type owns its fields,
//! which is why `type neverUsed struct { a, b int }` is one finding (the type)
//! and not three. guff has no second edge kind: fields are their own candidate
//! set, reported only when their owner type came out used.

mod lenient_implements;
mod unify;

// FxHash rather than SipHash: `run` builds and probes these maps for every
// object and identifier of the package (PERF_TASKS_V9 V9-16). The findings
// are pushed in `candidates` / `field_candidates` iteration order, which under
// std's RandomState was different on every run; FxHash makes that order fixed
// (still arbitrary — which of several same-text findings survive
// `max-same-issues` was, and is, not upstream's choice).
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use std::sync::OnceLock;

use guff::ast::{Decl, Expr, GenDecl, Ident, Spec, TypeSpec, ValueSpec};
use guff::token::Token;
use guff_analysis::code::is_generated_at;
use guff_analysis::passes::facts::generated;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_types::arena::{ObjectArena, ObjectData, ObjectId, TypeArena, TypeData, TypeId};
use guff_types::interface::{interface_method, interface_num_methods};
use guff_types::named::named_obj;
use guff_types::unalias_readonly;
use guff_types::{pointer_elem, signature_recv};

/// `typString` (honnef `unused/unused.go`): the word that precedes the name in
/// the diagnostic.
fn object_kind(objects: &ObjectArena, types: &TypeArena, obj: ObjectId) -> &'static str {
    match objects.get(obj) {
        ObjectData::Func(_) => "func",
        ObjectData::Var(v) => {
            if v.is_field() {
                "field"
            } else {
                "var"
            }
        }
        ObjectData::Const(_) => "const",
        ObjectData::TypeName(_) => {
            let is_tparam = obj
                .typ(objects)
                .is_some_and(|t| matches!(types.get(t), TypeData::TypeParam(_)));
            if is_tparam {
                "type param"
            } else {
                "type"
            }
        }
        _ => "identifier",
    }
}

fn is_exported(name: &str) -> bool {
    name.chars()
        .next()
        .map(|c| c.is_uppercase())
        .unwrap_or(false)
}

/// Receiver type name for `T`, `*T`, or indexed `T[...]` / `*T[...]`.
/// The receiver type as upstream prints it, type arguments included:
/// `holder[T]` for `func (h *holder[T]) run()`, `pair[K, V]` for two.
///
/// honnef names a method by its receiver *type*, and `types` prints a generic
/// receiver with its type parameter list. Dropping it — as using the base
/// identifier alone does — makes the message `func (*holder).run is unused`
/// where golangci-lint says `func (*holder[T]).run is unused`: same finding,
/// same line, different text.
fn recv_type_name(ty: &Expr) -> Option<String> {
    match ty {
        Expr::Ident(id) => Some(id.name.clone()),
        Expr::StarExpr(s) => recv_type_name(&s.x),
        Expr::ParenExpr(p) => recv_type_name(&p.x),
        Expr::IndexExpr(i) => {
            let base = recv_type_name(&i.x)?;
            let arg = recv_type_name(&i.index)?;
            Some(format!("{base}[{arg}]"))
        }
        Expr::IndexListExpr(i) => {
            let base = recv_type_name(&i.x)?;
            let args: Vec<String> = i.indices.iter().filter_map(recv_type_name).collect();
            if args.len() != i.indices.len() {
                return Some(base);
            }
            Some(format!("{base}[{}]", args.join(", ")))
        }
        _ => None,
    }
}

fn recv_type_ident(ty: &Expr) -> Option<&Ident> {
    match ty {
        Expr::Ident(id) => Some(id),
        Expr::StarExpr(s) => recv_type_ident(&s.x),
        Expr::IndexExpr(i) => recv_type_ident(&i.x),
        Expr::IndexListExpr(i) => recv_type_ident(&i.x),
        Expr::ParenExpr(p) => recv_type_ident(&p.x),
        _ => None,
    }
}

/// Name of a method object's receiver base type — `streamer` for
/// `func (s *streamer[T]) nextBatch()`. `None` for non-methods.
fn method_recv_base_name(
    types: &TypeArena,
    objects: &ObjectArena,
    obj: ObjectId,
) -> Option<String> {
    let sig = obj.typ(objects)?;
    if !matches!(types.get(sig), TypeData::Signature(_)) {
        return None;
    }
    let recv = signature_recv(types, sig)?;
    let mut t = recv.typ(objects)?;
    if matches!(types.get(t), TypeData::Pointer(_)) {
        t = pointer_elem(types, t);
    }
    match types.get(t) {
        TypeData::Named(n) => Some(n.obj().name(objects).to_string()),
        _ => None,
    }
}

/// Charge every use written under `node` to `owners` — honnef's `by` argument.
///
/// `attributed` records which `*ast.Ident`s were reached, so a use the walk
/// never visits can be treated as a root instead of silently losing its edge.
/// The named struct types of a package and their fields, keyed by **owner and
/// index** rather than by `ObjectId`.
///
/// Instantiating a generic struct substitutes its fields into fresh objects, so
/// `b.v` on a `box[int]` denotes a different object from the `v` declared in
/// `type box[T any] struct { v T }`. Every lookup therefore comes back to the
/// *origin* named type and an index; the declared object is only used as the
/// graph node and the report position.
#[derive(Default)]
struct FieldModel {
    /// `(owner type object, index)` → declared field object.
    by_index: HashMap<(ObjectId, usize), ObjectId>,
    /// Declared field object → its owner type object. honnef's `edgeKindOwn`:
    /// a field is reported only when its owner is used, otherwise the type
    /// itself is the finding and the fields go quiet (`colorAndQuieten`).
    owner: HashMap<ObjectId, ObjectId>,
    /// `(owner type object, field name)` → index, for composite-literal keys.
    by_name: HashMap<(ObjectId, String), usize>,
    /// Number of fields per owner, for unkeyed composite literals.
    arity: HashMap<ObjectId, usize>,
}

/// `T`, `*T`, an alias of either, or an instantiation → the object of the
/// *origin* named type. `None` for an anonymous struct, which honnef (11.1)
/// treats as using all of its fields.
fn named_origin_obj(types: &TypeArena, typ: TypeId) -> Option<ObjectId> {
    let mut t = unalias_readonly(types, typ);
    if let TypeData::Pointer(p) = types.get(t.underlying(types)) {
        t = unalias_readonly(types, p.elem());
    }
    match types.get(t) {
        TypeData::Named(_) => {
            let origin = guff_types::named::named_origin(types, t);
            Some(guff_types::named::named_obj(types, origin))
        }
        _ => None,
    }
}

/// The type object that *owns* the fields of `typ` — the one the field index
/// is keyed by.
///
/// The index is keyed by the type that writes the struct out
/// (`type T struct{…}`), because that is the declaration honnef's `namedType`
/// walks. A defined type over another struct type — weaviate's
/// `type ObjTuple tuple[Replica]`, or a plain `type Alias base` — declares no
/// fields of its own and is absent from it.
///
/// Upstream never asks whose fields they are: it takes
/// `CoreType(TypeOf(node)).Fields()` and uses the field *objects*. The struct
/// behind the defined type is the same struct, so its fields are the same
/// objects, and one of them names the owner.
fn field_owner_obj(types: &TypeArena, fields: &FieldModel, typ: TypeId) -> Option<ObjectId> {
    if let Some(o) = named_origin_obj(types, typ) {
        if fields.arity.contains_key(&o) {
            return Some(o);
        }
    }
    let st_id = struct_type_of(types, typ)?;
    let TypeData::Struct(st) = types.get(st_id) else {
        return None;
    };
    (0..st.num_fields()).find_map(|i| fields.owner.get(&st.field(i)).copied())
}

/// The `Struct` behind `T` or `*T`, following aliases and the named type's
/// underlying.
fn struct_type_of(types: &TypeArena, typ: TypeId) -> Option<TypeId> {
    let mut t = unalias_readonly(types, typ).underlying(types);
    if let TypeData::Pointer(p) = types.get(t) {
        t = unalias_readonly(types, p.elem()).underlying(types);
    }
    matches!(types.get(t), TypeData::Struct(_)).then_some(t)
}

/// Does `typ`'s method set — its own methods and, recursively, those of its
/// embedded fields — contain a method `pred` accepts?
///
/// honnef's (6.4) "embedded fields that have exported methods (recursively)"
/// and (6.3) "embedded fields that help implement interfaces" both ask a
/// question of this shape.
fn method_set_has(
    types: &TypeArena,
    objects: &ObjectArena,
    typ: TypeId,
    depth: u32,
    pred: &dyn Fn(&str) -> bool,
) -> bool {
    if depth > 8 {
        return false;
    }
    let mut t = unalias_readonly(types, typ);
    if let TypeData::Pointer(p) = types.get(t.underlying(types)) {
        t = unalias_readonly(types, p.elem());
    }
    if let TypeData::Named(n) = types.get(t) {
        for i in 0..n.num_methods() {
            if pred(n.method(i).name(objects)) {
                return true;
            }
        }
    }
    // An embedded *interface* contributes every method it declares.
    let u = t.underlying(types);
    if let TypeData::Interface(iface) = types.get(u) {
        for i in 0..iface.num_explicit_methods() {
            if pred(iface.explicit_method(i).name(objects)) {
                return true;
            }
        }
        for i in 0..iface.num_embeddeds() {
            if method_set_has(types, objects, iface.embedded_type(i), depth + 1, pred) {
                return true;
            }
        }
        return false;
    }
    if let TypeData::Struct(st) = types.get(u) {
        for i in 0..st.num_fields() {
            let f = st.field(i);
            let embedded = matches!(objects.get(f), ObjectData::Var(v) if v.embedded());
            if !embedded {
                continue;
            }
            if let Some(ft) = f.typ(objects) {
                if method_set_has(types, objects, ft, depth + 1, pred) {
                    return true;
                }
            }
        }
    }
    false
}

/// honnef (6.5): an embedded struct that has an exported field, recursively.
fn has_exported_field(types: &TypeArena, objects: &ObjectArena, typ: TypeId, depth: u32) -> bool {
    if depth > 8 {
        return false;
    }
    let Some(st_id) = struct_type_of(types, typ) else {
        return false;
    };
    let TypeData::Struct(st) = types.get(st_id) else {
        return false;
    };
    for i in 0..st.num_fields() {
        let f = st.field(i);
        let name = f.name(objects);
        if is_exported(name) {
            return true;
        }
        let embedded = matches!(objects.get(f), ObjectData::Var(v) if v.embedded());
        if embedded {
            if let Some(ft) = f.typ(objects) {
                if has_exported_field(types, objects, ft, depth + 1) {
                    return true;
                }
            }
        }
    }
    false
}

/// honnef (6.1): `isNoCopyType` — a zero-sized struct with `Lock` and `Unlock`
/// methods, i.e. the `noCopy` sentinel `go vet` looks for. A field of that type
/// exists only to be found by a vet-style check, never to be read.
fn is_no_copy_type(types: &TypeArena, objects: &ObjectArena, typ: TypeId) -> bool {
    let Some(st_id) = struct_type_of(types, typ) else {
        return false;
    };
    let TypeData::Struct(st) = types.get(st_id) else {
        return false;
    };
    if st.num_fields() != 0 {
        return false;
    }
    let has = |name: &str| {
        method_set_has(types, objects, typ, 0, &|m: &str| m == name)
    };
    has("Lock") && has("Unlock")
}

/// The field half of honnef's use rules, which `attribute_uses` cannot reach
/// through `Info.Uses` alone.
///
/// - **(7.1) field accesses use fields**, and reading a *promoted* field reads
///   every embedded field on the path (`Selection.Index`).
/// - **unkeyed composite literals**: `T{1, 2}` names no field, so upstream
///   walks the struct and uses them all (`FieldWritesAreUses`, on by default).
/// - **(5.1) converting between equivalent structs** makes the two structs'
///   fields use *each other* — not used outright: with no other access both
///   sides are still reported (measured).
/// - **(5.2) converting to or from `unsafe.Pointer`** uses every field.
#[allow(clippy::too_many_arguments)]
/// Split a named struct declaration into the sub-trees each *field* owns.
///
/// Returns `None` for anything that is not a named struct type, which the
/// caller then attributes to the type object as a whole.
///
/// The struct's own name and type parameters stay with the type; each field's
/// type expression is charged to the field, because honnef's (7.2) edge runs
/// *from* the field. One `ast.Field` can declare several names, so the walk
/// keeps a running index into the `types.Struct`.
fn struct_field_owners<'a>(
    ts: &'a TypeSpec,
    fields: &FieldModel,
    type_obj: ObjectId,
) -> Option<Vec<(guff::walk::NodeRef<'a>, Vec<ObjectId>)>> {
    if ts.assign.0 != 0 {
        return None;
    }
    let Expr::StructType(st) = &ts.ty else {
        return None;
    };
    if !fields.arity.contains_key(&type_obj) {
        return None;
    }
    let mut out: Vec<(guff::walk::NodeRef<'a>, Vec<ObjectId>)> = Vec::new();
    if let Some(tp) = ts.type_params.as_ref() {
        out.push((guff::walk::NodeRef::FieldList(tp), vec![type_obj]));
    }
    let mut idx = 0usize;
    for field in &st.fields.list {
        let n = field.names.len().max(1);
        let mut owners: Vec<ObjectId> = Vec::new();
        for k in 0..n {
            if let Some(&f) = fields.by_index.get(&(type_obj, idx + k)) {
                owners.push(f);
            }
        }
        idx += n;
        if owners.is_empty() {
            // Fall back to the type so a field we could not line up never
            // silently drops its edges.
            owners.push(type_obj);
        }
        if let Some(ty) = field.ty.as_ref() {
            out.push((guff::walk::expr_ref(ty), owners));
        }
    }
    Some(out)
}

/// `linters.settings.unused`.
///
/// Only the two options that change *field* usedness are honoured.
/// `local-variables-are-used` makes locals candidates, and guff's unused is
/// package-level declarations and fields — that one is a scope change, not a
/// flag, and is left unimplemented.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Upstream's `FieldWritesAreUses`, default true: writing a field counts as
    /// using it. With it off, a field that is only ever written is unused.
    pub field_writes_are_uses: bool,
    /// Upstream's `PostStatementsAreReads`, default false: `x.f++` is a write
    /// only. With it on, it is a read as well.
    pub post_statements_are_reads: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            field_writes_are_uses: true,
            post_statements_are_reads: false,
        }
    }
}

/// Node ids of the selector expressions that sit in a **write** position.
///
/// honnef reaches these through `g.write`, which its assignment and increment
/// arms call instead of `g.read`: `x.f = v` writes `f` and only reads `x`, and
/// every `AssignStmt` left-hand side is a write — `x.f += 1` included, since
/// the token is never examined. guff attributes field uses from a flat walk,
/// so the write positions are collected once up front and consulted there.
fn collect_write_positions(
    files: &[guff::ast::File],
    info: &guff_types::api::Info,
    objects: &guff_types::arena::ObjectArena,
    opts: &Options,
) -> HashSet<u32> {
    let mut out = HashSet::default();
    // Every consumer of this set is a `FieldWritesAreUses` branch, and with the
    // option on upstream never takes one: `g.write(sel)` is `readSelectorExpr`,
    // the same thing a read does. Returning nothing keeps the default path
    // provably untouched.
    if opts.field_writes_are_uses {
        return out;
    }
    // `g.write`: only `*ast.ParenExpr` recurses. A write through `a[i]` or
    // `*p` reads the operand and stops, so those do not mark anything.
    fn note(e: &Expr, out: &mut HashSet<u32>) {
        match e {
            Expr::ParenExpr(p) => note(&p.x, out),
            Expr::SelectorExpr(sel) => {
                out.insert(sel.sel.id);
            }
            _ => {}
        }
    }
    for file in files {
        guff::walk::preorder(guff::walk::NodeRef::File(file), |n| {
            match n {
                guff::walk::NodeRef::AssignStmt(a) => {
                    // Every LHS, whatever the token: upstream never looks at
                    // it, so `v.written += "b"` is as much a pure write as
                    // `v.written = "b"` is.
                    for lhs in &a.lhs {
                        note(lhs, &mut out);
                    }
                }
                guff::walk::NodeRef::RangeStmt(r) => {
                    if let Some(k) = r.key.as_ref() {
                        note(k, &mut out);
                    }
                    if let Some(v) = r.value.as_ref() {
                        note(v, &mut out);
                    }
                }
                guff::walk::NodeRef::IncDecStmt(inc) if !opts.post_statements_are_reads => {
                    note(&inc.x, &mut out);
                }
                // `g.write(kv.Key, by)`: a keyed literal's key is a write, and
                // with the option off the `*ast.Ident` arm uses nothing. It
                // only matters now that the type checker records the key in
                // `Info.Uses` (`check.recordUse(key, fld)`), which it did not
                // before 2026-10-05.
                // Only a key that *is* a field: a map literal's key is an
                // ordinary expression, and `m{k: v}` reads `k`.
                guff::walk::NodeRef::CompositeLit(lit) => {
                    for elt in &lit.elts {
                        if let Expr::KeyValueExpr(kv) = elt {
                            if let Expr::Ident(key) = kv.key.as_ref() {
                                let is_field = info.uses.get(&key.id).is_some_and(|o| {
                                    matches!(
                                        objects.get(*o),
                                        guff_types::arena::ObjectData::Var(v) if v.is_field()
                                    )
                                });
                                if is_field {
                                    out.insert(key.id);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            true
        });
    }
    out
}

/// A declaration whose references belong to *it*, not to the function the walk
/// started from.
///
/// honnef threads an owner (`by`) through every statement, and
/// `g.decl(stmt.Decl, by)` charges a local `type`/`const` spec's body to the
/// object the spec declares. Charging it to the enclosing function instead
/// keeps everything the declaration mentions alive even when the declaration
/// is not — `type holder struct{ l leaf }` inside a live function would make
/// `leaf` look used, where upstream reports both.
fn skip_spec(n: guff::walk::NodeRef<'_>, skip: &HashSet<u32>) -> bool {
    if skip.is_empty() {
        return false;
    }
    match n {
        guff::walk::NodeRef::TypeSpec(ts) => skip.contains(&ts.name.id),
        guff::walk::NodeRef::ValueSpec(vs) => vs.names.iter().any(|id| skip.contains(&id.id)),
        _ => false,
    }
}

fn attribute_field_uses(
    info: &guff_types::api::Info,
    types: &TypeArena,
    objects: &ObjectArena,
    node: guff::walk::NodeRef<'_>,
    owners: &[ObjectId],
    fields: &FieldModel,
    edges: &mut HashMap<ObjectId, HashSet<ObjectId>>,
    opts: &Options,
    writes: &HashSet<u32>,
    skip: &HashSet<u32>,
) {
    let use_field = |edges: &mut HashMap<ObjectId, HashSet<ObjectId>>, f: ObjectId| {
        for owner in owners {
            edges.entry(*owner).or_default().insert(f);
        }
    };
    let use_all = |edges: &mut HashMap<ObjectId, HashSet<ObjectId>>,
                   owners: &[ObjectId],
                   typ: TypeId| {
        let Some(ty_obj) = field_owner_obj(types, fields, typ) else {
            return;
        };
        let Some(&n) = fields.arity.get(&ty_obj) else {
            return;
        };
        for i in 0..n {
            if let Some(&f) = fields.by_index.get(&(ty_obj, i)) {
                for owner in owners {
                    edges.entry(*owner).or_default().insert(f);
                }
            }
        }
    };
    // `preorder` stops the *whole* traversal on `false`; pruning one subtree is
    // `preorder_prune`. Using the wrong one here meant the first local `type`
    // declaration in a body ended the walk, so every composite literal after it
    // lost its field writes and the type's fields were all reported.
    guff::walk::preorder_prune(node, |n| {
        if skip_spec(n, skip) {
            return false;
        }
        match n {
            guff::walk::NodeRef::SelectorExpr(sel) => {
                let Some(selection) = info.selections.get(&sel.id) else {
                    return true;
                };
                // Walk the whole path: `o.p` on an embedded `promotedInner`
                // reads the embedded field as well as `p`, which is the only
                // thing keeping a plain embedded struct alive. honnef does the
                // same for a *method* selection — "by reading the selection, we
                // read all embedded fields that are part of the path" — where
                // the last index step names the method, not a field.
                let steps = match selection.kind() {
                    guff_types::selection::SelectionKind::FieldVal => selection.index(),
                    guff_types::selection::SelectionKind::MethodVal
                    | guff_types::selection::SelectionKind::MethodExpr => {
                        let idx = selection.index();
                        &idx[..idx.len().saturating_sub(1)]
                    }
                };
                // `else { g.read(node.X, by); g.write(node.Sel, by) }`: with
                // `field-writes-are-uses: false` a write selector is not read
                // at all — neither the field it names nor the embedded fields
                // the path crosses to reach it. Only `node.X` is read, and the
                // walk reaches that on its own if it is a selector too, which
                // is why `v.a.b = "x"` still uses `a` and a write to a
                // *promoted* field uses nothing.
                if writes.contains(&sel.sel.id) {
                    return true;
                }
                let mut cur = selection.recv();
                for step in steps.iter() {
                    let Some(ty_obj) = named_origin_obj(types, cur) else {
                        break;
                    };
                    let idx = *step as usize;
                    if let Some(&f) = fields.by_index.get(&(ty_obj, idx)) {
                        use_field(edges, f);
                    }
                    let Some(st_id) = struct_type_of(types, cur) else {
                        break;
                    };
                    let TypeData::Struct(st) = types.get(st_id) else {
                        break;
                    };
                    if idx >= st.num_fields() {
                        break;
                    }
                    let Some(next) = st.field(idx).typ(objects) else {
                        break;
                    };
                    cur = next;
                }
            }
            guff::walk::NodeRef::CompositeLit(lit) => {
                let Some(tv) = info.types.get(&lit.id) else {
                    return true;
                };
                if struct_type_of(types, tv.typ).is_none() {
                    return true;
                }
                let unkeyed = !lit.elts.is_empty()
                    && !lit
                        .elts
                        .iter()
                        .any(|e| matches!(e, Expr::KeyValueExpr(_)));
                // `if g.opts.FieldWritesAreUses && unkeyed { use every field }`
                // — with the option off an unkeyed literal uses none of them.
                if unkeyed && opts.field_writes_are_uses {
                    use_all(edges, owners, tv.typ);
                }
                // A keyed literal's keys are resolved by name here, which also
                // covers an instantiated generic, whose field object is a
                // substituted copy. (`Info.Uses` records keys too since the
                // type checker's `recordUse(key, fld)` was added; the write
                // set above keeps that from counting when writes are not uses.)
                if let Some(ty_obj) = field_owner_obj(types, fields, tv.typ) {
                    for elt in &lit.elts {
                        if let Expr::KeyValueExpr(kv) = elt {
                            if let Expr::Ident(key) = kv.key.as_ref() {
                                if let Some(&i) = fields.by_name.get(&(ty_obj, key.name.clone())) {
                                    if let Some(&f) = fields.by_index.get(&(ty_obj, i)) {
                                        // `g.write(kv.Key, by)` — the key of a
                                        // keyed literal is a write.
                                        if opts.field_writes_are_uses {
                                            use_field(edges, f);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            guff::walk::NodeRef::CallExpr(call) => {
                if call.args.len() != 1 {
                    return true;
                }
                let is_conversion = info
                    .types
                    .get(&call.fun.id())
                    .is_some_and(|tv| tv.mode == guff_types::operand::OperandMode::TypeExpr);
                if !is_conversion {
                    return true;
                }
                let Some(to) = info.types.get(&call.fun.id()).map(|tv| tv.typ) else {
                    return true;
                };
                let Some(from) = info.types.get(&call.args[0].id()).map(|tv| tv.typ) else {
                    return true;
                };
                // (5.2) unsafe.Pointer on either side uses every field of the
                // other, because the conversion reinterprets the layout.
                let unsafe_ptr = |t: TypeId| {
                    matches!(
                        types.get(unalias_readonly(types, t).underlying(types)),
                        TypeData::Basic(b) if b.kind() == guff_types::BasicKind::UnsafePointer
                    )
                };
                if unsafe_ptr(to) {
                    use_all(edges, owners, from);
                    return true;
                }
                if unsafe_ptr(from) {
                    use_all(edges, owners, to);
                    return true;
                }
                // (5.1) equivalent structs: field i of one uses field i of the
                // other, in both directions.
                let (Some(a), Some(b)) = (named_origin_obj(types, to), named_origin_obj(types, from))
                else {
                    return true;
                };
                if a == b {
                    return true;
                }
                let (Some(&na), Some(&nb)) = (fields.arity.get(&a), fields.arity.get(&b)) else {
                    return true;
                };
                if na != nb {
                    return true;
                }
                for i in 0..na {
                    if let (Some(&fa), Some(&fb)) =
                        (fields.by_index.get(&(a, i)), fields.by_index.get(&(b, i)))
                    {
                        edges.entry(fa).or_default().insert(fb);
                        edges.entry(fb).or_default().insert(fa);
                    }
                }
            }
            _ => {}
        }
        true
    });
}

/// Node ids of the plain identifiers that sit in a **write** position.
///
/// honnef's (9.7): "variable *reads* use variables, writes do not" — an
/// assignment's left-hand side reaches `g.write`, whose `*ast.Ident` arm marks
/// nothing. A package-level variable that is only ever assigned to is therefore
/// unused, however many times it is written.
///
/// (4.9) is the one exception: a write does count when the variable is a
/// package-level one **declared in a `_test.go` file** (a benchmark sink). The
/// file that matters is the one holding the declaration, not the one holding
/// the write.
///
/// This is not the `field-writes-are-uses` question — that option governs
/// `g.write`'s `*ast.SelectorExpr` arm, which is why
/// [`collect_write_positions`] is gated on it and this is not.
///
/// Called once per node from the shared walk in [`run`] rather than walking
/// the files itself: the package's AST is walked once for every collector that
/// only needs to see each node (V9-41).
fn note_ident_write_positions(
    n: guff::walk::NodeRef<'_>,
    info: &guff_types::api::Info,
    objects: &guff_types::arena::ObjectArena,
    pkg_scope: Option<guff_types::arena::ScopeId>,
    fset: &guff::position::FileSet,
    opts: &Options,
    out: &mut HashSet<u32>,
) {
    // `g.write`: `*ast.ParenExpr` recurses, `*ast.Ident` is the arm that
    // silences. Everything else either reads its operand (`a[i]`, `*p`) or is
    // the selector case [`collect_write_positions`] handles.
    #[allow(clippy::too_many_arguments)]
    fn note(
        e: &Expr,
        info: &guff_types::api::Info,
        objects: &guff_types::arena::ObjectArena,
        pkg_scope: Option<guff_types::arena::ScopeId>,
        fset: &guff::position::FileSet,
        out: &mut HashSet<u32>,
    ) {
        match e {
            Expr::ParenExpr(p) => note(&p.x, info, objects, pkg_scope, fset, out),
            Expr::Ident(id) => {
                if id.name == "_" {
                    return;
                }
                if let Some(obj) = info.uses.get(&id.id) {
                    // (4.9): a global declared in a test file is kept alive by
                    // the write.
                    let declared_in_test = fset
                        .file(guff::position::Pos(obj.pos(objects) as i64))
                        .is_some_and(|f| f.name().ends_with("_test.go"));
                    let is_global =
                        pkg_scope.is_some() && obj.parent(objects) == pkg_scope;
                    if declared_in_test && is_global {
                        return;
                    }
                }
                out.insert(id.id);
            }
            _ => {}
        }
    }
    match n {
        guff::walk::NodeRef::AssignStmt(a) => {
            for lhs in &a.lhs {
                note(lhs, info, objects, pkg_scope, fset, out);
            }
        }
        guff::walk::NodeRef::RangeStmt(r) => {
            if let Some(k) = r.key.as_ref() {
                note(k, info, objects, pkg_scope, fset, out);
            }
            if let Some(v) = r.value.as_ref() {
                note(v, info, objects, pkg_scope, fset, out);
            }
        }
        guff::walk::NodeRef::IncDecStmt(inc) if !opts.post_statements_are_reads => {
            note(&inc.x, info, objects, pkg_scope, fset, out);
        }
        _ => {}
    }
}

fn attribute_uses(
    info: &guff_types::api::Info,
    node: guff::walk::NodeRef<'_>,
    owners: &[ObjectId],
    local: &HashSet<ObjectId>,
    edges: &mut HashMap<ObjectId, HashSet<ObjectId>>,
    attributed: &mut HashSet<u32>,
    writes: &HashSet<u32>,
    skip: &HashSet<u32>,
) {
    guff::walk::preorder_prune(node, |n| {
        if skip_spec(n, skip) {
            return false;
        }
        if let guff::walk::NodeRef::Ident(id) = n {
            if let Some(target) = info.uses.get(&id.id) {
                // Mark it attributed either way: the "unreached ident is a
                // root" fallback must key on whether the *walk* saw it, not on
                // what it pointed at.
                attributed.insert(id.id);
                // The `Sel` of a write selector under
                // `field-writes-are-uses: false`. `attribute_field_uses`
                // declines the same node; the ident reaches the field object a
                // second way and has to decline too, or the gate does nothing.
                if writes.contains(&id.id) {
                    return true;
                }
                // Only a package-level declaration of this package can be
                // reached-or-not; an import, a local, a field is decided
                // elsewhere and storing it would grow the graph by an order of
                // magnitude for nothing.
                if local.contains(target) {
                    for owner in owners {
                        edges.entry(*owner).or_default().insert(*target);
                    }
                }
            }
        }
        true
    });
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let info = match pass.types_info() {
        Some(i) => i,
        None => return Ok(None),
    };
    let artifacts = match pass.pkg().type_artifacts.as_ref() {
        Some(a) => a,
        None => return Ok(None),
    };

    let fset = pass.fset().clone();
    let pkg_name = pass.pkg().name.as_str();
    let mut candidates = HashSet::default();
    let mut roots = HashSet::default();
    let mut const_groups: Vec<Vec<ObjectId>> = Vec::new();
    let mut method_recv_type: HashMap<ObjectId, ObjectId> = HashMap::default();
    let mut method_display: HashMap<ObjectId, String> = HashMap::default();
    let mut iface_method_names: HashSet<String> = HashSet::default();
    // Interface types whose methods have to be compared by signature rather
    // than by name: the generic declarations in this package, and the
    // instantiations of them the source writes. Upstream's `allInterfaces`
    // holds both (`g.interfaceTypes` plus `g.info.Instances`).
    let mut generic_ifaces: Vec<TypeId> = Vec::new();

    // Every method name any interface *type* mentions — including an anonymous
    // one written inline, which is how a package keeps a method private to
    // itself and still calls it:
    //
    //     if setReadSizer, ok := wrec.(interface{ setReadSize(*int) }); ok {
    //
    // Collecting only from `type X interface {…}` declarations missed those, so
    // caddy's `setReadSize` and `tlsNetConn` were reported unused. They were
    // invisible until the ill-typed count dropped and the package was analysed
    // at all (COMPAT-HARDENING §4, 15th session).
    //
    // The same walk feeds three more collectors that only need to see each
    // node once, in preorder: the identifiers in a write position, the local
    // `type`/`const` declarations of each function, and the struct type specs.
    // Each used to walk every file on its own (V9-41); their bodies below run
    // over the collected nodes in the order the separate walks met them.
    let opts = pass
        .settings::<Options>("unused")
        .copied()
        .unwrap_or_default();
    let pkg_scope = Some(artifacts.packages.get(artifacts.type_pkg).scope());
    let mut ident_writes: HashSet<u32> = HashSet::default();
    // Keyed by the `FuncDecl`'s address: every `DeclStmt` declaring a `type`
    // or `const` anywhere under that function, function literals included.
    let mut fn_decl_stmts: HashMap<usize, Vec<&guff::ast::DeclStmt>> = HashMap::default();
    // `(spec, in a generated file)` for every type spec, at any depth.
    let mut struct_specs: Vec<(&TypeSpec, bool)> = Vec::new();
    for file in pass.files() {
        let generated = is_generated_at(pass, file.file_start.0 as u32);
        for decl in &file.decls {
            let fn_key = match decl {
                Decl::FuncDecl(f) => Some(std::ptr::from_ref(f) as usize),
                _ => None,
            };
            let mut collect = |n| {
                note_ident_write_positions(
                    n,
                    info,
                    &artifacts.objects,
                    pkg_scope,
                    &fset,
                    &opts,
                    &mut ident_writes,
                );
                match n {
                    guff::walk::NodeRef::DeclStmt(ds) => {
                        let Some(key) = fn_key else {
                            return;
                        };
                        if matches!(
                            &ds.decl,
                            Decl::GenDecl(GenDecl { tok: Some(Token::TYPE | Token::CONST), .. })
                        ) {
                            fn_decl_stmts.entry(key).or_default().push(ds);
                        }
                    }
                    guff::walk::NodeRef::TypeSpec(ts) => struct_specs.push((ts, generated)),
                    _ => {}
                }
            };
            guff::walk::preorder_prune(guff::walk::decl_ref(decl), |n| {
                // A *generic* interface is skipped, and that is upstream's answer
                // rather than a simplification. staticcheck's unused builds a graph
                // edge from a concrete method to the interface method it implements,
                // and for an interface with type parameters it does not: dapr's
                //
                //     type streamer[T differ.Resource] interface { list(…) … }
                //     newResource[componentsapi.Component](…, new(components))
                //
                // leaves `(*components).list` unreachable, and golangci-lint reports
                // all four methods of all ten streamers — forty findings dapr
                // silences with `//nolint:unused`, which guff then called unused
                // directives. The non-generic form still counts as a use, which the
                // fixture pins beside this one.
                if let guff::walk::NodeRef::TypeSpec(spec) = n {
                    if spec.type_params.is_some()
                        && matches!(spec.ty, guff::ast::Expr::InterfaceType(_))
                    {
                        // Not a hole: the *signatures* decide, and they are asked
                        // below through `lenient_implements`. Adding these method
                        // names to the flat set would silence dapr's ten
                        // `streamer[T]` implementations, which upstream reports.
                        if let Some(Some(obj)) = info.defs.get(&spec.name.id) {
                            if let Some(t) = obj.typ(&artifacts.objects) {
                                generic_ifaces.push(t);
                            }
                        }
                        // The prune is this collector's alone; the others still
                        // see the subtree, in the same order a full walk would.
                        guff::walk::preorder(n, |m| {
                            collect(m);
                            true
                        });
                        return false;
                    }
                }
                if let guff::walk::NodeRef::InterfaceType(iface) = n {
                    for field in &iface.methods.list {
                        for name in &field.names {
                            iface_method_names.insert(name.name.clone());
                        }
                    }
                }
                collect(n);
                true
            });
        }
    }

    // The other half of `allInterfaces`, and the reason the skip above is a
    // skip rather than a hole:
    //
    //     for _, ins := range g.info.Instances {
    //         if typ, ok := ins.Type.(*types.Named); ok && typ.Obj().Pkg() == g.pkg {
    //             if iface, ok := typ.Underlying().(*types.Interface); ok {
    //                 allInterfaces[iface] = struct{}{}
    //
    // A generic interface *declaration* never matches a concrete method set —
    // its signatures still mention `T` — so upstream builds no edge from it,
    // which is why dapr's ten `streamer[T]` implementations are findings. An
    // *instantiation* written in the package (`var _ ResultRef[cty.Value] =
    // valueResultRef{}`) is a different type whose signatures are concrete, and
    // that one does match. Keying on `Info.Instances`, as upstream does, keeps
    // the two apart: dapr instantiates the generic *function*, opentofu names
    // the instantiated *interface*.
    for inst in info.instances.values() {
        let named = unalias_readonly(&artifacts.types, inst.typ);
        if !matches!(artifacts.types.get(named), TypeData::Named(_)) {
            continue;
        }
        let in_this_package = named_obj(&artifacts.types, named)
            .pkg(&artifacts.objects)
            .is_some_and(|p| p == artifacts.type_pkg);
        if !in_this_package {
            continue;
        }
        if matches!(
            artifacts.types.get(named.underlying(&artifacts.types)),
            TypeData::Interface(_)
        ) {
            generic_ifaces.push(named);
        }
    }

    // `(interface, [(method name, method signature)])`, resolved once.
    let iface_methods: Vec<(TypeId, Vec<(String, TypeId)>)> = {
        let mut types = artifacts.types.clone();
        let mut out = Vec::new();
        for &iface in &generic_ifaces {
            let under = iface.underlying(&types);
            let n =
                interface_num_methods(&mut types, &artifacts.objects, &artifacts.packages, under);
            let mut methods = Vec::with_capacity(n);
            for i in 0..n {
                let m =
                    interface_method(&mut types, &artifacts.objects, &artifacts.packages, under, i);
                if let Some(sig) = m.typ(&artifacts.objects) {
                    methods.push((m.name(&artifacts.objects).to_string(), sig));
                }
            }
            if !methods.is_empty() {
                out.push((iface, methods));
            }
        }
        out
    };

    for file in pass.files() {
        if is_generated_at(pass, file.file_start.0 as u32) {
            // `GeneratedIsUsed` (on by default) makes honnef `g.use(obj, nil)`
            // every object declared in a generated file — a root, not an
            // absence. Under reachability the difference is visible: dropping
            // them would strand everything they reference.
            for decl in &file.decls {
                match decl {
                    Decl::FuncDecl(f) => {
                        if let Some(Some(obj)) = info.defs.get(&f.name.id) {
                            roots.insert(*obj);
                        }
                    }
                    Decl::GenDecl(GenDecl { specs, .. }) => {
                        for spec in specs {
                            match spec {
                                Spec::TypeSpec(TypeSpec { name, .. }) => {
                                    if let Some(Some(obj)) = info.defs.get(&name.id) {
                                        roots.insert(*obj);
                                    }
                                }
                                Spec::ValueSpec(ValueSpec { names, .. }) => {
                                    for id in names {
                                        if let Some(Some(obj)) = info.defs.get(&id.id) {
                                            roots.insert(*obj);
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            continue;
        }
        for decl in &file.decls {
            match decl {
                Decl::FuncDecl(f) => {
                    let Some(Some(obj)) = info.defs.get(&f.name.id) else {
                        continue;
                    };
                    if let Some(recv) = &f.recv {
                        if let Some(field) = recv.list.first() {
                            if let Some(ty) = field.ty.as_ref() {
                                if let Some(type_ident) = recv_type_ident(ty) {
                                    // Receiver type Idents are usually uses, not defs.
                                    let type_obj =
                                        info.uses.get(&type_ident.id).copied().or_else(|| {
                                            info.defs.get(&type_ident.id).and_then(|d| *d)
                                        });
                                    if let Some(type_obj) = type_obj {
                                        method_recv_type.insert(*obj, type_obj);
                                    }
                                    // `(*T).M` for a pointer receiver, `T.M`
                                    // for a value one — upstream only wraps the
                                    // type in parentheses when it printed a `*`
                                    // (unused.go's `newObject`). guff wrapped
                                    // both, which `normalize.py`'s
                                    // `_UNUSED_METHOD_QUAL` was erasing along
                                    // with the whole qualifier.
                                    let ptr = matches!(ty, Expr::StarExpr(_));
                                    let printed = recv_type_name(ty)
                                        .unwrap_or_else(|| type_ident.name.clone());
                                    let qual = if ptr {
                                        format!("(*{printed}).")
                                    } else {
                                        format!("{printed}.")
                                    };
                                    method_display.insert(*obj, format!("{qual}{}", f.name.name));
                                }
                            }
                        }
                        // A *method* named `init` (or `main`, in package
                        // main) is used, receiver and all:
                        //
                        //     } else if decl.Name.Name == "init" {
                        //         // (1.5) packages use init functions
                        //         g.use(obj, nil)
                        //     } else if decl.Name.Name == "main" && g.pkg.Name() == "main" {
                        //
                        // The `decl.Recv == nil` guard sits on the *exported*
                        // branch above those two and on no other, so upstream
                        // cannot tell `func init()` from `func (d *Diff)
                        // init()` — and everything the method calls rides along
                        // (opentofu `internal/legacy/tofu/diff.go:226`).
                        if f.name.name == "_"
                            || f.name.name == "init"
                            || (f.name.name == "main" && pkg_name == "main")
                        {
                            roots.insert(*obj);
                        } else {
                            // (2.1) named types use exported methods — an
                            // *edge* from the type, `g.readSelection(m,
                            // named)`, not a root. A type nothing references is
                            // unused together with its exported methods, which
                            // is how upstream reports opentofu's
                            // `basicComponentFactory` and its four. The
                            // fixed-point loop below queues the method once its
                            // receiver type is reached.
                            //
                            // Upstream's own rule list says the opposite —
                            // "(8.1) Exported methods on concrete types are
                            // always marked as used" — and the code is what
                            // runs.
                            candidates.insert(*obj);
                        }
                        continue;
                    }
                    if f.name.name == "_"
                        || f.name.name == "init"
                        || is_exported(&f.name.name)
                    {
                        roots.insert(*obj);
                        continue;
                    }
                    if pkg_name == "main" && f.name.name == "main" {
                        roots.insert(*obj);
                        continue;
                    }
                    candidates.insert(*obj);
                }
                Decl::GenDecl(GenDecl { tok, specs, .. }) => {
                    let kind = matches!(tok, Some(Token::VAR | Token::CONST | Token::TYPE));
                    if !kind {
                        continue;
                    }
                    // honnef groups const specs by `astutil.GroupSpecs`: a spec
                    // joins the previous group only when it starts on the line
                    // right after the previous spec ends. A doc comment or a
                    // blank line starts a new group, so
                    // `const ( bucketCount = 256; /*doc*/ Exported = "…" )`
                    // does not let the exported member keep `bucketCount` alive
                    // (vault `helper/storagepacker`).
                    let mut decl_group: Vec<ObjectId> = Vec::new();
                    let mut prev_end_line: Option<i64> = None;
                    for spec in specs {
                        if *tok == Some(Token::CONST) {
                            let start_line = fset.position_for(spec.pos(), false).line;
                            let adjacent = prev_end_line == Some(start_line - 1);
                            if !adjacent && decl_group.len() > 1 {
                                const_groups.push(std::mem::take(&mut decl_group));
                            } else if !adjacent {
                                decl_group.clear();
                            }
                            prev_end_line = Some(fset.position_for(spec.end(), false).line);
                        }
                        match spec {
                            Spec::TypeSpec(TypeSpec { name, ty, .. }) => {
                                let Some(Some(obj)) = info.defs.get(&name.id) else {
                                    continue;
                                };
                                if name.name == "_" || is_exported(&name.name) {
                                    roots.insert(*obj);
                                } else {
                                    candidates.insert(*obj);
                                }
                                // Named interfaces are picked up by the
                                // whole-file sweep below; nothing extra to do
                                // here.
                            }
                            Spec::ValueSpec(ValueSpec { names, .. }) => {
                                for id in names {
                                    let Some(Some(obj)) = info.defs.get(&id.id) else {
                                        continue;
                                    };
                                    // honnef (9.9): an object named the blank
                                    // identifier is used — `g.use(obj, by)`.
                                    // Under reachability that has to be a root:
                                    // restic's
                                    //
                                    //     var _ = initDebug()
                                    //
                                    // is the only thing keeping six functions in
                                    // `internal/debug` alive, and skipping the
                                    // blank name outright dropped that edge.
                                    if id.name == "_" {
                                        roots.insert(*obj);
                                        continue;
                                    }
                                    if is_exported(&id.name) {
                                        roots.insert(*obj);
                                    } else {
                                        candidates.insert(*obj);
                                    }
                                    // honnef unused (10.1): const groups include
                                    // every non-blank name. If any member is
                                    // used, the whole group is marked used.
                                    if *tok == Some(Token::CONST) {
                                        decl_group.push(*obj);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    if *tok == Some(Token::CONST) && decl_group.len() > 1 {
                        const_groups.push(decl_group);
                    }
                }
                _ => {}
            }
        }
    }

    // ---- function-local `type` and `const` declarations --------------------
    //
    // honnef's `seeScope` sees every object in every scope, and `g.stmt`'s
    // `*ast.DeclStmt` arm calls the same `g.decl` the package level uses — so a
    // type or constant declared inside a function body is a candidate like any
    // other. Only *variables* are exempt: `LocalVariablesAreUsed` (on by
    // default) marks every non-field `*types.Var` used. The exported-is-used
    // rule is gated on `isGlobal`, so an exported *name* on a local declaration
    // does not save it — measured, `type Exported struct{}` inside a function
    // is reported.
    //
    // The owner is the enclosing function: when that function is itself unused
    // it is the finding, and `colorAndQuieten` marks everything it owns quiet.
    // beats declares `type io struct{}` inside a live test function in
    // `libbeat/reader/readjson/json_test.go` and never mentions it again, and
    // `type fields struct{…}` the same way in
    // `x-pack/metricbeat/module/prometheus/collector/counter_test.go`.
    let mut local_owner: HashMap<ObjectId, ObjectId> = HashMap::default();
    let mut local_spec_skip: HashSet<u32> = HashSet::default();
    let no_skip: HashSet<u32> = HashSet::default();
    for file in pass.files() {
        if is_generated_at(pass, file.file_start.0 as u32) {
            continue;
        }
        for decl in &file.decls {
            let Decl::FuncDecl(f) = decl else {
                continue;
            };
            let Some(Some(fn_obj)) = info.defs.get(&f.name.id) else {
                continue;
            };
            let fn_obj = *fn_obj;
            let key = std::ptr::from_ref(f) as usize;
            for ds in fn_decl_stmts.get(&key).into_iter().flatten() {
                let Decl::GenDecl(GenDecl { tok, specs, .. }) = &ds.decl else {
                    continue;
                };
                // Same `astutil.GroupSpecs` adjacency as the package level: a
                // spec joins the previous group only when it starts on the line
                // right after the previous one ends.
                let mut decl_group: Vec<ObjectId> = Vec::new();
                let mut prev_end_line: Option<i64> = None;
                for spec in specs {
                    if *tok == Some(Token::CONST) {
                        let start_line = fset.position_for(spec.pos(), false).line;
                        let adjacent = prev_end_line == Some(start_line - 1);
                        if !adjacent && decl_group.len() > 1 {
                            const_groups.push(std::mem::take(&mut decl_group));
                        } else if !adjacent {
                            decl_group.clear();
                        }
                        prev_end_line = Some(fset.position_for(spec.end(), false).line);
                    }
                    match spec {
                        Spec::TypeSpec(TypeSpec { name, .. }) => {
                            let Some(Some(obj)) = info.defs.get(&name.id) else {
                                continue;
                            };
                            local_spec_skip.insert(name.id);
                            if name.name == "_" {
                                // (9.9) objects named the blank identifier are used.
                                roots.insert(*obj);
                                continue;
                            }
                            candidates.insert(*obj);
                            local_owner.insert(*obj, fn_obj);
                        }
                        Spec::ValueSpec(ValueSpec { names, .. }) => {
                            for id in names {
                                let Some(Some(obj)) = info.defs.get(&id.id) else {
                                    continue;
                                };
                                local_spec_skip.insert(id.id);
                                if id.name == "_" {
                                    roots.insert(*obj);
                                    continue;
                                }
                                candidates.insert(*obj);
                                local_owner.insert(*obj, fn_obj);
                                decl_group.push(*obj);
                            }
                        }
                        _ => {}
                    }
                }
                if *tok == Some(Token::CONST) && decl_group.len() > 1 {
                    const_groups.push(decl_group);
                }
            }
        }
    }

    // ---- struct fields ---------------------------------------------------
    //
    // honnef models a named struct type as *owning* its fields
    // (`edgeKindOwn`). They are candidates in their own right, but a field is
    // reported only when its owner type is used: otherwise the type itself is
    // the finding and `colorAndQuieten` silences everything it owns.
    //
    // Only *named* struct types are tracked. (11.1) "anonymous struct types use
    // all their fields. we cannot deduplicate struct types, as that leads to
    // order-dependent reports." A type declared inside a function is named and
    // is tracked like any other (measured: `localStruct.dead` is a finding).
    let mut fields = FieldModel::default();
    let mut field_candidates: HashSet<ObjectId> = HashSet::default();
    let mut struct_type_objs: HashSet<ObjectId> = HashSet::default();
    // honnef spells every 6.x exemption as `g.use(field, typ)` — an edge from
    // the struct, not a root. That matters: the field's own (7.2) edge to its
    // type is what keeps an embedded type alive, so simply skipping the field
    // made `type hasExportedField` look unused.
    let mut field_exempt: Vec<(ObjectId, ObjectId)> = Vec::new();
    // A type declared *inside a function* has no `Info.Defs` entry in guff, so
    // the declaration site alone cannot name its object. Every such type is
    // referenced somewhere (a local type nothing mentions cannot exist), and an
    // object carries its own declaration position, so the use side supplies the
    // mapping. Upstream tracks these like any other named type — measured,
    // `type localStruct struct { dead int }` inside a used function reports
    // `dead`.
    let mut obj_by_pos: HashMap<u32, ObjectId> = HashMap::default();
    for obj in info.uses.values() {
        obj_by_pos.entry(obj.pos(&artifacts.objects)).or_insert(*obj);
    }
    for &(ts, generated) in &struct_specs {
        // The struct has to be *written out here*. honnef's `namedType`
        // walks the AST field list, so `type myConn tls.Conn` — a defined
        // type whose underlying `types.Struct` is the *imported* one, field
        // objects and all — contributes no fields. Reading the type instead
        // of the syntax made `crypto/tls`'s `ekm` and one of gin's
        // dependencies' `ctx` findings in caddy and gin, reported at
        // position 0 because an imported object carries none.
        // An alias (`type S = struct{…}`) declares no named type of its
        // own, so there is nothing to own the fields.
        if !matches!(ts.ty, Expr::StructType(_)) || ts.assign.0 != 0 {
            continue;
        }
        let type_obj = match info.defs.get(&ts.name.id).copied().flatten() {
            Some(o) => o,
            None => match obj_by_pos.get(&(ts.name.pos().0 as u32)) {
                Some(o) => *o,
                None => continue,
            },
        };
        let Some(typ) = type_obj.typ(&artifacts.objects) else {
            continue;
        };
        let Some(st_id) = struct_type_of(&artifacts.types, typ) else {
            continue;
        };
        let TypeData::Struct(st) = artifacts.types.get(st_id) else {
            continue;
        };
        struct_type_objs.insert(type_obj);
        let n_fields = st.num_fields();
        fields.arity.insert(type_obj, n_fields);
        // (6.6) `structs.HostLayout` marks the whole struct as
        // layout-sensitive, so every field of it is used.
        let host_layout = (0..n_fields).any(|i| {
            st.field(i)
                .typ(&artifacts.objects)
                .and_then(|t| named_origin_obj(&artifacts.types, t))
                .is_some_and(|o| {
                    o.name(&artifacts.objects) == "HostLayout"
                        && o.pkg(&artifacts.objects).is_some_and(|p| {
                            artifacts.packages.get(p).path() == "structs"
                        })
                })
        });
        for i in 0..n_fields {
            let field = st.field(i);
            let name = field.name(&artifacts.objects).to_string();
            fields.by_index.insert((type_obj, i), field);
            fields.owner.insert(field, type_obj);
            fields.by_name.insert((type_obj, name.clone()), i);
            if generated || host_layout || name == "_" || is_exported(&name) {
                // (6.2) exported fields are used; a blank one cannot be
                // referred to; a generated file's objects are all used.
                field_exempt.push((type_obj, field));
                continue;
            }
            let Some(ftyp) = field.typ(&artifacts.objects) else {
                continue;
            };
            // (6.1) a `noCopy` sentinel exists to be found by `go vet`,
            // never to be read.
            if is_no_copy_type(&artifacts.types, &artifacts.objects, ftyp) {
                field_exempt.push((type_obj, field));
                continue;
            }
            let embedded =
                matches!(artifacts.objects.get(field), ObjectData::Var(v) if v.embedded());
            if embedded {
                // (6.4) embedded fields that have exported methods,
                // (6.3) or that contribute a method some interface requires,
                // (6.5) or embedded structs that have exported fields.
                let exported_method = method_set_has(
                    &artifacts.types,
                    &artifacts.objects,
                    ftyp,
                    0,
                    &is_exported,
                );
                let iface_method = method_set_has(
                    &artifacts.types,
                    &artifacts.objects,
                    ftyp,
                    0,
                    &|m: &str| iface_method_names.contains(m),
                );
                if exported_method
                    || iface_method
                    || has_exported_field(&artifacts.types, &artifacts.objects, ftyp, 0)
                {
                    field_exempt.push((type_obj, field));
                    continue;
                }
            }
            field_candidates.insert(field);
        }
    }

    // honnef's graph is *reachability from a root* (`unused.go`'s `color`),
    // not a flat "is this referenced anywhere" count: a reference written
    // inside a dead function does not keep its target alive. dapr's
    // `recompileAll` is called only by `update` and `delete`, and nothing calls
    // those, so upstream reports all three; guff counted references, reported
    // only two, and then called the `//nolint:unused` over the third an unused
    // directive.
    //
    // Every use is attributed to the top-level declaration it sits in — that is
    // honnef's `by` argument to `g.use`. An `*ast.Ident` the walk does not
    // reach falls back to the old unconditional treatment: a lost edge would be
    // a false positive, while a spurious root only costs a missed report.
    // `linters.settings.unused`. With the defaults (`field-writes-are-uses:
    // true`) no edge below is skipped, so the settings are inert unless the
    // target's config turns one off.
    // `opts` is read above, before the shared walk.
    let mut writes = collect_write_positions(pass.files(), info, &artifacts.objects, &opts);
    writes.extend(ident_writes);
    let mut edges: HashMap<ObjectId, HashSet<ObjectId>> = HashMap::default();
    for (type_obj, field) in field_exempt {
        edges.entry(type_obj).or_default().insert(field);
    }
    let mut attributed: HashSet<u32> = HashSet::default();
    // Fields and every named struct type join `local`, so `attribute_uses`
    // records an edge to them. The struct types matter even when they are not
    // candidates — a type declared inside a function is what decides whether
    // its fields are reported or quiet.
    let mut local: HashSet<ObjectId> = candidates.union(&roots).copied().collect();
    local.extend(fields.owner.keys().copied());
    local.extend(struct_type_objs.iter().copied());
    for file in pass.files() {
        // honnef sees the objects of a generated file like any others but marks
        // them used (`GeneratedIsUsed`, on by default), so what they reference
        // stays alive. Skipping the file outright, as the candidate sweep below
        // does, would strand those edges.
        for decl in &file.decls {
            match decl {
                Decl::FuncDecl(f) => {
                    let Some(Some(obj)) = info.defs.get(&f.name.id) else {
                        continue;
                    };
                    attribute_uses(
                        info,
                        guff::walk::NodeRef::FuncDecl(f),
                        &[*obj],
                        &local,
                        &mut edges,
                        &mut attributed,
                        &writes,
                        &local_spec_skip,
                    );
                    attribute_field_uses(
                        info,
                        &artifacts.types,
                        &artifacts.objects,
                        guff::walk::NodeRef::FuncDecl(f),
                        &[*obj],
                        &fields,
                        &mut edges,
                        &opts,
                        &writes,
                        &local_spec_skip,
                    );
                    // The walk above skipped every local `type`/`const` spec;
                    // charge each one to the object it declares, exactly as the
                    // package-level arm below does. Without this their idents
                    // are never attributed and the "unreached ident is a root"
                    // fallback would resurrect whatever they mention.
                    let key = std::ptr::from_ref(f) as usize;
                    for ds in fn_decl_stmts.get(&key).into_iter().flatten() {
                        let Decl::GenDecl(GenDecl { specs, .. }) = &ds.decl else {
                            continue;
                        };
                        for spec in specs {
                            match spec {
                                Spec::TypeSpec(ts) => {
                                    let Some(Some(obj)) = info.defs.get(&ts.name.id) else {
                                        continue;
                                    };
                                    if let Some(field_owners) =
                                        struct_field_owners(ts, &fields, *obj)
                                    {
                                        for (node, owners) in field_owners {
                                            attribute_uses(
                                                info,
                                                node,
                                                &owners,
                                                &local,
                                                &mut edges,
                                                &mut attributed,
                                                &writes,
                                                &no_skip,
                                            );
                                            attribute_field_uses(
                                                info,
                                                &artifacts.types,
                                                &artifacts.objects,
                                                node,
                                                &owners,
                                                &fields,
                                                &mut edges,
                                                &opts,
                                                &writes,
                                                &no_skip,
                                            );
                                        }
                                        continue;
                                    }
                                    attribute_uses(
                                        info,
                                        guff::walk::NodeRef::TypeSpec(ts),
                                        &[*obj],
                                        &local,
                                        &mut edges,
                                        &mut attributed,
                                        &writes,
                                        &no_skip,
                                    );
                                    attribute_field_uses(
                                        info,
                                        &artifacts.types,
                                        &artifacts.objects,
                                        guff::walk::NodeRef::TypeSpec(ts),
                                        &[*obj],
                                        &fields,
                                        &mut edges,
                                        &opts,
                                        &writes,
                                        &no_skip,
                                    );
                                }
                                Spec::ValueSpec(vs) => {
                                    let owners: Vec<ObjectId> = vs
                                        .names
                                        .iter()
                                        .filter_map(|id| info.defs.get(&id.id).copied().flatten())
                                        .collect();
                                    if owners.is_empty() {
                                        continue;
                                    }
                                    attribute_uses(
                                        info,
                                        guff::walk::NodeRef::ValueSpec(vs),
                                        &owners,
                                        &local,
                                        &mut edges,
                                        &mut attributed,
                                        &writes,
                                        &no_skip,
                                    );
                                    attribute_field_uses(
                                        info,
                                        &artifacts.types,
                                        &artifacts.objects,
                                        guff::walk::NodeRef::ValueSpec(vs),
                                        &owners,
                                        &fields,
                                        &mut edges,
                                        &opts,
                                        &writes,
                                        &no_skip,
                                    );
                                }
                                _ => {}
                            }
                        }
                    }
                }
                Decl::GenDecl(GenDecl { tok, specs, .. }) => {
                    if !matches!(tok, Some(Token::VAR | Token::CONST | Token::TYPE)) {
                        continue;
                    }
                    for spec in specs {
                        match spec {
                            Spec::TypeSpec(ts) => {
                                let Some(Some(obj)) = info.defs.get(&ts.name.id) else {
                                    continue;
                                };
                                // honnef `namedType`: "Named structs are
                                // special in that their unexported fields are
                                // only used if they're being written to. That
                                // is, the fields are not used by the named type
                                // itself, **nor are the types of the fields**."
                                // (7.2) is an edge *from the field*.
                                //
                                // Charging a field's type expression to the
                                // struct instead is what kept
                                // `type outer struct { inner }` from ever
                                // reporting `inner`: the declaration of `outer`
                                // looked like a use of it.
                                if let Some(field_owners) =
                                    struct_field_owners(ts, &fields, *obj)
                                {
                                    for (node, owners) in field_owners {
                                        attribute_uses(
                                            info,
                                            node,
                                            &owners,
                                            &local,
                                            &mut edges,
                                            &mut attributed,
                                            &writes,
                                            &no_skip,
                                        );
                                        attribute_field_uses(
                                            info,
                                            &artifacts.types,
                                            &artifacts.objects,
                                            node,
                                            &owners,
                                            &fields,
                                            &mut edges,
                                            &opts,
                                            &writes,
                                            &no_skip,
                                        );
                                    }
                                    continue;
                                }
                                attribute_uses(
                                    info,
                                    guff::walk::NodeRef::TypeSpec(ts),
                                    &[*obj],
                                    &local,
                                    &mut edges,
                                    &mut attributed,
                                    &writes,
                                    &no_skip,
                                );
                                attribute_field_uses(
                                    info,
                                    &artifacts.types,
                                    &artifacts.objects,
                                    guff::walk::NodeRef::TypeSpec(ts),
                                    &[*obj],
                                    &fields,
                                    &mut edges,
                                    &opts,
                                    &writes,
                                    &no_skip,
                                );
                            }
                            Spec::ValueSpec(vs) => {
                                // honnef pairs `names[i]` with `values[i]`;
                                // charging the whole spec to every name it
                                // declares only ever keeps more alive.
                                let owners: Vec<ObjectId> = vs
                                    .names
                                    .iter()
                                    .filter_map(|id| info.defs.get(&id.id).copied().flatten())
                                    .collect();
                                if owners.is_empty() {
                                    continue;
                                }
                                attribute_uses(
                                    info,
                                    guff::walk::NodeRef::ValueSpec(vs),
                                    &owners,
                                    &local,
                                    &mut edges,
                                    &mut attributed,
                                    &writes,
                                    &no_skip,
                                );
                                attribute_field_uses(
                                    info,
                                    &artifacts.types,
                                    &artifacts.objects,
                                    guff::walk::NodeRef::ValueSpec(vs),
                                    &owners,
                                    &fields,
                                    &mut edges,
                                    &opts,
                                    &writes,
                                    &no_skip,
                                );
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // Calls through an *instantiated* generic receiver (`streamer[T].nextBatch`)
    // record the substituted method copy in `Uses`, which is a different
    // ObjectId from the declaration, so remember (receiver type name, method
    // name) too. `guff_types::object::func::func_origin` now maps a clone back
    // to the method the source declares (added for SA5010, COMPAT-HARDENING
    // 続き 280) and would do this more precisely; the name pair is what the
    // corpus has been gated on, so swapping it is its own measured change.
    let mut used_methods: HashSet<(String, String)> = HashSet::default();
    // Names that reachability can never retract: everything used that is not a
    // package-level declaration of this package — imported objects, locals,
    // fields. The receiver-type rules below match on names, and these were part
    // of the old flat set.
    let mut foreign_used_names: HashSet<String> = HashSet::default();
    // `used` starts empty and the roots go through the queue like any other
    // node: seeding it with them would make the very first `used.insert` say
    // "already there" and skip their outgoing edges.
    let mut used: HashSet<ObjectId> = HashSet::default();
    let mut queue: Vec<ObjectId> = roots.iter().copied().collect();

    // `//lint:ignore U1000` / `//lint:file-ignore U1000` is a *root*, not a
    // report-time filter. Upstream calls `g.use(obj, nil)` on every object the
    // directive covers, and then — for a `*types.TypeName` — on every method of
    // the named type and every field of the struct, wherever those are declared
    // (`unused/unused.go`, "use methods and fields of ignored types").
    //
    // nats-server puts `//lint:file-ignore U1000` at the top of
    // `jetstream_helpers_test.go`, which is where `type cluster` lives. Its
    // methods are spread over the other `*_test.go` files, so filtering by the
    // *method's* own position — which is all guff did — left
    // `(*cluster).addRaftNode` reported while golangci-lint stayed silent.
    // Seeding instead of filtering also fixes the other half: whatever an
    // ignored declaration references is now reachable, as upstream has it.
    let ignores = collect_lint_ignores(pass);
    if !ignores.is_empty() {
        for obj in local.iter().copied() {
            if ignores.covers(&fset, obj.pos(&artifacts.objects)) {
                queue.push(obj);
            }
        }
        // Methods of an ignored named type, declared in any file of the
        // package.
        for (method, recv_ty) in &method_recv_type {
            if ignores.covers(&fset, recv_ty.pos(&artifacts.objects)) {
                queue.push(*method);
            }
        }
        // And the other half of upstream's loop: "use methods **and fields** of
        // ignored types". A `//lint:ignore U1000` on the type covers its
        // fields, wherever the directive is written; the sweep above only
        // catches a field whose own line the directive covers.
        for (field, owner) in &fields.owner {
            if ignores.covers(&fset, owner.pos(&artifacts.objects)) {
                queue.push(*field);
            }
        }
    }
    for (id, obj) in &info.uses {
        if !attributed.contains(id) {
            queue.push(*obj);
        }
        // Both name-keyed sets take only uses that are *not* one of this
        // package's own declarations. A plain method call records the
        // declaration's own ObjectId and the reachability edge above already
        // carries it; letting the name rule fire there too would put every
        // called method back on the root set, which is what kept dapr's
        // `recompileAll` alive.
        if !candidates.contains(obj) {
            foreign_used_names.insert(obj.name(&artifacts.objects).to_string());
            if let Some(recv) = method_recv_base_name(&artifacts.types, &artifacts.objects, *obj) {
                used_methods.insert((recv, obj.name(&artifacts.objects).to_string()));
            }
        }
    }

    // Reachability, then the two name-keyed rules, to a fixed point: an
    // interface-satisfying method that becomes reachable can itself keep more
    // of the package alive.
    let mut used_type_names: HashSet<String> = HashSet::default();
    loop {
        while let Some(obj) = queue.pop() {
            if !used.insert(obj) {
                continue;
            }
            // Field names stay out: the receiver-type rules below match on
            // names, and a field that happens to share a type's name would
            // resurrect that type's interface-satisfying methods.
            if !fields.owner.contains_key(&obj) {
                used_type_names.insert(obj.name(&artifacts.objects).to_string());
            }
            if let Some(next) = edges.get(&obj) {
                queue.extend(next.iter().copied());
            }
        }

        // Both rules below queue only objects that are not used yet, so an
        // empty queue here *is* the fixed point. Re-queueing something already
        // reached would spin forever: the drain above would add nothing, the
        // rules would queue it again, and the loop would never see an empty
        // queue. (It did — two `unused` fixtures ran for minutes at 200% CPU.)
        for group in &const_groups {
            if group.iter().any(|obj| used.contains(obj)) {
                queue.extend(group.iter().copied().filter(|obj| !used.contains(obj)));
            }
        }

        // Methods that implement a package interface are used when their
        // receiver type is used (even if never called by name). Compare by type
        // *name* so hybrid typecheck ObjectId identity mismatches don't miss the
        // link.
        for (method, recv_ty) in &method_recv_type {
            if used.contains(method) || !candidates.contains(method) {
                continue;
            }
            let recv_name = recv_ty.name(&artifacts.objects);
            let known =
                used_type_names.contains(recv_name) || foreign_used_names.contains(recv_name);
            let name = method.name(&artifacts.objects);
            // (2.1) named types use exported methods, and (8.2) a used type
            // uses the methods that implement an interface. Both are edges out
            // of the *type*, so both need `known`.
            if known && (is_exported(name) || iface_method_names.contains(name)) {
                queue.push(*method);
                continue;
            }
            // The generic half of `allInterfaces`, which has to be asked by
            // *signature*. `streamer[T]`'s `list() ([]T, error)` and
            // `ResultRef[T]`'s `sigil(T)` declare methods the concrete types
            // also declare, under the same names; only the second is
            // compatible, because upstream's checker binds a **bare** type
            // parameter and nothing else (see `lenient_implements`). Names
            // alone cannot tell the two apart.
            if known && !iface_methods.is_empty() {
                if let Some(recv_typ) = recv_ty.typ(&artifacts.objects) {
                    let implements_one =
                        iface_methods.iter().any(|(iface, methods)| {
                            if !methods.iter().any(|(n, _)| n == name) {
                                return false;
                            }
                            let mut types = artifacts.types.clone();
                            lenient_implements::lenient_implements(
                                &mut types,
                                &artifacts.objects,
                                &artifacts.packages,
                                artifacts.type_pkg,
                                recv_typ,
                                *iface,
                                methods,
                            )
                            .is_some()
                        });
                    if implements_one {
                        queue.push(*method);
                        continue;
                    }
                }
            }
            let key = (recv_name.to_string(), name.to_string());
            if used_methods.contains(&key) {
                queue.push(*method);
            }
        }

        if queue.is_empty() {
            break;
        }
    }

    let mut pending = Vec::new();
    for obj in candidates {
        if used.contains(&obj) {
            continue;
        }
        // A function-local declaration is owned by its function. When the
        // function itself is unused it is the finding and `colorAndQuieten`
        // marks everything it owns quiet — measured, an unused `func deadFunc`
        // that declares a `type`/`const` yields one finding, not three.
        if let Some(owner) = local_owner.get(&obj) {
            if !used.contains(owner) {
                continue;
            }
        }
        let name = obj.name(&artifacts.objects);
        let pos = obj.pos(&artifacts.objects);
        if ignores.covers(&fset, pos) {
            continue;
        }
        let display = method_display
            .get(&obj)
            .cloned()
            .unwrap_or_else(|| name.to_string());
        // `fmt.Sprintf("%s %s is unused", uo.obj.Kind, uo.obj.Name)`
        // (honnef `lintcmd/lint.go`). guff omitted the kind entirely, which
        // `normalize.py` stripped off upstream's side to match — one of the six
        // rows COMPAT-HARDENING §5 carried as "unexamined".
        let kind = object_kind(&artifacts.objects, &artifacts.types, obj);
        pending.push((pos, format!("{kind} {display} is unused")));
    }

    // honnef reports a field only when its owner type is used. When the type
    // itself is unused it is the finding, and `colorAndQuieten` marks
    // everything it owns *quiet* — neither used nor reported. Measured:
    // `type plainInner struct { q int }` used by nothing yields one finding for
    // the type, none for `q`.
    for obj in field_candidates {
        if used.contains(&obj) {
            continue;
        }
        let Some(owner) = fields.owner.get(&obj) else {
            continue;
        };
        if !used.contains(owner) {
            continue;
        }
        let pos = obj.pos(&artifacts.objects);
        if ignores.covers(&fset, pos) {
            continue;
        }
        pending.push((pos, format!("field {} is unused", obj.name(&artifacts.objects))));
    }

    for (pos, message) in pending {
        pass.reportf(pos, message);
    }
    Ok(None)
}

/// `//lint:ignore U1000 …` and `//lint:file-ignore U1000 …`, honnef's own
/// suppression syntax: an object on an ignored line is *used*
/// (`unused/unused.go`, "all objects annotated with a //lint:ignore U1000 are
/// considered used").
///
/// Upstream keys on the line of the node the comment is attached to
/// (`ast.NewCommentMap`) — for a trailing comment that is the comment's own
/// line, for a doc comment the declaration below it — so both are recorded.
/// rclone writes one of each in `cmd/serve/docker`, on a `var` and on a `func`
/// that only the linux build uses.
///
/// The shared load parses without `PARSE_COMMENTS`, so the comments have to be
/// read back out of the source; line numbers are the same in either parse, so
/// only the file name has to line up.
#[derive(Default)]
struct LintIgnores {
    lines: HashSet<(String, i64)>,
    files: HashSet<String>,
}

impl LintIgnores {
    fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.files.is_empty()
    }

    fn covers(&self, fset: &guff::position::FileSet, pos: u32) -> bool {
        if self.is_empty() {
            return false;
        }
        let p = fset.position_for(guff::position::Pos(pos as i64), false);
        let base = base_name(&p.filename);
        self.files.contains(&base) || self.lines.contains(&(base, p.line))
    }
}

fn base_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(path)
        .to_string()
}

fn collect_lint_ignores(pass: &Pass<'_>) -> LintIgnores {
    use guff::parser::{parse_file, PARSE_COMMENTS};
    use guff::position::FileSet;

    let mut out = LintIgnores::default();
    for (index, path) in pass.pkg().compiled_go_files.iter().enumerate() {
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        // The type-checker already read this file; re-opening it makes the
        // kernel do the work twice.
        let owned;
        let src: &[u8] = match pass.pkg().source_bytes(index) {
            Some(b) => b,
            None => match std::fs::read(path) {
                Ok(b) => {
                    owned = b;
                    &owned
                }
                Err(_) => continue,
            },
        };
        // Cheap reject before the reparse: most files have no directive.
        if !src.windows(7).any(|w| w == b"//lint:") {
            continue;
        }
        let rfset = FileSet::new();
        let Ok(rfile) = parse_file(&rfset, name, src, PARSE_COMMENTS) else {
            continue;
        };
        for group in &rfile.comments {
            for comment in &group.list {
                let Some(rest) = comment.text.strip_prefix("//lint:") else {
                    continue;
                };
                let mut fields = rest.split(' ');
                let command = fields.next().unwrap_or("");
                let checks = fields.next().unwrap_or("");
                if !checks.split(',').any(|c| c == "U1000") {
                    continue;
                }
                match command {
                    "file-ignore" => {
                        out.files.insert(name.to_string());
                    }
                    "ignore" => {
                        let at = rfset.position_for(comment.pos(), false);
                        out.lines.insert((name.to_string(), at.line));
                        // A doc comment belongs to the declaration below it; a
                        // trailing one belongs to the code already on its line,
                        // and must not reach down to the next declaration.
                        if !is_trailing(src, at.offset) {
                            if let Some(line) = next_decl_line(&rfile, &rfset, group.end()) {
                                out.lines.insert((name.to_string(), line));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

/// Whether anything but whitespace precedes `offset` on its line.
fn is_trailing(src: &[u8], offset: i64) -> bool {
    let mut i = offset as usize;
    while i > 0 {
        i -= 1;
        match src.get(i) {
            Some(b'\n') => return false,
            Some(c) if c.is_ascii_whitespace() => {}
            Some(_) => return true,
            None => return false,
        }
    }
    false
}

/// Line of the first declaration or spec that starts at or after `pos`.
fn next_decl_line(
    file: &guff::ast::File,
    fset: &guff::position::FileSet,
    pos: guff::position::Pos,
) -> Option<i64> {
    let mut best: Option<guff::position::Pos> = None;
    let mut consider = |p: guff::position::Pos| {
        if p.0 >= pos.0 && best.is_none_or(|b| p.0 < b.0) {
            best = Some(p);
        }
    };
    for decl in &file.decls {
        consider(decl.pos());
        if let Decl::GenDecl(GenDecl { specs, .. }) = decl {
            for spec in specs {
                consider(spec.pos());
            }
        }
    }
    // Statements too. Upstream keys on `dir.Node.Pos()`, and `ast.NewCommentMap`
    // associates a directive inside a function body with the *statement* below
    // it — so a `//lint:ignore U1000` over a local `type` declaration has to
    // land on that declaration, not reach past the end of the function to the
    // next top-level one. It used to: in a fixture where the next top-level
    // declaration was an unused type with a method, the stray ignore made both
    // of them look used.
    guff::walk::preorder(guff::walk::NodeRef::File(file), |n| {
        match n {
            guff::walk::NodeRef::BlockStmt(b) => {
                for stmt in &b.list {
                    consider(stmt.pos());
                }
            }
            guff::walk::NodeRef::CaseClause(c) => {
                for stmt in &c.body {
                    consider(stmt.pos());
                }
            }
            guff::walk::NodeRef::CommClause(c) => {
                for stmt in &c.body {
                    consider(stmt.pos());
                }
            }
            _ => {}
        }
        true
    });
    best.map(|p| fset.position_for(p, false).line)
}

fn make_analyzer(run_despite_errors: bool) -> Analyzer {
    Analyzer {
        name: "unused",
        doc: "check for unused package-level declarations",
        url: "https://pkg.go.dev/honnef.co/go/tools/unused",
        run: run as RunFn,
        run_despite_errors,
        requires: vec![generated::analyzer()],
        fact_types: vec![],
    }
}

/// Default: skip ill-typed packages (matches honnef when types fail, and
/// avoids FP + wall cost on guff false-`ill_typed` packages).
pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| make_analyzer(false))
}

/// When `nolintlint` is also enabled, run on ill-typed packages so partial
/// type info can still mark live refs (restic `sys` field) and nolintlint
/// can report truly unused `//nolint:unused` directives.
pub fn analyzer_despite_errors() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| make_analyzer(true))
}

pub fn analyzers() -> Vec<&'static Analyzer> {
    vec![analyzer()]
}

pub fn analyzers_despite_errors() -> Vec<&'static Analyzer> {
    vec![analyzer_despite_errors()]
}
