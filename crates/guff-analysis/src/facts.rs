//! Analysis facts — serializable predicates attached to objects or packages.
//!
//! Port of `go/analysis/analysis.go` (`Fact`, `ObjectFact`, `PackageFact`).
//! On-disk encoding lives in [`crate::fact_codec`].

use std::any::{Any, TypeId};
use std::sync::Arc;

use guff_types::arena::{ObjectId, PackageId};
use rustc_hash::FxHashMap;
use serde_json::{json, Value};

use crate::fact_codec::{register_fact_decoder, WireFact};

/// Identifies a concrete fact type (Go's `reflect.TypeOf(fact)`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FactTypeId(TypeId);

impl FactTypeId {
    pub fn of<T: 'static>() -> Self {
        Self(TypeId::of::<T>())
    }

    pub fn type_id(self) -> TypeId {
        self.0
    }
}

/// Intermediate fact produced during analysis.
///
/// Equivalent to `analysis.Fact`.
pub trait Fact: Any + Send + Sync {
    fn fact_type_id(&self) -> FactTypeId;
    fn as_any(&self) -> &dyn Any;
    fn clone_fact(&self) -> Box<dyn Fact>;

    /// Stable name used in the persistent facts cache (golangci gob type key).
    fn type_name(&self) -> &'static str;

    /// JSON payload of a persisted [`WireFact`].
    fn encode_payload(&self) -> Value;
}

/// A package together with an associated fact.
pub struct PackageFact {
    pub package: PackageId,
    pub fact: Box<dyn Fact>,
}

/// An object together with an associated fact.
pub struct ObjectFact {
    pub object: ObjectId,
    pub fact: Box<dyn Fact>,
}

/// A fact in a [`FactStore`], by where it came from.
pub(crate) enum StoredFact {
    /// Exported by the pass that owns the store.
    Own(Box<dyn Fact>),
    /// Brought by a dependency, and handed on to importers as it is.
    Inherited(Arc<WireFact>),
}

impl StoredFact {
    fn fact(&self) -> &dyn Fact {
        match self {
            Self::Own(fact) => &**fact,
            Self::Inherited(wire) => &*wire.fact,
        }
    }
}

/// In-memory fact store for a single analysis pass.
#[derive(Default)]
pub struct FactStore {
    object_facts: FxHashMap<(FactTypeId, ObjectId), StoredFact>,
    package_facts: FxHashMap<(FactTypeId, PackageId), StoredFact>,
}

impl FactStore {
    pub fn import_object_fact<F: Fact + Clone>(
        &self,
        object: ObjectId,
        fact: &mut F,
    ) -> bool {
        let id = FactTypeId::of::<F>();
        let Some(stored) = self.object_facts.get(&(id, object)) else {
            return false;
        };
        let Some(val) = stored.fact().as_any().downcast_ref::<F>() else {
            return false;
        };
        *fact = val.clone();
        true
    }

    pub fn export_object_fact(&mut self, object: ObjectId, fact: Box<dyn Fact>) {
        let id = fact.fact_type_id();
        self.object_facts.insert((id, object), StoredFact::Own(fact));
    }

    pub fn import_package_fact<F: Fact + Clone>(
        &self,
        package: PackageId,
        fact: &mut F,
    ) -> bool {
        let id = FactTypeId::of::<F>();
        let Some(stored) = self.package_facts.get(&(id, package)) else {
            return false;
        };
        let Some(val) = stored.fact().as_any().downcast_ref::<F>() else {
            return false;
        };
        *fact = val.clone();
        true
    }

    pub fn export_package_fact(&mut self, package: PackageId, fact: Box<dyn Fact>) {
        let id = fact.fact_type_id();
        self.package_facts.insert((id, package), StoredFact::Own(fact));
    }

    /// Take over a dependency's fact, unless the object already has one.
    pub(crate) fn inherit_object_fact(&mut self, object: ObjectId, wire: &Arc<WireFact>) {
        self.object_facts
            .entry((wire.fact.fact_type_id(), object))
            .or_insert_with(|| StoredFact::Inherited(Arc::clone(wire)));
    }

    /// Take over a dependency's fact, unless the package already has one.
    pub(crate) fn inherit_package_fact(&mut self, package: PackageId, wire: &Arc<WireFact>) {
        self.package_facts
            .entry((wire.fact.fact_type_id(), package))
            .or_insert_with(|| StoredFact::Inherited(Arc::clone(wire)));
    }

    /// The facts themselves: about objects, then about packages.
    #[allow(clippy::type_complexity)]
    pub(crate) fn into_facts(
        self,
    ) -> (
        impl Iterator<Item = (ObjectId, StoredFact)>,
        impl Iterator<Item = (PackageId, StoredFact)>,
    ) {
        (
            self.object_facts.into_iter().map(|((_, o), f)| (o, f)),
            self.package_facts.into_iter().map(|((_, p), f)| (p, f)),
        )
    }

    pub fn all_object_facts(&self) -> Vec<ObjectFact> {
        self.object_facts
            .iter()
            .map(|((_, object), fact)| ObjectFact {
                object: *object,
                fact: fact.fact().clone_fact(),
            })
            .collect()
    }

    pub fn all_package_facts(&self) -> Vec<PackageFact> {
        self.package_facts
            .iter()
            .map(|((_, package), fact)| PackageFact {
                package: *package,
                fact: fact.fact().clone_fact(),
            })
            .collect()
    }

    /// [`Self::all_object_facts`] without copying the facts.
    pub(crate) fn object_facts(&self) -> impl Iterator<Item = (ObjectId, &dyn Fact)> {
        self.object_facts
            .iter()
            .map(|((_, object), fact)| (*object, fact.fact()))
    }

    /// [`Self::all_package_facts`] without copying the facts.
    pub(crate) fn package_facts(&self) -> impl Iterator<Item = (PackageId, &dyn Fact)> {
        self.package_facts
            .iter()
            .map(|((_, package), fact)| (*package, fact.fact()))
    }

    pub fn is_empty(&self) -> bool {
        self.object_facts.is_empty() && self.package_facts.is_empty()
    }
}

/// Trivial fact type for unit tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StringFact(pub String);

impl Fact for StringFact {
    fn fact_type_id(&self) -> FactTypeId {
        FactTypeId::of::<Self>()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn clone_fact(&self) -> Box<dyn Fact> {
        Box::new(self.clone())
    }

    fn type_name(&self) -> &'static str {
        "StringFact"
    }

    fn encode_payload(&self) -> Value {
        json!({ "s": self.0 })
    }
}

fn decode_string_fact(payload: &Value) -> Option<Box<dyn Fact>> {
    let s = payload.get("s")?.as_str()?.to_string();
    Some(Box::new(StringFact(s)))
}

/// Register decoders for facts defined in this crate. Idempotent.
pub fn ensure_builtin_fact_decoders() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        register_fact_decoder("StringFact", decode_string_fact);
        crate::passes::facts::ctrlflow::register_ctrlflow_fact_decoder();
        crate::passes::facts::deprecated::register_deprecated_fact_decoder();
        crate::passes::facts::purity::register_purity_fact_decoder();
    });
}

#[cfg(test)]
mod tests {
    use guff::parser::{parse_file, Mode};
    use guff::position::FileSet;
    use guff_types::scope::lookup as scope_lookup;
    use guff_types::{Checker, Config};

    use super::*;

    #[test]
    fn export_and_import_object_fact() {
        let fset = FileSet::new();
        let file = parse_file(
            &fset,
            "t.go",
            b"package p\nvar V int\n",
            Mode::NONE,
        )
        .expect("parse");
        let mut check = Checker::new(Config::default());
        check.check_files(vec![file]);
        let obj = scope_lookup(&check.scopes, check.packages.get(check.pkg).scope(), "V")
            .expect("V");

        let mut store = FactStore::default();
        store.export_object_fact(obj, Box::new(StringFact("never returns".into())));

        let mut fact = StringFact(String::new());
        assert!(store.import_object_fact(obj, &mut fact));
        assert_eq!(fact.0, "never returns");
    }

    #[test]
    fn export_and_import_package_fact() {
        let fset = FileSet::new();
        let file = parse_file(&fset, "t.go", b"package p\n", Mode::NONE).expect("parse");
        let mut check = Checker::new(Config::default());
        check.check_files(vec![file]);
        let pkg = check.pkg;

        let mut store = FactStore::default();
        store.export_package_fact(pkg, Box::new(StringFact("checked".into())));

        let mut fact = StringFact(String::new());
        assert!(store.import_package_fact(pkg, &mut fact));
        assert_eq!(fact.0, "checked");
    }
}
