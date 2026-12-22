//! Serializable analysis facts (wire format + codec registry).
//!
//! Complements the in-memory [`super::FactStore`] with a stable encoding used
//! by the runner's persistent facts cache (golangci `runner_action_cache.go`).
//! Object identity is `(pkg_path, objectpath)`; package facts use an empty
//! objectpath.

use std::collections::HashMap;
use std::sync::{OnceLock, PoisonError, RwLock};

use guff_packages::TypecheckArtifacts;
use guff_types::arena::{ObjectData, ObjectId, PackageId};
use guff_types::{objectpath_object, signature_recv, ObjectPathEncoder, VarKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Fact, FactStore};

/// One fact on disk / across arena boundaries.
///
/// Equivalent to golangci-lint's `goanalysis.Fact`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EncodedFact {
    /// Import path of the owning package. Empty means "the package that
    /// produced this cache entry" (golangci backward-compat convention).
    #[serde(default)]
    pub pkg_path: String,
    /// Non-empty only for object facts ([`objectpath_for`] relative to the
    /// owning package). Empty = package fact.
    #[serde(default)]
    pub object_path: String,
    /// Stable fact type name (see [`Fact::type_name`]).
    pub fact_type: String,
    /// JSON payload produced by [`Fact::encode_payload`].
    pub payload: Value,
}

type FactDecoder = fn(&Value) -> Option<Box<dyn Fact>>;

/// Registered decoders by fact type name.
///
/// Written only while analyzers initialize, read for every decoded fact by
/// every worker at once — an `RwLock`, so the readers do not queue behind each
/// other (V9-106: a `Mutex` here was ~9% of gitea's CPU in lock wait/wake).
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

/// Encode the facts in `store` that importers can see, using `artifacts` for
/// objectpath resolution.
///
/// Facts [`exported_from`] rules out are left behind, and so are facts that
/// cannot be addressed from a package scope (same as golangci dropping
/// non-`objectpath.For` objects).
pub fn encode_fact_store(
    store: &FactStore,
    artifacts: &TypecheckArtifacts,
    current_pkg_path: &str,
) -> Vec<EncodedFact> {
    let mut out = Vec::new();
    let mut paths = ObjectPathEncoder::new(
        &artifacts.types,
        &artifacts.packages,
        &artifacts.objects,
        &artifacts.scopes,
    );
    // Empty stands for the current package.
    let wire_path = |owner: &str| {
        if owner == current_pkg_path {
            String::new()
        } else {
            owner.to_string()
        }
    };

    for (object, fact) in store.object_facts() {
        let Some(owner_pkg) = object.pkg(&artifacts.objects) else {
            continue;
        };
        let owner_path = artifacts.packages.get(owner_pkg).path();
        if !exported_from(object, owner_path == current_pkg_path, artifacts) {
            continue;
        }
        let Ok(object_path) = paths.for_object(object) else {
            continue;
        };
        out.push(EncodedFact {
            pkg_path: wire_path(owner_path),
            object_path,
            fact_type: fact.type_name().to_string(),
            payload: fact.encode_payload(),
        });
    }

    for (package, fact) in store.package_facts() {
        out.push(EncodedFact {
            pkg_path: wire_path(artifacts.packages.get(package).path()),
            object_path: String::new(),
            fact_type: fact.type_name().to_string(),
            payload: fact.encode_payload(),
        });
    }

    out
}

/// Decode `encoded` facts into `store`, resolving identities in `artifacts`.
///
/// `current_pkg_path` fills in empty [`EncodedFact::pkg_path`] entries.
/// Unresolvable facts are skipped (lenient, matching golangci).
pub fn decode_facts_into(
    encoded: &[EncodedFact],
    artifacts: &TypecheckArtifacts,
    current_pkg_path: &str,
    store: &mut FactStore,
) {
    // `find_by_path` scans every package of the arena, and a dependency's
    // encoded facts carry one owner path per fact (hundreds of facts, a
    // handful of owners), so resolve each owner once per call (V9-20).
    let mut owners: HashMap<&str, Option<PackageId>> = HashMap::new();
    // Same for decoders: hundreds of facts, a handful of fact types. Looking
    // each fact's decoder up in the shared registry made every worker take
    // the registry lock once per fact (V9-106).
    let mut decoders: HashMap<&str, Option<FactDecoder>> = HashMap::new();
    for ef in encoded {
        let owner_path = if ef.pkg_path.is_empty() {
            current_pkg_path
        } else {
            ef.pkg_path.as_str()
        };
        let pkg = *owners
            .entry(owner_path)
            .or_insert_with(|| artifacts.packages.find_by_path(owner_path));
        let Some(pkg) = pkg else {
            continue;
        };
        let decode = *decoders
            .entry(ef.fact_type.as_str())
            .or_insert_with(|| lookup_decoder(&ef.fact_type));
        let Some(fact) = decode.and_then(|decode| decode(&ef.payload)) else {
            continue;
        };
        if ef.object_path.is_empty() {
            store.export_package_fact(pkg, fact);
            continue;
        }
        let Ok(obj) =
            objectpath_object(
                &artifacts.types,
                &artifacts.packages,
                &artifacts.objects,
                &artifacts.scopes,
                pkg,
                &ef.object_path,
            )
        else {
            continue;
        };
        let _ = obj; // silence when used below
        store.export_object_fact(obj, fact);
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

    #[test]
    fn encode_decode_object_fact_roundtrip() {
        crate::facts::ensure_builtin_fact_decoders();
        let (arts, obj) = artifacts("package p\nvar V int\n");
        let pkg_path = arts.packages.get(arts.type_pkg).path().to_string();
        let mut store = FactStore::default();
        store.export_object_fact(obj, Box::new(StringFact("x".into())));
        let encoded = encode_fact_store(&store, &arts, &pkg_path);
        assert_eq!(encoded.len(), 1);
        assert_eq!(encoded[0].object_path, "V");
        assert!(encoded[0].pkg_path.is_empty());

        let mut restored = FactStore::default();
        decode_facts_into(&encoded, &arts, &pkg_path, &mut restored);
        let mut fact = StringFact(String::new());
        assert!(restored.import_object_fact(obj, &mut fact));
        assert_eq!(fact.0, "x");
    }

    #[test]
    fn encode_decode_package_fact_roundtrip() {
        crate::facts::ensure_builtin_fact_decoders();
        let (arts, _) = artifacts("package p\nvar V int\n");
        let pkg_path = arts.packages.get(arts.type_pkg).path().to_string();
        let mut store = FactStore::default();
        store.export_package_fact(arts.type_pkg, Box::new(StringFact("pkg".into())));
        let encoded = encode_fact_store(&store, &arts, &pkg_path);
        assert_eq!(encoded.len(), 1);
        assert!(encoded[0].object_path.is_empty());

        let mut restored = FactStore::default();
        decode_facts_into(&encoded, &arts, &pkg_path, &mut restored);
        let mut fact = StringFact(String::new());
        assert!(restored.import_package_fact(arts.type_pkg, &mut fact));
        assert_eq!(fact.0, "pkg");
    }

    /// One call decodes many facts of the same type through one decoder
    /// lookup, and still skips facts whose type has no decoder (V9-106).
    #[test]
    fn decode_facts_into_shares_decoder_per_type_and_skips_unknown_types() {
        crate::facts::ensure_builtin_fact_decoders();
        let (arts, obj) = artifacts("package p\nvar V int\nvar W int\n");
        let pkg_path = arts.packages.get(arts.type_pkg).path().to_string();
        let scope = arts.packages.get(arts.type_pkg).scope();
        let w = scope_lookup(&arts.scopes, scope, "W").expect("W");
        let fact = |object_path: &str, fact_type: &str, s: &str| EncodedFact {
            pkg_path: String::new(),
            object_path: object_path.to_string(),
            fact_type: fact_type.to_string(),
            payload: StringFact(s.into()).encode_payload(),
        };
        let encoded = vec![
            fact("V", "StringFact", "v"),
            fact("W", "NoSuchFactType", "unknown"),
            fact("W", "StringFact", "w"),
            fact("", "StringFact", "pkg"),
        ];
        let mut restored = FactStore::default();
        decode_facts_into(&encoded, &arts, &pkg_path, &mut restored);

        let mut got = StringFact(String::new());
        assert!(restored.import_object_fact(obj, &mut got));
        assert_eq!(got.0, "v");
        assert!(restored.import_object_fact(w, &mut got));
        assert_eq!(got.0, "w");
        assert!(restored.import_package_fact(arts.type_pkg, &mut got));
        assert_eq!(got.0, "pkg");
        assert_eq!(restored.all_object_facts().len(), 2);
        assert!(decode_fact("NoSuchFactType", serde_json::json!("x")).is_none());
    }

    /// golangci-lint's `exportedFrom`: what a direct importer sees of the
    /// package's own facts, and what is left once they travel further.
    #[test]
    fn encode_keeps_only_facts_importers_can_see() {
        crate::facts::ensure_builtin_fact_decoders();
        let (arts, _) = artifacts(
            "package p\nvar V int\nvar v int\nconst C = 1\nconst c = 1\n\
             type T struct{ F, f int }\ntype t struct{ G int }\n\
             func Fn() {}\nfunc fn() {}\nfunc (T) M() {}\nfunc (T) m() {}\nfunc (*t) N() {}\n",
        );
        let mut store = FactStore::default();
        for obj in arts.objects.ids() {
            if obj.pkg(&arts.objects) == Some(arts.type_pkg) {
                store.export_object_fact(obj, Box::new(StringFact("x".into())));
            }
        }
        store.export_package_fact(arts.type_pkg, Box::new(StringFact("pkg".into())));
        let paths = |current: &str| {
            let mut paths: Vec<String> = encode_fact_store(&store, &arts, current)
                .into_iter()
                .map(|f| f.object_path)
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
    }
}
