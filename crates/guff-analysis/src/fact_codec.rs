//! Facts on their way from a package to its importers, and their persistent form.
//!
//! Complements the in-memory [`super::FactStore`] with an encoding used by the
//! runner's persistent facts cache (golangci `runner_action_cache.go`).
//! Object identity is `(pkg_path, objectpath)`; package facts use an empty
//! objectpath.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use guff_packages::TypecheckArtifacts;
use guff_types::arena::{ObjectData, ObjectId, PackageId};
use guff_types::{objectpath_object, signature_recv, ObjectPathEncoder, VarKind};
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::Value;

use super::facts::StoredFact;
use super::{Fact, FactStore};

/// One fact as importers receive it: named by paths, so it means the same in
/// every arena.
///
/// Equivalent to golangci-lint's `goanalysis.Fact`. It is made once, by the
/// package that exports the fact (or when that is read from the cache), and
/// every package it reaches shares it: facts hold nothing arena-specific, so
/// there is nothing to translate on the way (V9-119).
pub struct WireFact {
    /// Import path of the owning package.
    pub pkg_path: Arc<str>,
    /// Non-empty only for object facts (objectpath relative to the owning
    /// package). Empty = package fact.
    pub object_path: String,
    pub fact: Box<dyn Fact>,
}

impl WireFact {
    /// The persistent form: `[package path, object path, fact type, payload]`.
    pub fn to_json(&self) -> Option<Vec<u8>> {
        serde_json::to_vec(&(
            &*self.pkg_path,
            &self.object_path,
            self.fact.type_name(),
            self.fact.encode_payload(),
        ))
        .ok()
    }

    /// Reads [`Self::to_json`] back; `None` when the bytes are not that, or no
    /// decoder accepts the payload.
    pub fn from_json(bytes: &[u8]) -> Option<Self> {
        let (pkg_path, object_path, fact_type, payload): (Arc<str>, String, String, Value) =
            serde_json::from_slice::<(String, String, String, Value)>(bytes)
                .ok()
                .map(|(p, o, t, v)| (p.into(), o, t, v))?;
        Some(Self {
            pkg_path,
            object_path,
            fact: decode_fact(&fact_type, payload)?,
        })
    }
}

impl std::fmt::Debug for WireFact {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WireFact")
            .field("pkg_path", &self.pkg_path)
            .field("object_path", &self.object_path)
            .field("fact_type", &self.fact.type_name())
            .finish_non_exhaustive()
    }
}

type FactDecoder = fn(&Value) -> Option<Box<dyn Fact>>;

/// Registered decoders by fact type name.
///
/// Written only while analyzers initialize, read for every fact that comes from
/// the cache by every worker at once — an `RwLock`, so the readers do not queue
/// behind each other (V9-106).
fn decoder_registry() -> &'static RwLock<HashMap<&'static str, FactDecoder>> {
    static REG: OnceLock<RwLock<HashMap<&'static str, FactDecoder>>> = OnceLock::new();
    REG.get_or_init(|| RwLock::new(HashMap::new()))
}

fn lookup_decoder(type_name: &str) -> Option<FactDecoder> {
    decoder_registry()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(type_name)
        .copied()
}

/// Register a decoder for `type_name`. Safe to call multiple times (last wins).
///
/// Analyzers that define private fact types should call this from their
/// `analyzer()` singleton initializer.
pub fn register_fact_decoder(type_name: &'static str, decode: FactDecoder) {
    decoder_registry()
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(type_name, decode);
}

/// Decode a fact payload previously produced by [`Fact::encode_payload`].
pub fn decode_fact(type_name: &str, payload: Value) -> Option<Box<dyn Fact>> {
    let decode = lookup_decoder(type_name)?;
    decode(&payload)
}

/// Reports whether a fact about `obj` may be visible to a package that imports
/// the one being encoded; `owned` says that `obj` belongs to the latter.
///
/// Port of golangci-lint's `exportedFrom` (`goanalysis/runner_checker.go`),
/// which its `objectFactVisible` applies to every fact read across an import:
/// a package-level function or variable is reachable only through a direct
/// import of its own package, so its facts stop there. Methods, fields, types
/// and constants can surface through another package's API and travel on.
fn exported_from(obj: ObjectId, owned: bool, artifacts: &TypecheckArtifacts) -> bool {
    let objects = &artifacts.objects;
    match objects.get(obj) {
        ObjectData::Func(_) => {
            owned && obj.exported(objects)
                || obj
                    .typ(objects)
                    .is_some_and(|sig| signature_recv(&artifacts.types, sig).is_some())
        }
        ObjectData::Var(v) => v.kind() == VarKind::Field || owned,
        ObjectData::TypeName(_) | ObjectData::Const(_) => true,
        ObjectData::Nil(_) | ObjectData::Builtin(_) | ObjectData::PkgName(_) => false,
    }
}

/// The facts in `store` that importers of `current_pkg_path` can see, using
/// `artifacts` for objectpath resolution.
///
/// Facts [`exported_from`] rules out are left behind, and so are own facts that
/// cannot be addressed from a package scope (same as golangci dropping
/// non-`objectpath.For` objects). An inherited fact already has its address and
/// is handed on as it came.
pub fn outgoing_facts(
    store: FactStore,
    artifacts: &TypecheckArtifacts,
    current_pkg_path: &str,
) -> Vec<Arc<WireFact>> {
    let mut out = Vec::new();
    let mut paths = ObjectPathEncoder::new(
        &artifacts.types,
        &artifacts.packages,
        &artifacts.objects,
        &artifacts.scopes,
    );
    let current: Arc<str> = current_pkg_path.into();
    let wire_path = |owner: &str| {
        if owner == current_pkg_path {
            Arc::clone(&current)
        } else {
            owner.into()
        }
    };

    let (object_facts, package_facts) = store.into_facts();
    for (object, stored) in object_facts {
        let Some(owner_pkg) = object.pkg(&artifacts.objects) else {
            continue;
        };
        let owner_path = artifacts.packages.get(owner_pkg).path();
        if !exported_from(object, owner_path == current_pkg_path, artifacts) {
            continue;
        }
        let fact = match stored {
            StoredFact::Inherited(wire) => {
                out.push(wire);
                continue;
            }
            StoredFact::Own(fact) => fact,
        };
        let Ok(object_path) = paths.for_object(object) else {
            continue;
        };
        out.push(Arc::new(WireFact {
            pkg_path: wire_path(owner_path),
            object_path,
            fact,
        }));
    }

    for (package, stored) in package_facts {
        out.push(match stored {
            StoredFact::Inherited(wire) => wire,
            StoredFact::Own(fact) => Arc::new(WireFact {
                pkg_path: wire_path(artifacts.packages.get(package).path()),
                object_path: String::new(),
                fact,
            }),
        });
    }

    out
}

/// Put the facts every dependency in `sources` hands on into `store`, resolving
/// identities in `artifacts`.
///
/// Facts about the same object from different dependencies are the rule, not
/// the exception: a method's fact travels along every import path that leads
/// to its package, and on weaviate 72% of the facts an action received were
/// ones another dependency had already brought. Those are normally the same
/// `Arc`, and each `Arc` is resolved once (V9-118, V9-119).
///
/// Where two sources disagree about an object, the last one wins, as if the
/// lists had been written over each other in order: they are read backwards
/// and what is in `store` stays. Unresolvable facts are skipped (lenient,
/// matching golangci).
pub fn inherit_facts_into(
    sources: &[&[Arc<WireFact>]],
    artifacts: &TypecheckArtifacts,
    store: &mut FactStore,
) {
    let Some(largest) = sources.iter().map(|facts| facts.len()).max() else {
        return;
    };
    // `find_by_path` scans every package of the arena, and the facts name a
    // handful of owners, so resolve each owner once per call (V9-20).
    let mut owners: FxHashMap<&str, Option<PackageId>> = FxHashMap::default();
    let mut seen: FxHashSet<*const WireFact> = FxHashSet::default();
    seen.reserve(largest);

    for wire in sources.iter().rev().flat_map(|facts| facts.iter().rev()) {
        if !seen.insert(Arc::as_ptr(wire)) {
            continue;
        }
        let owner_path = &*wire.pkg_path;
        let pkg = *owners
            .entry(owner_path)
            .or_insert_with(|| artifacts.packages.find_by_path(owner_path));
        let Some(pkg) = pkg else {
            continue;
        };
        if wire.object_path.is_empty() {
            store.inherit_package_fact(pkg, wire);
            continue;
        }
        if let Ok(obj) = objectpath_object(
            &artifacts.types,
            &artifacts.packages,
            &artifacts.objects,
            &artifacts.scopes,
            pkg,
            &wire.object_path,
        ) {
            store.inherit_object_fact(obj, wire);
        }
    }
}

#[cfg(test)]
mod tests {
    use guff::parser::{parse_file, Mode};
    use guff::position::FileSet;
    use guff_types::scope::lookup as scope_lookup;
    use guff_types::{Checker, Config, ObjectId};

    use super::*;
    use crate::facts::StringFact;

    fn artifacts(src: &str) -> (TypecheckArtifacts, ObjectId) {
        let fset = FileSet::new();
        let file = parse_file(&fset, "t.go", src.as_bytes(), Mode::NONE).expect("parse");
        let mut check = Checker::new(Config::default());
        check.check_files(vec![file]);
        let scope = check.packages.get(check.pkg).scope();
        let obj = scope_lookup(&check.scopes, scope, "V").expect("V");
        let arts = TypecheckArtifacts {
            type_pkg: check.pkg,
            types: check.types,
            objects: check.objects,
            scopes: check.scopes,
            packages: check.packages,
            info: std::sync::Arc::new(check.info.clone()).into(),
        };
        (arts, obj)
    }

    fn wire(pkg_path: &str, object_path: &str, s: &str) -> Arc<WireFact> {
        Arc::new(WireFact {
            pkg_path: pkg_path.into(),
            object_path: object_path.into(),
            fact: Box::new(StringFact(s.into())),
        })
    }

    /// Out of the store, through the persistent form, into another store.
    #[test]
    fn object_and_package_facts_round_trip() {
        crate::facts::ensure_builtin_fact_decoders();
        let (arts, obj) = artifacts("package p\nvar V int\n");
        let pkg_path = arts.packages.get(arts.type_pkg).path().to_string();
        let mut store = FactStore::default();
        store.export_object_fact(obj, Box::new(StringFact("x".into())));
        store.export_package_fact(arts.type_pkg, Box::new(StringFact("pkg".into())));
        let outgoing = outgoing_facts(store, &arts, &pkg_path);
        assert_eq!(outgoing.len(), 2);
        assert_eq!(outgoing[0].object_path, "V");
        assert!(outgoing[1].object_path.is_empty());
        assert!(outgoing.iter().all(|w| *w.pkg_path == *pkg_path));

        let read_back: Vec<_> = outgoing
            .iter()
            .map(|w| Arc::new(WireFact::from_json(&w.to_json().unwrap()).unwrap()))
            .collect();
        let mut restored = FactStore::default();
        inherit_facts_into(&[&read_back], &arts, &mut restored);
        let mut fact = StringFact(String::new());
        assert!(restored.import_object_fact(obj, &mut fact));
        assert_eq!(fact.0, "x");
        assert!(restored.import_package_fact(arts.type_pkg, &mut fact));
        assert_eq!(fact.0, "pkg");
    }

    #[test]
    fn facts_nobody_can_decode_are_not_read() {
        crate::facts::ensure_builtin_fact_decoders();
        for bytes in [
            &br#"["p","V","NoSuchFactType","x"]"#[..],
            br#"["p","V","StringFact","not a StringFact"]"#,
            br#"["p","V","StringFact"]"#,
            b"",
        ] {
            assert!(WireFact::from_json(bytes).is_none());
        }
        assert!(decode_fact("NoSuchFactType", serde_json::json!("x")).is_none());
    }

    /// An inherited fact travels on as the same `Arc`; one the pass replaces
    /// does not (V9-119).
    #[test]
    fn inherited_facts_are_handed_on_unless_replaced() {
        let (arts, v) = artifacts("package p\nvar V int\ntype T struct{ F, G int }\n");
        let own = arts.packages.get(arts.type_pkg).path().to_string();
        let facts = [
            wire(&own, "T.UF0", "f"),
            wire(&own, "V", "v"),
            wire(&own, "", "pkg"),
        ];
        let mut store = FactStore::default();
        inherit_facts_into(&[&facts, &facts[..1]], &arts, &mut store);
        assert_eq!(store.all_object_facts().len(), 2);
        store.export_object_fact(v, Box::new(StringFact("new".into())));
        let out = outgoing_facts(store, &arts, &own);
        assert_eq!(out.len(), 3);
        for (path, inherited) in [("T.UF0", Some(&facts[0])), ("V", None), ("", Some(&facts[2]))] {
            let got = out.iter().find(|w| w.object_path == path).expect(path);
            match inherited {
                Some(w) => assert!(Arc::ptr_eq(got, w), "{path}"),
                None => {
                    let got = got.fact.as_any().downcast_ref::<StringFact>().unwrap();
                    assert_eq!(got.0, "new");
                }
            }
        }
    }

    /// Where dependencies disagree about a fact the last one wins, by whatever
    /// path it names the object (V9-118).
    #[test]
    fn inherit_facts_into_keeps_the_last_source_of_each_fact() {
        // `B`'s field is `A`'s: two paths, one object.
        let (mut arts, v) = artifacts(
            "package p\nvar V int\nvar W int\ntype A struct{ F int }\ntype B A\n",
        );
        let own = "example.com/p".to_string();
        arts.packages.get_mut(arts.type_pkg).set_path(own.as_str());
        let scope = arts.packages.get(arts.type_pkg).scope();
        let w = scope_lookup(&arts.scopes, scope, "W").expect("W");
        let owner = vec![
            wire(&own, "V", "v-owner"),
            wire(&own, "W", "w-owner"),
            wire(&own, "", "pkg-owner"),
            wire(&own, "B.UF0", "field-owner"),
        ];
        let importer = vec![
            wire(&own, "V", "v-importer"),
            wire(&own, "NoSuchObject", "unresolvable"),
            wire(&own, "", "pkg-importer"),
            wire(&own, "A.UF0", "field-importer"),
            wire("example.com/unknown", "V", "unknown"),
        ];
        let inherit = |sources: &[&[Arc<WireFact>]]| {
            let mut store = FactStore::default();
            inherit_facts_into(sources, &arts, &mut store);
            let field = objectpath_object(
                &arts.types, &arts.packages, &arts.objects, &arts.scopes, arts.type_pkg, "A.UF0",
            )
            .expect("A.F");
            let object = |obj| {
                let mut got = StringFact(String::new());
                assert!(store.import_object_fact(obj, &mut got));
                got.0
            };
            let mut pkg = StringFact(String::new());
            assert!(store.import_package_fact(arts.type_pkg, &mut pkg));
            assert_eq!(store.all_object_facts().len(), 3);
            [object(v), object(w), object(field), pkg.0]
        };
        assert_eq!(
            inherit(&[&owner, &importer]),
            ["v-importer", "w-owner", "field-importer", "pkg-importer"]
        );
        assert_eq!(
            inherit(&[&importer, &owner]),
            ["v-owner", "w-owner", "field-owner", "pkg-owner"]
        );
    }

    /// golangci-lint's `exportedFrom`: what a direct importer sees of the
    /// package's own facts, and what is left once they travel further.
    #[test]
    fn encode_keeps_only_facts_importers_can_see() {
        let (arts, _) = artifacts(
            "package p\nvar V int\nvar v int\nconst C = 1\nconst c = 1\n\
             type T struct{ F, f int }\ntype t struct{ G int }\n\
             func Fn() {}\nfunc fn() {}\nfunc (T) M() {}\nfunc (T) m() {}\nfunc (*t) N() {}\n",
        );
        let paths = |current: &str| {
            let mut store = FactStore::default();
            for obj in arts.objects.ids() {
                if obj.pkg(&arts.objects) == Some(arts.type_pkg) {
                    store.export_object_fact(obj, Box::new(StringFact("x".into())));
                }
            }
            store.export_package_fact(arts.type_pkg, Box::new(StringFact("pkg".into())));
            let mut paths: Vec<String> = outgoing_facts(store, &arts, current)
                .iter()
                .map(|f| f.object_path.clone())
                .collect();
            paths.sort();
            paths
        };

        let own = arts.packages.get(arts.type_pkg).path();
        let travels = ["", "C", "T", "T.M0", "T.M1", "T.UF0", "T.UF1", "c", "t", "t.M0", "t.UF0"];
        let mut direct = travels.to_vec();
        direct.extend(["Fn", "V", "v"]);
        direct.sort();
        assert_eq!(paths(own), direct);
        assert_eq!(paths("example.com/importer"), travels);

        // The same rule stops an inherited fact.
        let inherited: Vec<_> = direct.iter().map(|path| wire(own, path, "x")).collect();
        let mut store = FactStore::default();
        inherit_facts_into(&[&inherited], &arts, &mut store);
        let mut out: Vec<String> = outgoing_facts(store, &arts, "example.com/importer")
            .iter()
            .map(|f| f.object_path.clone())
            .collect();
        out.sort();
        assert_eq!(out, travels);
    }
}
