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
mod method_sets;
mod unify;

// FxHash rather than SipHash: `run` builds and probes these maps for every
// object and identifier of the package (PERF_TASKS_V9 V9-16). Findings are
// collected in their iteration order, which is arbitrary, and put in upstream's
// before they are reported: see [`FirstMet`].
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use std::sync::OnceLock;

use guff::ast::{
    CallExpr, CompositeLit, Decl, Expr, GenDecl, Ident, SelectorExpr, Spec, StructType, TypeSpec,
    ValueSpec,
};
use guff::position::FileSet;
use guff::token::Token;
use guff::walk::{expr_ref, NodeRef};
use guff_analysis::code::is_generated_at;
use guff_analysis::passes::facts::generated;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_types::api::Info;
use guff_types::arena::{
    ObjectArena, ObjectData, ObjectId, PackageArena, ScopeArena, ScopeId, TypeArena, TypeData,
    TypeId,
};
use guff_types::named::named_obj;
use guff_types::unalias_readonly;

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

/// honnef's `origin`: a use of an instantiated method or field is a use of the
/// one the source declares. `box[int]{}.get()` records the substituted copy in
/// `Info.Uses`, and only the declaration is a node of the graph.
fn origin_of(objects: &ObjectArena, obj: ObjectId) -> ObjectId {
    match objects.get(obj) {
        ObjectData::Func(_) => guff_types::object::func::func_origin(objects, obj),
        ObjectData::Var(_) => guff_types::object::var::var_origin(objects, obj),
        _ => obj,
    }
}

/// The order in which the walk of upstream's `graph.entry` first meets each of
/// `wanted`.
///
/// `SerializedGraph.Results` lists the unused objects in the order their nodes
/// were created: at the declaration, or at a use written before it. The order
/// decides which finding of a line `uniq-by-line` keeps, and which three of a
/// text `max-same-issues` does.
///
/// What upstream uses outright (a `//go:linkname` target, say) is never in
/// `wanted`, so only the walk over the declarations matters.
struct FirstMet<'a> {
    info: &'a Info,
    types: &'a TypeArena,
    objects: &'a ObjectArena,
    scopes: &'a ScopeArena,
    packages: &'a PackageArena,
    pkg_scope: Option<ScopeId>,
    fset: &'a FileSet,
    opts: &'a Options,
    wanted: HashSet<ObjectId>,
    order: HashMap<ObjectId, usize>,
}

impl FirstMet<'_> {
    fn walk(mut self, files: &[guff::ast::File]) -> HashMap<ObjectId, usize> {
        for file in files {
            for decl in &file.decls {
                self.read(guff::walk::decl_ref(decl));
            }
        }
        self.order
    }

    fn object(&mut self, obj: ObjectId) {
        let obj = origin_of(self.objects, obj);
        if self.wanted.contains(&obj) {
            let next = self.order.len();
            self.order.entry(obj).or_insert(next);
        }
    }

    /// `g.info.ObjectOf`: the definition before the use.
    fn object_of(&self, id: &Ident) -> Option<ObjectId> {
        match self.info.defs.get(&id.id) {
            Some(&Some(obj)) => Some(obj),
            _ => self.info.uses.get(&id.id).copied(),
        }
    }

    fn ident(&mut self, id: &Ident) {
        if let Some(obj) = self.object_of(id) {
            self.object(obj);
        }
    }

    /// `seeScope`: everything declared directly in a scope, by name, before
    /// anything written in it.
    fn scope(&mut self, node: u32) {
        let Some(&scope) = self.info.scopes.get(&node) else {
            return;
        };
        let scope = self.scopes.get(scope);
        for name in scope.names() {
            if let Some(obj) = scope.lookup_local(&name) {
                self.object(obj);
            }
        }
    }

    fn type_of(&self, e: &Expr) -> Option<TypeId> {
        self.info.types.get(&e.id()).map(|tv| tv.typ)
    }

    fn struct_fields(&self, st: TypeId) -> Vec<ObjectId> {
        match self.types.get(st) {
            TypeData::Struct(st) => (0..st.num_fields()).map(|i| st.field(i)).collect(),
            _ => Vec::new(),
        }
    }

    /// `read`, `stmt` and `decl`. Where upstream's order is the one the source
    /// is written in, the preorder walk is already right.
    fn read(&mut self, root: NodeRef<'_>) {
        guff::walk::preorder_prune(root, |n| {
            match n {
                NodeRef::Ident(id) => self.ident(id),
                // The function before its receiver.
                NodeRef::FuncDecl(fd) => self.ident(&fd.name),
                NodeRef::AssignStmt(a) => {
                    for lhs in &a.lhs {
                        self.write(lhs);
                    }
                    for rhs in &a.rhs {
                        self.read(expr_ref(rhs));
                    }
                    return false;
                }
                NodeRef::IncDecStmt(inc) => {
                    if self.opts.post_statements_are_reads {
                        self.read(expr_ref(&inc.x));
                    }
                    self.write(&inc.x);
                    return false;
                }
                NodeRef::RangeStmt(r) => {
                    self.scope(r.id);
                    for lhs in [&r.key, &r.value].into_iter().flatten() {
                        self.write(lhs);
                    }
                    self.read(expr_ref(&r.x));
                    self.read(NodeRef::BlockStmt(&r.body));
                    return false;
                }
                NodeRef::SelectorExpr(sel) => {
                    self.selector(sel);
                    return false;
                }
                NodeRef::CompositeLit(lit) => {
                    self.composite_lit(lit);
                    return false;
                }
                NodeRef::CallExpr(call) => {
                    self.read(expr_ref(&call.fun));
                    for arg in &call.args {
                        self.read(expr_ref(arg));
                    }
                    self.conversion(call);
                    return false;
                }
                // Each name is followed by what it is declared with:
                // `var a, b T` meets `a`, `T`, `b`. A type or a single value
                // the names share has been met once the second one comes.
                NodeRef::ValueSpec(vs) => {
                    for (i, name) in vs.names.iter().enumerate() {
                        self.ident(name);
                        if let (0, Some(ty)) = (i, &vs.ty) {
                            self.read(expr_ref(ty));
                        }
                        if let Some(value) = vs.values.get(i) {
                            self.read(expr_ref(value));
                        }
                    }
                    return false;
                }
                NodeRef::TypeSpec(ts) => {
                    self.ident(&ts.name);
                    if let Some(params) = &ts.type_params {
                        self.read(NodeRef::FieldList(params));
                    }
                    self.read(expr_ref(&ts.ty));
                    if let Expr::StructType(st) = &ts.ty {
                        self.host_layout(st);
                    }
                    return false;
                }
                NodeRef::StructType(st) => {
                    for field in &st.fields.list {
                        match &field.ty {
                            Some(ty) if field.names.is_empty() => self.embedded_field(ty),
                            _ => self.read(NodeRef::Field(field)),
                        }
                    }
                    return false;
                }
                NodeRef::Field(field) => {
                    if let Some(name) = field.names.first() {
                        self.ident(name);
                    }
                    if let Some(ty) = &field.ty {
                        self.read(expr_ref(ty));
                    }
                    for name in field.names.iter().skip(1) {
                        self.ident(name);
                    }
                    return false;
                }
                NodeRef::FuncType(n) => self.scope(n.id),
                NodeRef::BlockStmt(n) => self.scope(n.id),
                NodeRef::IfStmt(n) => self.scope(n.id),
                NodeRef::ForStmt(n) => self.scope(n.id),
                NodeRef::SwitchStmt(n) => self.scope(n.id),
                NodeRef::TypeSwitchStmt(n) => self.scope(n.id),
                NodeRef::CaseClause(n) => self.scope(n.id),
                NodeRef::CommClause(n) => self.scope(n.id),
                _ => {}
            }
            true
        });
    }

    /// `write`: a plain identifier that is assigned to is not met.
    fn write(&mut self, e: &Expr) {
        match e {
            Expr::Ident(id) => self.write_ident(id),
            Expr::ParenExpr(p) => self.write(&p.x),
            Expr::SelectorExpr(sel) if !self.opts.field_writes_are_uses => {
                self.read(expr_ref(&sel.x));
                self.write_ident(&sel.sel);
            }
            Expr::SelectorExpr(_) | Expr::IndexExpr(_) | Expr::StarExpr(_) => {
                self.read(expr_ref(e));
            }
            _ => {}
        }
    }

    fn write_ident(&mut self, id: &Ident) {
        if let Some(obj) = self.object_of(id) {
            if is_test_sink(self.objects, self.pkg_scope, self.fset, obj) {
                self.object(obj);
            }
        }
    }

    /// `readSelectorExpr`: the embedded fields a promoted name goes through
    /// come after the name.
    fn selector(&mut self, sel: &SelectorExpr) {
        self.read(expr_ref(&sel.x));
        self.ident(&sel.sel);
        let Some(selection) = self.info.selections.get(&sel.id) else {
            return;
        };
        if let Some((_, path)) = selection.index().split_last() {
            for f in method_sets::path_fields(self.types, self.objects, selection.recv(), path) {
                self.object(f);
            }
        }
        self.object(selection.obj());
    }

    fn composite_lit(&mut self, lit: &CompositeLit) {
        if let Some(ty) = &lit.ty {
            self.read(expr_ref(ty));
        }
        // An element `{…}` of a `[]*T` has the type `*T`, which is no struct.
        let st = self
            .info
            .types
            .get(&lit.id)
            .and_then(|tv| core_struct(self.types, tv.typ));
        let Some(st) = st else {
            for elt in &lit.elts {
                self.read(expr_ref(elt));
            }
            return;
        };
        if !matches!(lit.elts.first(), Some(Expr::KeyValueExpr(_))) {
            if self.opts.field_writes_are_uses && !lit.elts.is_empty() {
                for f in self.struct_fields(st) {
                    self.object(f);
                }
            }
            for elt in &lit.elts {
                self.read(expr_ref(elt));
            }
            return;
        }
        for elt in &lit.elts {
            match elt {
                Expr::KeyValueExpr(kv) if !self.opts.field_writes_are_uses => {
                    self.write(&kv.key);
                    self.read(expr_ref(&kv.value));
                }
                _ => self.read(expr_ref(elt)),
            }
        }
        if !self.opts.field_writes_are_uses {
            return;
        }
        for elt in &lit.elts {
            let Expr::KeyValueExpr(kv) = elt else { continue };
            let Expr::Ident(key) = kv.key.as_ref() else { continue };
            let Some(field) = self.object_of(key) else { continue };
            for f in self.path_to(st, origin_of(self.objects, field)) {
                self.object(f);
            }
        }
    }

    /// The embedded fields between the struct `st` and `field`, which a key
    /// may name although it is promoted (Go 1.27).
    fn path_to(&self, st: TypeId, field: ObjectId) -> Vec<ObjectId> {
        let mut seen: HashSet<TypeId> = HashSet::default();
        let mut level = vec![(st, Vec::new())];
        while !level.is_empty() {
            let mut next = Vec::new();
            for (st, path) in level {
                if !seen.insert(st) {
                    continue;
                }
                for f in self.struct_fields(st) {
                    if origin_of(self.objects, f) == field {
                        return path;
                    }
                    let embedded =
                        matches!(self.objects.get(f), ObjectData::Var(v) if v.embedded());
                    let inner = f.typ(self.objects).filter(|_| embedded);
                    if let Some(inner) = inner.and_then(|t| struct_type_of(self.types, t)) {
                        let mut path = path.clone();
                        path.push(f);
                        next.push((inner, path));
                    }
                }
            }
            level = next;
        }
        Vec::new()
    }

    /// Converting between two structs, or a struct and an `unsafe.Pointer`,
    /// uses their fields.
    fn conversion(&mut self, call: &CallExpr) {
        let [arg] = call.args.as_slice() else {
            return;
        };
        if call.ellipsis.is_valid() {
            return;
        }
        let (Some(dst), Some(src)) = (self.type_of(&call.fun), self.type_of(arg)) else {
            return;
        };
        let unsafe_pointer = |t: TypeId| {
            matches!(
                self.types.get(unalias_readonly(self.types, t).underlying(self.types)),
                TypeData::Basic(b) if b.kind() == guff_types::BasicKind::UnsafePointer
            )
        };
        match (core_struct_deref(self.types, dst), core_struct_deref(self.types, src)) {
            (Some(dst), Some(src)) => {
                for (d, s) in self.struct_fields(dst).into_iter().zip(self.struct_fields(src)) {
                    self.object(d);
                    self.object(s);
                }
            }
            (None, Some(src)) if unsafe_pointer(dst) => self.all_fields(src),
            (Some(dst), None) if unsafe_pointer(src) => self.all_fields(dst),
            _ => {}
        }
    }

    /// `useAllFieldsRecursively`.
    fn all_fields(&mut self, typ: TypeId) {
        let under = unalias_readonly(self.types, typ).underlying(self.types);
        if let TypeData::Array(a) = self.types.get(under) {
            self.all_fields(a.elem());
            return;
        }
        for f in self.struct_fields(under) {
            self.object(f);
            if let Some(t) = f.typ(self.objects) {
                self.all_fields(t);
            }
        }
    }

    /// (6.6): a named struct with a `structs.HostLayout` uses all its fields.
    fn host_layout(&mut self, st: &StructType) {
        let marked = st.fields.list.iter().any(|field| {
            field
                .ty
                .as_ref()
                .and_then(|ty| self.type_of(ty))
                .is_some_and(|t| is_host_layout(self.types, self.objects, self.packages, t))
        });
        if marked {
            if let Some(tv) = self.info.types.get(&st.id) {
                self.all_fields(tv.typ);
            }
        }
    }

    /// `embeddedField`: the field, what its type is written with (the package,
    /// a type argument), and only then the type. Two or more type arguments are
    /// not looked at.
    fn embedded_field(&mut self, ty: &Expr) {
        let mut parts = Vec::new();
        let mut ty = ty;
        loop {
            match ty {
                Expr::Ident(id) => {
                    self.ident(id);
                    for part in parts {
                        self.read(expr_ref(part));
                    }
                    if let Some(&typ) = self.info.uses.get(&id.id) {
                        self.object(typ);
                    }
                    return;
                }
                Expr::StarExpr(s) => ty = &s.x,
                Expr::SelectorExpr(s) => {
                    parts.push(s.x.as_ref());
                    // The loop ends at `Sel`, which is an `Ident`, not an `Expr`.
                    self.ident(&s.sel);
                    for part in parts {
                        self.read(expr_ref(part));
                    }
                    return;
                }
                Expr::IndexExpr(i) => {
                    parts.push(i.index.as_ref());
                    ty = &i.x;
                }
                Expr::IndexListExpr(i) => ty = &i.x,
                _ => return,
            }
        }
    }
}

/// (4.9): a package-level variable **declared in a `_test.go` file** is used by
/// a write to it (a benchmark sink).
fn is_test_sink(
    objects: &ObjectArena,
    pkg_scope: Option<ScopeId>,
    fset: &FileSet,
    obj: ObjectId,
) -> bool {
    pkg_scope.is_some()
        && obj.parent(objects) == pkg_scope
        && fset
            .file(guff::position::Pos(obj.pos(objects) as i64))
            .is_some_and(|f| f.name().ends_with("_test.go"))
}

/// Whether `typ` is `structs.HostLayout`, or an alias of it.
fn is_host_layout(
    types: &TypeArena,
    objects: &ObjectArena,
    packages: &PackageArena,
    typ: TypeId,
) -> bool {
    // A pointer to it is no marker.
    matches!(types.get(unalias_readonly(types, typ)), TypeData::Named(_))
        && named_origin_obj(types, typ).is_some_and(|o| {
            o.name(objects) == "HostLayout"
                && o.pkg(objects).is_some_and(|p| packages.get(p).path() == "structs")
        })
}

/// The struct that is `typeutil.CoreType(typ)`: for a type parameter, the one
/// every type its constraint allows has.
fn core_struct(types: &TypeArena, typ: TypeId) -> Option<TypeId> {
    let typ = unalias_readonly(types, typ);
    let mut core = typ.underlying(types).underlying(types);
    if matches!(types.get(typ), TypeData::TypeParam(_)) {
        let TypeData::Interface(i) = types.get(core) else {
            return None;
        };
        let terms = i.cached_typeset()?.term_types()?;
        let mut unders = terms.iter().map(|t| unalias_readonly(types, *t).underlying(types));
        core = unders.next()?;
        if unders.any(|u| u != core) {
            return None;
        }
    }
    matches!(types.get(core), TypeData::Struct(_)).then_some(core)
}

/// [`core_struct`] of `T` or `*T` (`typeutil.Dereference`).
fn core_struct_deref(types: &TypeArena, typ: TypeId) -> Option<TypeId> {
    match types.get(unalias_readonly(types, typ).underlying(types)) {
        TypeData::Pointer(p) => core_struct(types, p.elem()),
        _ => core_struct(types, typ),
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

/// honnef (6.1): `isNoCopyType` — a named struct without fields whose only
/// methods are `Lock()` and/or `Unlock()`, i.e. the `noCopy` sentinel `go vet`
/// looks for. A field of that type exists only to be found by a vet-style
/// check, never to be read. A pointer to one is not a sentinel.
fn is_no_copy_type(types: &TypeArena, objects: &ObjectArena, typ: TypeId) -> bool {
    let t = unalias_readonly(types, typ);
    if !matches!(types.get(t), TypeData::Named(_)) {
        return false;
    }
    let TypeData::Named(n) = types.get(guff_types::named::named_origin(types, t)) else {
        return false;
    };
    if !matches!(types.get(t.underlying(types)), TypeData::Struct(st) if st.num_fields() == 0) {
        return false;
    }
    matches!(n.num_methods(), 1 | 2)
        && (0..n.num_methods()).all(|i| {
            let m = n.method(i);
            matches!(m.name(objects), "Lock" | "Unlock")
                && m.typ(objects).is_some_and(|sig| {
                    matches!(types.get(sig), TypeData::Signature(s)
                        if guff_types::tuple::tuple_len(types, s.params()) == 0
                            && guff_types::tuple::tuple_len(types, s.results()) == 0)
                })
        })
}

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

/// The field half of honnef's use rules, which [`note_uses`] cannot reach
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
fn note_field_uses(
    n: guff::walk::NodeRef<'_>,
    cx: &AttributeCx<'_>,
    owners: &[ObjectId],
    edges: &mut HashMap<ObjectId, HashSet<ObjectId>>,
) {
    let AttributeCx {
        info,
        types,
        objects,
        fields,
        opts,
        writes,
        ..
    } = *cx;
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
    match n {
        guff::walk::NodeRef::SelectorExpr(sel) => {
            let Some(selection) = info.selections.get(&sel.id) else {
                return;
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
                return;
            }
            for f in method_sets::path_fields(types, objects, selection.recv(), steps) {
                if fields.owner.contains_key(&f) {
                    use_field(edges, f);
                }
            }
        }
        guff::walk::NodeRef::CompositeLit(lit) => {
            let Some(tv) = info.types.get(&lit.id) else {
                return;
            };
            if struct_type_of(types, tv.typ).is_none() {
                return;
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
                return;
            }
            let is_conversion = info
                .types
                .get(&call.fun.id())
                .is_some_and(|tv| tv.mode == guff_types::operand::OperandMode::TypeExpr);
            if !is_conversion {
                return;
            }
            let Some(to) = info.types.get(&call.fun.id()).map(|tv| tv.typ) else {
                return;
            };
            let Some(from) = info.types.get(&call.args[0].id()).map(|tv| tv.typ) else {
                return;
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
                return;
            }
            if unsafe_ptr(from) {
                use_all(edges, owners, to);
                return;
            }
            // (5.1) equivalent structs: field i of one uses field i of the
            // other, in both directions.
            let (Some(a), Some(b)) = (named_origin_obj(types, to), named_origin_obj(types, from))
            else {
                return;
            };
            if a == b {
                return;
            }
            let (Some(&na), Some(&nb)) = (fields.arity.get(&a), fields.arity.get(&b)) else {
                return;
            };
            if na != nb {
                return;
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
                    if is_test_sink(objects, pkg_scope, fset, *obj) {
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

/// Everything the attribution walk reads but does not change: one per package.
struct AttributeCx<'a> {
    info: &'a guff_types::api::Info,
    types: &'a TypeArena,
    objects: &'a ObjectArena,
    local: &'a HashSet<ObjectId>,
    fields: &'a FieldModel,
    opts: &'a Options,
    writes: &'a HashSet<u32>,
}

/// Charge every use under `node` to `owners`: the identifier half
/// ([`note_uses`]) and the field half ([`note_field_uses`]) of honnef's use
/// rules, in one walk.
///
/// The two used to walk the same sub-tree one after the other, with the same
/// pruning (`skip_spec` and nothing else); both only add edges, so visiting
/// each node once for both leaves the graph the same (V9-46).
fn attribute(
    cx: &AttributeCx<'_>,
    node: guff::walk::NodeRef<'_>,
    owners: &[ObjectId],
    edges: &mut HashMap<ObjectId, HashSet<ObjectId>>,
    attributed: &mut HashSet<u32>,
    skip: &HashSet<u32>,
) {
    // `preorder` stops the *whole* traversal on `false`; pruning one subtree is
    // `preorder_prune`. Using the wrong one here meant the first local `type`
    // declaration in a body ended the walk, so every composite literal after it
    // lost its field writes and the type's fields were all reported.
    guff::walk::preorder_prune(node, |n| {
        if skip_spec(n, skip) {
            return false;
        }
        note_uses(n, cx, owners, edges, attributed);
        note_field_uses(n, cx, owners, edges);
        true
    });
}

/// The identifier half of honnef's use rules: an identifier whose `Info.Uses`
/// object is one of this package's declarations uses it.
fn note_uses(
    n: guff::walk::NodeRef<'_>,
    cx: &AttributeCx<'_>,
    owners: &[ObjectId],
    edges: &mut HashMap<ObjectId, HashSet<ObjectId>>,
    attributed: &mut HashSet<u32>,
) {
    let guff::walk::NodeRef::Ident(id) = n else {
        return;
    };
    let Some(target) = cx.info.uses.get(&id.id) else {
        return;
    };
    // Mark it attributed either way: the "unreached ident is a
    // root" fallback must key on whether the *walk* saw it, not on
    // what it pointed at.
    attributed.insert(id.id);
    // The `Sel` of a write selector under
    // `field-writes-are-uses: false`. `note_field_uses` declines
    // the same node; the ident reaches the field object a second
    // way and has to decline too, or the gate does nothing.
    if cx.writes.contains(&id.id) {
        return;
    }
    // Only a package-level declaration of this package can be
    // reached-or-not; an import, a local, a field is decided
    // elsewhere and storing it would grow the graph by an order of
    // magnitude for nothing.
    let target = origin_of(cx.objects, *target);
    if cx.local.contains(&target) {
        for owner in owners {
            edges.entry(*owner).or_default().insert(target);
        }
    }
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
    // Upstream's `allInterfaces`: every interface type written in the package
    // that lists something (`g.interfaceTypes`), and the instances of the
    // package's own generic interfaces (`g.info.Instances`).
    let mut ifaces: Vec<TypeId> = Vec::new();

    // Interfaces are collected wherever they are written, an anonymous one
    // inline included, which is how a package keeps a method private to itself
    // and still calls it:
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
    let mut type_specs: Vec<(&TypeSpec, bool)> = Vec::new();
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
                    guff::walk::NodeRef::TypeSpec(ts) => type_specs.push((ts, generated)),
                    _ => {}
                }
            };
            guff::walk::preorder(guff::walk::decl_ref(decl), |n| {
                if let guff::walk::NodeRef::InterfaceType(iface) = n {
                    if !iface.methods.list.is_empty() {
                        ifaces.extend(info.types.get(&iface.id).map(|tv| tv.typ));
                    }
                }
                collect(n);
                true
            });
        }
    }

    // `if typ, ok := ins.Type.(*types.Named); ok && typ.Obj().Pkg() == g.pkg`
    for inst in info.instances.values() {
        let named = inst.typ;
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
            ifaces.push(named);
        }
    }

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
                                        // `func (p *plainAlias) M()` is a
                                        // method of the type the alias names.
                                        let type_obj = type_obj
                                            .typ(&artifacts.objects)
                                            .and_then(|t| named_origin_obj(&artifacts.types, t))
                                            .unwrap_or(type_obj);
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
                            Spec::TypeSpec(TypeSpec { name, .. }) => {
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
    let mut named_types: Vec<(ObjectId, TypeId)> = Vec::new();
    for &(ts, generated) in &type_specs {
        // `if !tspec.Assign.IsValid() { g.namedTypes = append(…) }`
        if ts.assign.0 != 0 {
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
        named_types.push((type_obj, typ));
        // The struct has to be *written out here*. honnef's `namedType`
        // walks the AST field list, so `type myConn tls.Conn` — a defined
        // type whose underlying `types.Struct` is the *imported* one, field
        // objects and all — contributes no fields. Reading the type instead
        // of the syntax made `crypto/tls`'s `ekm` and one of gin's
        // dependencies' `ctx` findings in caddy and gin, reported at
        // position 0 because an imported object carries none.
        // An alias (`type S = struct{…}`) declares no named type of its
        // own, so there is nothing to own the fields.
        if !matches!(ts.ty, Expr::StructType(_)) {
            continue;
        }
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
                .is_some_and(|t| {
                    is_host_layout(&artifacts.types, &artifacts.objects, &artifacts.packages, t)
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
            let embedded =
                matches!(artifacts.objects.get(field), ObjectData::Var(v) if v.embedded());
            if !embedded && is_no_copy_type(&artifacts.types, &artifacts.objects, ftyp) {
                field_exempt.push((type_obj, field));
                continue;
            }
            // (6.5) embedded structs that have exported fields. (6.3) and (6.4),
            // which ask about methods, are `method_sets`'.
            if embedded && has_exported_field(&artifacts.types, &artifacts.objects, ftyp, 0) {
                field_exempt.push((type_obj, field));
                continue;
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
    // (2.1) named types use exported methods, an edge out of the *type*.
    for (method, recv_ty) in &method_recv_type {
        if is_exported(method.name(&artifacts.objects)) {
            edges.entry(*recv_ty).or_default().insert(*method);
        }
    }
    for (type_obj, used) in method_sets::method_set_edges(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        &named_types,
        &ifaces,
        &field_candidates,
    ) {
        edges.entry(type_obj).or_default().insert(used);
    }
    let mut attributed: HashSet<u32> = HashSet::default();
    // Fields and every named struct type join `local`, so [`note_uses`]
    // records an edge to them. The struct types matter even when they are not
    // candidates — a type declared inside a function is what decides whether
    // its fields are reported or quiet.
    let mut local: HashSet<ObjectId> = candidates.union(&roots).copied().collect();
    local.extend(fields.owner.keys().copied());
    local.extend(struct_type_objs.iter().copied());
    let cx = AttributeCx {
        info,
        types: &artifacts.types,
        objects: &artifacts.objects,
        local: &local,
        fields: &fields,
        opts: &opts,
        writes: &writes,
    };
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
                    attribute(&cx, guff::walk::NodeRef::FuncDecl(f), &[*obj], &mut edges, &mut attributed, &local_spec_skip);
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
                                            attribute(&cx, node, &owners, &mut edges, &mut attributed, &no_skip);
                                        }
                                        continue;
                                    }
                                    attribute(&cx, guff::walk::NodeRef::TypeSpec(ts), &[*obj], &mut edges, &mut attributed, &no_skip);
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
                                    attribute(&cx, guff::walk::NodeRef::ValueSpec(vs), &owners, &mut edges, &mut attributed, &no_skip);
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
                                        attribute(&cx, node, &owners, &mut edges, &mut attributed, &no_skip);
                                    }
                                    continue;
                                }
                                attribute(&cx, guff::walk::NodeRef::TypeSpec(ts), &[*obj], &mut edges, &mut attributed, &no_skip);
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
                                attribute(&cx, guff::walk::NodeRef::ValueSpec(vs), &owners, &mut edges, &mut attributed, &no_skip);
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }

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
        // The named types an ignored declaration stands for: itself, or what it
        // aliases ("ignoring the alias should ignore the aliased type").
        let mut ignored_types: HashSet<ObjectId> = HashSet::default();
        for obj in local.iter().copied() {
            if ignores.covers(&fset, obj.pos(&artifacts.objects)) {
                queue.push(obj);
                if !matches!(artifacts.objects.get(obj), ObjectData::TypeName(_)) {
                    continue;
                }
                let Some(typ) = obj.typ(&artifacts.objects) else {
                    continue;
                };
                let named = unalias_readonly(&artifacts.types, typ);
                if matches!(artifacts.types.get(named), TypeData::Named(_)) {
                    ignored_types.extend(named_origin_obj(&artifacts.types, named));
                }
            }
        }
        // Methods of an ignored named type, declared in any file of the
        // package.
        for (method, recv_ty) in &method_recv_type {
            if ignored_types.contains(recv_ty) {
                queue.push(*method);
            }
        }
        // And the other half of upstream's loop: "use methods **and fields** of
        // ignored types". A `//lint:ignore U1000` on the type covers its
        // fields, wherever the directive is written; the sweep above only
        // catches a field whose own line the directive covers.
        for (field, owner) in &fields.owner {
            if ignored_types.contains(owner) {
                queue.push(*field);
            }
        }
    }
    for (id, obj) in &info.uses {
        if !attributed.contains(id) {
            queue.push(origin_of(&artifacts.objects, *obj));
        }
    }

    // Reachability, then the const-group and method-set rules, to a fixed point: an
    // interface-satisfying method that becomes reachable can itself keep more
    // of the package alive.
    loop {
        while let Some(obj) = queue.pop() {
            if !used.insert(obj) {
                continue;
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
        pending.push((obj, pos, format!("{kind} {display} is unused")));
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
        pending.push((obj, pos, format!("field {} is unused", obj.name(&artifacts.objects))));
    }

    if pending.len() > 1 {
        let wanted: HashSet<ObjectId> = pending.iter().map(|(obj, ..)| *obj).collect();
        let met = FirstMet {
            info,
            types: &artifacts.types,
            objects: &artifacts.objects,
            scopes: &artifacts.scopes,
            packages: &artifacts.packages,
            pkg_scope,
            fset: &fset,
            opts: &opts,
            wanted,
            order: HashMap::default(),
        }
        .walk(pass.files());
        pending.sort_by_key(|(obj, pos, _)| (met.get(obj).copied().unwrap_or(usize::MAX), *pos));
    }
    for (_, pos, message) in pending {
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
        if memchr::memmem::find(&src, b"//lint:").is_none() {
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
