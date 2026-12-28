//! SA1019 — using a deprecated function, variable, constant or field.
//!
//! Port of `honnef.co/go/tools/staticcheck/sa1019`.
//!
//! Third-party deps are type-checked without `PARSE_COMMENTS` (function docs
//! dropped) and fact remapping can miss package facts. When an `IsDeprecated`
//! fact is absent for an external import, we lazily re-parse that package's
//! sources (cached, `Deprecated:` byte-filtered) — same shape as ST1020 /
//! govet-inline local discovery.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::sync::{Arc, OnceLock};

use guff::ast::{CompositeLit, Decl, Expr, GenDecl, ImportSpec, SelectorExpr, Spec};
use guff::node_mask;
use guff::parser::{
    parse_file, Mode, COMMENTS_ONLY, SKIP_FUNC_BODIES, SKIP_OBJECT_RESOLUTION,
    SKIP_STAMP_NODE_IDS,
};
use guff::position::FileSet;
use guff::token::Token;
use guff::walk::{NodeMask, NodeRef};
use guff_analysis::code::{
    knowledge_selector_name, object_of, object_pkg_path, stdlib_version, version_compare,
};
use guff_analysis::passes::facts::deprecated;
use guff_analysis::passes::facts::generated;
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, DeprecatedResult, IsDeprecated, Package, Pass, RunError, RunFn,
};
use guff_types::arena::{ObjectData, TypeData};
use guff_types::OperandMode;

use crate::stdlib_deprecations::{
    stdlib_deprecated_packages, stdlib_deprecations, stdlib_package_deprecation_msg, Deprecation,
    DEPRECATED_NEVER_USE, DEPRECATED_USE_NO_LONGER,
};

fn related_pkg_path(pass: &Pass<'_>, path: &str) -> bool {
    let cur = pass.pkg().pkg_path.as_str();
    path == cur
        || cur.strip_suffix("_test") == Some(path)
        || cur.strip_suffix(".test") == Some(path)
        || cur.strip_suffix(".test") == Some(path.strip_suffix("_test").unwrap_or(path))
}

fn is_stdlib_path(path: &str) -> bool {
    !path.contains('.')
}

fn format_go_version(s: &str) -> String {
    format!("Go {}", s.strip_prefix("go").unwrap_or(s))
}

fn deprecation_message(name: &str, depr: &IsDeprecated, std: Option<&Deprecation>) -> Option<String> {
    let std = std?;
    Some(match std.alternative_available_since {
        DEPRECATED_NEVER_USE => format!(
            "{name} has been deprecated since {} because it shouldn't be used: {}",
            format_go_version(std.deprecated_since),
            depr.msg
        ),
        v if v == std.deprecated_since || v == DEPRECATED_USE_NO_LONGER => format!(
            "{name} has been deprecated since {}: {}",
            format_go_version(std.deprecated_since),
            depr.msg
        ),
        alt => format!(
            "{name} has been deprecated since {} and an alternative has been available since {}: {}",
            format_go_version(std.deprecated_since),
            format_go_version(alt),
            depr.msg
        ),
    })
}

fn handle_deprecation(
    pass: &Pass<'_>,
    deprs: &DeprecatedResult,
    depr: &IsDeprecated,
    // `deprecatedObjName`: `code.SelectorName` for a selector, the unquoted
    // path for an import. staticcheck v0.8.1 (golangci-lint 2.14.0) keys the
    // knowledge table *and* writes the message with it; v0.7.0 wrote the
    // message with `report.Render(node)`, the source spelling.
    name: &str,
    pkg_path: &str,
    pos: u32,
    current_fn: Option<guff_types::arena::ObjectId>,
) -> Option<String> {
    let table = stdlib_deprecations();
    let std = table.get(name);
    if std.is_none() && is_stdlib_path(pkg_path) {
        return None;
    }
    if let Some(std) = std {
        if version_compare(&stdlib_version(pass, pos), std.deprecated_since) < 0 {
            return None;
        }
    }
    if current_fn.is_some_and(|f| {
        // Deprecated functions may use deprecated symbols.
        deprs.objects.contains_key(&f)
    }) {
        return None;
    }
    if let Some(std) = std {
        deprecation_message(name, depr, Some(std))
    } else {
        Some(format!("{name} is deprecated: {}", depr.msg))
    }
}

fn extract_deprecated_message(doc: &Option<guff::ast::CommentGroup>) -> Option<String> {
    let doc = doc.as_ref()?;
    for part in doc.text().split("\n\n") {
        if let Some(rest) = part.strip_prefix("Deprecated: ") {
            // See the note in the deprecated fact pass: upstream does not
            // trim, and the trailing space reaches the printed message.
            return Some(rest.replace('\n', " "));
        }
    }
    None
}

fn receiver_type_name(ty: &Expr) -> Option<&str> {
    let mut t = ty;
    if let Expr::StarExpr(star) = t {
        t = &star.x;
    }
    match t {
        Expr::Ident(id) => Some(id.name.as_str()),
        Expr::IndexExpr(idx) => match &*idx.x {
            Expr::Ident(id) => Some(id.name.as_str()),
            _ => None,
        },
        Expr::IndexListExpr(idx) => match &*idx.x {
            Expr::Ident(id) => Some(id.name.as_str()),
            _ => None,
        },
        _ => None,
    }
}

fn method_fact_key(recv_type_name: &str, method: &str) -> String {
    format!("{recv_type_name}.{method}")
}

fn func_has_receiver(
    types: &guff_types::arena::TypeArena,
    objects: &guff_types::arena::ObjectArena,
    obj: guff_types::arena::ObjectId,
) -> bool {
    let ObjectData::Func(f) = objects.get(obj) else {
        return false;
    };
    let Some(sig) = f.typ() else {
        return false;
    };
    matches!(types.get(sig), TypeData::Signature(s) if s.recv().is_some())
}

fn method_recv_base_from_sig(
    types: &guff_types::arena::TypeArena,
    objects: &guff_types::arena::ObjectArena,
    obj: guff_types::arena::ObjectId,
) -> Option<String> {
    let ObjectData::Func(f) = objects.get(obj) else {
        return None;
    };
    let sig = f.typ()?;
    let TypeData::Signature(s) = types.get(sig) else {
        return None;
    };
    let recv = s.recv()?;
    let mut recv_typ = recv.typ(objects)?;
    let resolved = guff_types::alias::unalias_readonly(types, recv_typ);
    if let TypeData::Pointer(p) = types.get(resolved) {
        recv_typ = p.elem();
    }
    let resolved = guff_types::alias::unalias_readonly(types, recv_typ);
    match types.get(resolved) {
        TypeData::Named(_) => {
            let named = guff_types::named::named_obj(types, resolved);
            Some(named.name(objects).to_string())
        }
        _ => None,
    }
}

/// Base type name for a method receiver (`*pkg.T` / `pkg.T` → `T`).
fn selection_recv_base_name(pass: &Pass<'_>, sel: &SelectorExpr) -> Option<String> {
    let info = pass.types_info()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let selection = info.selections.get(&sel.id)?;
    let mut recv = selection.recv();
    let resolved = guff_types::alias::unalias_readonly(&artifacts.types, recv);
    if let TypeData::Pointer(p) = artifacts.types.get(resolved) {
        recv = p.elem();
    }
    let resolved = guff_types::alias::unalias_readonly(&artifacts.types, recv);
    match artifacts.types.get(resolved) {
        TypeData::Named(_) => {
            let obj = guff_types::named::named_obj(&artifacts.types, resolved);
            Some(obj.name(&artifacts.objects).to_string())
        }
        _ => None,
    }
}

/// Name of the type that *declares* the selected field.
///
/// Not the same as [`selection_recv_base_name`] whenever the field is
/// **promoted**: in buildkit's `d.image.Config.ArgsEscaped` the receiver is
/// `DockerOCIImageConfig` (moby/docker-image-spec) while `ArgsEscaped` is
/// declared on its embedded `ocispecs.ImageConfig` (opencontainers/image-spec),
/// which is where the `Deprecated:` doc lives and how
/// [`scan_import_deprecated`] keys the fact. Looking the receiver up produced
/// `DockerOCIImageConfig.ArgsEscaped`, which no scan ever writes, so every
/// promoted deprecated field was silent.
///
/// Upstream never asks this question — honnef looks the field's `Var` object
/// straight up in the `Deprecated` fact map, and a promoted field's object is
/// the one declared in the embedded struct. guff has to reconstruct the owner
/// because facts for a dep read from export data carry no doc comments.
///
/// The selection's index path is exactly the answer: its last entry is the
/// field's index in the declaring struct, and the entries before it are the
/// embedded fields walked to get there.
fn field_owner_base_name(pass: &Pass<'_>, sel: &SelectorExpr) -> Option<String> {
    let info = pass.types_info()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let types = &artifacts.types;
    let selection = info.selections.get(&sel.id)?;
    let (_, embedded) = selection.index().split_last()?;

    let mut cur = selection.recv();
    for &i in embedded {
        cur = deref_named(types, cur);
        let u = cur.underlying(types);
        let TypeData::Struct(st) = types.get(u) else {
            return None;
        };
        let field = st.field(usize::try_from(i).ok()?);
        cur = field.typ(&artifacts.objects)?;
    }
    let cur = deref_named(types, cur);
    match types.get(cur) {
        TypeData::Named(_) => {
            let obj = guff_types::named::named_obj(types, cur);
            Some(obj.name(&artifacts.objects).to_string())
        }
        _ => None,
    }
}

/// The struct literal's own type, for a key SA1019 asks as `T.F`. A key
/// cannot name a promoted field, so the literal's type is the declaring one.
fn literal_type_base_name(pass: &Pass<'_>, sel: &SelectorExpr) -> Option<String> {
    let info = pass.types_info()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let tv = info.types.get(&sel.x.id())?;
    let t = deref_named(&artifacts.types, tv.typ);
    match artifacts.types.get(t) {
        TypeData::Named(_) => {
            let obj = guff_types::named::named_obj(&artifacts.types, t);
            Some(obj.name(&artifacts.objects).to_string())
        }
        _ => None,
    }
}

/// Strip aliases and a single pointer, as a field walk needs at every hop.
fn deref_named(types: &guff_types::arena::TypeArena, id: guff_types::TypeId) -> guff_types::TypeId {
    let resolved = guff_types::alias::unalias_readonly(types, id);
    if let TypeData::Pointer(p) = types.get(resolved) {
        guff_types::alias::unalias_readonly(types, p.elem())
    } else {
        resolved
    }
}

#[derive(Debug, Default, PartialEq)]
struct PkgDeprecatedFacts {
    package: Option<String>,
    /// Package-level funcs / vars / consts / types (no receiver).
    objects: HashMap<String, String>,
    /// Methods keyed by `TypeName.Method` (receiver present). Separate from
    /// `objects` so `(*ACL).Create` does not poison `(*Namespaces).Create`.
    methods: HashMap<String, String>,
    /// Struct fields keyed by `TypeName.Field`, for the same reason.
    fields: HashMap<String, String>,
    /// True once PARSE_COMMENTS object/method extraction has run.
    objects_scanned: bool,
}

#[derive(Default)]
struct DepDeprecatedCache {
    /// Per-pass memo; process-global store is consulted first so shared
    /// third-party imports are not re-parsed for every root package.
    pkgs: HashMap<String, Arc<PkgDeprecatedFacts>>,
}

fn global_dep_store() -> &'static std::sync::Mutex<HashMap<String, Arc<PkgDeprecatedFacts>>> {
    static STORE: OnceLock<std::sync::Mutex<HashMap<String, Arc<PkgDeprecatedFacts>>>> =
        OnceLock::new();
    STORE.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

fn src_has_deprecated_doc(src: &[u8]) -> bool {
    // Match doc-comment forms only — bare `Deprecated:` in strings is common
    // and would force expensive PARSE_COMMENTS on unrelated files.
    //
    // `windows().any()` compared byte-by-byte over every dependency file this
    // probe rejects, which is nearly all of them; `memmem` is the same search
    // vectorized. Both find the identical first match, so the answer cannot
    // change.
    //
    // The third form has no marker at all. A block-comment doc puts its
    // paragraphs at column 0:
    //
    //     /*
    //     Package pubsub …
    //
    //     Deprecated: Please use cloud.google.com/go/pubsub/v2.
    //     */
    //     package pubsub
    //
    // `CommentGroup.Text()` strips the delimiters, so upstream sees the same
    // paragraph it sees for `// Deprecated:` — and
    // `strings.HasPrefix(part, "Deprecated: ")` is all it can match once they
    // are gone, which is why this is anchored to the start of a line rather
    // than a bare substring. cloud.google.com/go/pubsub is exactly this shape.
    //
    // A column-0 `Deprecated:` inside a string literal would cost one parse;
    // `extract_deprecated_message` still decides the answer.
    memchr::memmem::find(src, b"// Deprecated:").is_some()
        || memchr::memmem::find(src, b"* Deprecated:").is_some()
        || memchr::memmem::find(src, b"\nDeprecated:").is_some()
}

/// Package comments sit immediately above the `package` clause. Object-level
/// `// Deprecated:` elsewhere must not force a Mode::NONE parse when we only
/// need the package fact (e.g. golang/protobuf/proto/deprecated.go).
/// How much of a file to read when only the package doc is wanted. A package
/// doc comment sits above the `package` clause, so this covers any real one
/// (licence header included) without reading the body.
const PACKAGE_DOC_PREFIX: usize = 8 * 1024;

/// Reads at most `n` bytes from `path`. A short read is fine: the caller only
/// looks for text before the `package` clause.
fn read_prefix(path: &std::path::Path, n: usize) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut f = fs::File::open(path).ok()?;
    let mut buf = vec![0u8; n];
    let mut filled = 0;
    while filled < n {
        match f.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(k) => filled += k,
            Err(_) => return None,
        }
    }
    buf.truncate(filled);
    Some(buf)
}

/// One past the end of the `package <name>` clause line, or `None` when `src`
/// does not contain one.
///
/// Found the way [`src_has_package_deprecated_doc`] finds the preamble, so the
/// two agree about where the clause is: a comment line cannot match `\npackage`
/// because it starts with `//`.
fn package_clause_end(src: &[u8]) -> Option<usize> {
    let start = match memchr::memmem::find(src, b"\npackage") {
        Some(i) => i + 1,
        None if src.starts_with(b"package") => 0,
        None => return None,
    };
    let rest = &src[start..];
    Some(match memchr::memchr(b'\n', rest) {
        Some(i) => start + i + 1,
        None => src.len(),
    })
}

fn src_has_package_deprecated_doc(src: &[u8]) -> bool {
    let preamble = match memchr::memmem::find(src, b"\npackage") {
        Some(i) => &src[..=i],
        None => {
            // Single-line / no leading newline before `package`.
            if let Some(i) = memchr::memmem::find(src, b"package") {
                &src[..i]
            } else {
                src
            }
        }
    };
    src_has_deprecated_doc(preamble)
}

/// Prefer conventional homes for package docs (`doc.go`, `{basename}.go`).
///
/// Each entry keeps its index in `files` so the caller can ask the package for
/// bytes it already holds instead of opening the file again.
fn prefer_package_doc_files<'a>(
    files: &'a [std::path::PathBuf],
    pkg_path: &str,
) -> Vec<(usize, &'a std::path::PathBuf)> {
    let base = format!("{}.go", pkg_path.rsplit('/').next().unwrap_or(""));
    let mut paths: Vec<(usize, &std::path::PathBuf)> = files
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            !p.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.ends_with("_test.go"))
        })
        .collect();
    // `sort_by_key` is stable, so files in the same bucket keep `files` order.
    paths.sort_by_key(|(_, p)| {
        let n = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if n == "doc.go" {
            0
        } else if n == base {
            1
        } else {
            2
        }
    });
    paths
}

/// Packages whose *file* docs we reparse (Mode::NONE) to recover a
/// package-level `Deprecated:` that facts did not carry over. Only the
/// conventional homes (`doc.go`, `{basename}.go`) are read, and each is
/// rejected by a byte-level probe before parsing.
fn worth_package_doc_scan(pkg_path: &str) -> bool {
    !is_stdlib_path(pkg_path)
}

/// Packages whose object/method docs we will PARSE_COMMENTS-scan even without a
/// package-level deprecation.
///
/// `Deprecated` facts only reach us for packages analysed from source. A
/// dependency read from export data carries no doc comments at all, so every
/// `Deprecated:` in it is invisible without this scan — which used to be an
/// allowlist of the handful of modules we had happened to hit.
///
/// The stdlib used to be excluded outright, on the theory that
/// [`stdlib_deprecations`] covers it. It does not: that table carries the two
/// *versions* in the message, not the deprecation's prose, and upstream prints
/// both (`%s has been deprecated since Go %s and an alternative has been
/// available since Go %s: %s`). With no fact there is no prose and no
/// diagnostic, so guff reported nothing at all for `SA1019` on stdlib fields
/// and methods — `p.X` on a `*ecdsa.PublicKey`, the case the 2026-08-17 field
/// report filed as issue C. GOROOT sources are on disk; they only need reading.
///
/// The scan is affordable because it is bounded by dependency *packages*, not
/// call sites: `dep_facts` memoises each package process-wide, and each file is
/// rejected by a byte-level `Deprecated:` probe before it is ever parsed.
///
/// For the stdlib that bound is not tight enough on its own — `net/http` is
/// ~50 files and prometheus imports a couple of dozen such packages, which cost
/// +0.23s of `./...` wall when this predicate was the only gate. The caller
/// therefore narrows again, per *symbol*, against the knowledge table; this
/// predicate only decides which packages are worth considering at all.
fn worth_object_doc_scan(pkg_path: &str) -> bool {
    !is_stdlib_path(pkg_path) || stdlib_deprecated_packages().contains(pkg_path)
}

/// Deps whose sources are local replaces / nested modules / test stubs — not
/// every in-repo package (that would reparse half of prometheus on cold wall).
fn is_local_source_dep(pass: &Pass<'_>, pkg_path: &str) -> bool {
    let Some(imp) = resolve_import(pass.pkg(), pkg_path) else {
        return false;
    };
    let files = if !imp.compiled_go_files.is_empty() {
        &imp.compiled_go_files
    } else {
        &imp.go_files
    };
    let Some(p) = files.first() else {
        return false;
    };
    let s = p.to_string_lossy();
    if s.contains("/pkg/mod/") || s.contains("/goroot/") || s.contains("/GOROOT/") {
        return false;
    }
    if s.contains("/testdata/") || s.contains("/stub/") {
        return true;
    }
    let Some(m) = pass.pkg().module.as_ref() else {
        return false;
    };
    let mod_dir = std::path::Path::new(&m.dir);
    let mut cur = p.parent();
    while let Some(dir) = cur {
        if dir == mod_dir {
            break;
        }
        if !dir.starts_with(mod_dir) {
            // Replace pointing outside the main module tree.
            return true;
        }
        if dir.join("go.mod").is_file() {
            // Nested module (e.g. vault/api).
            return true;
        }
        cur = dir.parent();
    }
    false
}

fn store_global(pkg_path: &str, facts: Arc<PkgDeprecatedFacts>) {
    if let Ok(mut g) = global_dep_store().lock() {
        g.insert(pkg_path.to_string(), facts);
    }
}

fn dep_facts<'a>(
    pass: &Pass<'_>,
    cache: &'a mut DepDeprecatedCache,
    pkg_path: &str,
    need_objects: bool,
) -> &'a PkgDeprecatedFacts {
    let cached_ok = cache
        .pkgs
        .get(pkg_path)
        .is_some_and(|e| !need_objects || e.objects_scanned);
    if cached_ok {
        return cache.pkgs.get(pkg_path).expect("checked");
    }

    if let Some(shared) = global_dep_store()
        .lock()
        .ok()
        .and_then(|g| g.get(pkg_path).cloned())
    {
        if !need_objects || shared.objects_scanned {
            cache.pkgs.insert(pkg_path.to_string(), shared);
            return cache.pkgs.get(pkg_path).expect("just inserted");
        }
    }

    // Stdlib packages the knowledge table says nothing about can never produce
    // an SA1019: `handle_deprecation` drops a stdlib object with no table
    // entry. Short-circuit them rather than open GOROOT for nothing. The ones
    // the table *does* name fall through and get scanned like any other dep.
    if is_stdlib_path(pkg_path) && !stdlib_deprecated_packages().contains(pkg_path) {
        let empty = Arc::new(PkgDeprecatedFacts {
            objects_scanned: true,
            ..PkgDeprecatedFacts::default()
        });
        store_global(pkg_path, Arc::clone(&empty));
        cache.pkgs.insert(pkg_path.to_string(), empty);
        return cache.pkgs.get(pkg_path).expect("just inserted");
    }

    // Only scan (and cache globally) when this package can see the dep's
    // sources. A miss must not poison the process-wide store — another root
    // package may import the same path and need a real PARSE_COMMENTS scan.
    if resolve_import(pass.pkg(), pkg_path).is_none() {
        let empty = Arc::new(PkgDeprecatedFacts::default());
        cache.pkgs.insert(pkg_path.to_string(), empty);
        return cache.pkgs.get(pkg_path).expect("just inserted");
    }

    let scanned = Arc::new(scan_import_deprecated(pass, pkg_path, need_objects));
    store_global(pkg_path, Arc::clone(&scanned));
    cache.pkgs.insert(pkg_path.to_string(), scanned);
    cache.pkgs.get(pkg_path).expect("just inserted")
}

/// The package `pkg_path` in this root package's import graph, direct or not.
///
/// [`guff_analysis::Package::imports`] holds only the *direct* edges, but the
/// package that **declares** a symbol need not be one this file imports: a
/// struct embedding a struct from a third package puts the declaring package
/// one hop further out, and the receiver's package is not it either. Upstream
/// never notices — honnef reads a `Deprecated` fact that propagated along the
/// whole graph — while guff reconstructs the message from the declaring
/// package's sources, so it has to find that package first.
///
/// Breadth-first with a visited set; `DepDeprecatedCache` memoises the answer
/// per package path, so this walks at most once per missing path per pass and
/// not at all for the common direct-import hit.
///
/// A hit is only accepted when it carries source files. `connect_imports` now
/// stitches the graph dependency-first, so a neighbour's own edges are always
/// resolved before anything points at it — but an import the response has no
/// package for still resolves to the id-only stub, and caching a "scanned, no
/// facts" answer built from one would silence the symbol process-wide.
fn resolve_import<'a>(pkg: &'a Package, pkg_path: &str) -> Option<&'a Package> {
    if let Some(direct) = pkg.imports.get(pkg_path) {
        return Some(direct);
    }
    let mut seen: HashSet<&str> = HashSet::new();
    let mut queue: VecDeque<&'a Package> = pkg.imports.values().map(Arc::as_ref).collect();
    while let Some(cur) = queue.pop_front() {
        if !seen.insert(cur.pkg_path.as_str()) {
            continue;
        }
        if let Some(hit) = cur.imports.get(pkg_path) {
            if !hit.go_files.is_empty() || !hit.compiled_go_files.is_empty() {
                return Some(hit);
            }
        }
        queue.extend(cur.imports.values().map(Arc::as_ref));
    }
    None
}

/// How a dependency file is parsed for its objects' `Deprecated:` docs.
///
/// Upstream's `deprecated` fact reads the docs of top-level declarations, their
/// specs, interface methods and struct fields, and returns `false` on a
/// `FuncDecl`: nothing inside a body is ever read. So bodies are skipped byte
/// by byte, as `doc_reparse` does for ST1020–ST1022. A `//line` directive in a
/// skipped body only moves line numbers, and this scan reads no position.
///
/// A file whose only syntax error is inside a body parses here. The source
/// seed that type-checks the same dependency skips bodies too, so the two now
/// agree on which files the package has.
const OBJECT_DOCS_MODE: Mode =
    Mode(COMMENTS_ONLY.0 | SKIP_FUNC_BODIES.0 | SKIP_STAMP_NODE_IDS.0);

fn scan_import_deprecated(
    pass: &Pass<'_>,
    pkg_path: &str,
    need_objects: bool,
) -> PkgDeprecatedFacts {
    let Some(imp) = resolve_import(pass.pkg(), pkg_path) else {
        // Missing from this package's import graph — do not claim a completed
        // object scan (and callers must not poison the process-global cache).
        return PkgDeprecatedFacts::default();
    };
    let files = if !imp.compiled_go_files.is_empty() {
        &imp.compiled_go_files
    } else {
        &imp.go_files
    };
    let mut out = PkgDeprecatedFacts {
        objects_scanned: need_objects,
        ..PkgDeprecatedFacts::default()
    };
    // Package docs survive without PARSE_COMMENTS; object docs need it. Neither
    // needs object resolution — this scan reads `Deprecated:` doc text only.
    //
    // Nor node ids: ids key the type checker's `Info`, and this tree never
    // reaches it. The loop below reads doc comments and identifier *names*
    // only, never an id or the `File.imports` that stamping rebuilds (V9-35).
    let parse_mode = if need_objects {
        OBJECT_DOCS_MODE
    } else {
        Mode(SKIP_OBJECT_RESOLUTION.0 | SKIP_STAMP_NODE_IDS.0)
    };
    // `prefer_package_doc_files` puts `doc.go` and `{basename}.go` first and
    // the loop below stops at the first package doc it finds, so the
    // conventional homes still cost one read.
    //
    // They are only a *preference*: Go puts the package doc on whichever file
    // carries the comment above `package`, and nothing says which. go-libp2p's
    // `pstoreds` keeps its deprecation in `deprecate.go`, so restricting the
    // scan to the two conventional names — which this did, to keep prometheus'
    // cold `./...` wall down — meant guff never saw it and celestia-node's
    // `//nolint:staticcheck` over that import read as unused.
    //
    // The cost is bounded instead: for import diagnostics the answer lives
    // entirely before the `package` clause (`src_has_package_deprecated_doc`
    // slices there), so a file that is not already in memory is read as a
    // prefix rather than whole.
    let paths = prefer_package_doc_files(files, pkg_path);
    // `source_files` is parallel to `syntax`, which holds only the files that
    // parsed: a file that failed to parse is dropped from both, and every later
    // index shifts. So the index is a valid key into `source_files` only when
    // the list above is the compiled one *and* nothing was dropped — otherwise
    // this would probe one file's bytes for another file's docs.
    let in_memory = !imp.compiled_go_files.is_empty()
        && imp.source_files.len() == imp.compiled_go_files.len();
    for (idx, path) in paths {
        let owned;
        let full;
        let src: &[u8] = match imp.source_bytes(idx).filter(|_| in_memory) {
            // A dependency inside the same module is usually one of the root
            // packages guff already type-checked from source, and those keep
            // their bytes. Opening every dependency file again was a third of
            // this analyzer's CPU on prometheus `./...`.
            Some(bytes) => bytes,
            None => {
                // Both probes below search for a form of `Deprecated:`; a file
                // the seed read without one cannot be `interesting`. When only
                // the package doc is wanted, neither can a file whose marker
                // sits after the `package` clause — generated API clients are
                // full of those.
                if guff_analysis::source_hints::lookup(path).is_some_and(|h| {
                    if need_objects {
                        !h.may_contain_deprecated()
                    } else {
                        !h.may_contain_package_deprecated()
                    }
                }) {
                    continue;
                }
                let read = if need_objects {
                    fs::read(path).ok()
                } else {
                    // Only the package doc is wanted, and it precedes
                    // `package`. Reading a prefix keeps a package with no
                    // deprecation at all — the common case, where every file
                    // is visited before the loop gives up — cheap.
                    read_prefix(path, PACKAGE_DOC_PREFIX)
                };
                match read {
                    Some(read) => {
                        owned = read;
                        &owned
                    }
                    None => continue,
                }
            }
        };
        // A prefix that stops *before* the `package` clause cannot answer
        // anything: the doc comment runs right up to that clause, so the probe
        // below and the parse under it both need what was cut off.
        // aws-sdk-go's `aws/session/doc.go` is 14.7 KB of package doc with the
        // clause at byte 14677 and the `Deprecated:` line 200 bytes above it —
        // the whole file is preamble. Pay for the rest rather than guess.
        let src: &[u8] = if !need_objects && package_clause_end(src).is_none() {
            full = fs::read(path).ok();
            match full.as_deref() {
                Some(bytes) => bytes,
                None => continue,
            }
        } else {
            src
        };
        // Package-only: preamble filter so object-level Deprecated: files are
        // skipped cheaply. Object scan: any doc Deprecated: may matter.
        let interesting = if need_objects {
            src_has_deprecated_doc(src)
        } else {
            src_has_package_deprecated_doc(src)
        };
        if !interesting {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        // For import diagnostics the prefix above is a *truncated* file, and a
        // truncated Go file does not parse — the read stops in the middle of
        // whatever declaration happens to straddle 8 KiB, `parse_file` errors,
        // and the package doc sitting far above it is never extracted. Cutting
        // at the end of the `package` clause instead hands the parser a
        // complete file: doc comment plus package clause, nothing after.
        //
        // aws-sdk-go is where this showed: guff found the deprecation on `aws`
        // (doc.go, 2.5 KB), `service/s3` (1.3 KB) and `s3manager` (334 B) and
        // missed it on `aws/credentials` (credentials.go, 12 KB) and
        // `aws/session` (doc.go, 14.7 KB) — exactly the two files over the
        // prefix, though both carry the doc in their first 2 KB.
        let parse_src = if need_objects {
            src
        } else {
            // The clause is present: the block above re-read the file when the
            // prefix did not reach it.
            match package_clause_end(src) {
                Some(end) => &src[..end],
                None => continue,
            }
        };
        let fset = FileSet::new();
        let Ok(file) = parse_file(&fset, name, parse_src, parse_mode) else {
            continue;
        };
        if out.package.is_none() {
            if let Some(msg) = extract_deprecated_message(&file.doc) {
                out.package = Some(msg);
            }
        }
        if !need_objects {
            // Import diagnostics only need the package doc; stop once found.
            if out.package.is_some() {
                break;
            }
            continue;
        }
        collect_object_docs(&file, &mut out);
    }
    out
}

/// The `Deprecated:` docs of one file's top-level declarations.
fn collect_object_docs(file: &guff::ast::File, out: &mut PkgDeprecatedFacts) {
    for decl in &file.decls {
        match decl {
            Decl::FuncDecl(fd) => {
                if let Some(msg) = extract_deprecated_message(&fd.doc) {
                    if let Some(recv) = fd.recv.as_ref().and_then(|r| r.list.first()) {
                        if let Some(ty) = &recv.ty {
                            if let Some(type_name) = receiver_type_name(ty) {
                                out.methods.insert(
                                    method_fact_key(type_name, &fd.name.name),
                                    msg,
                                );
                            }
                        }
                    } else {
                        out.objects.insert(fd.name.name.clone(), msg);
                    }
                }
            }
            Decl::GenDecl(GenDecl {
                doc: decl_doc,
                tok: Some(tok),
                specs,
                ..
            }) if matches!(tok, Token::CONST | Token::VAR | Token::TYPE) => {
                let decl_msg = extract_deprecated_message(decl_doc);
                for spec in specs {
                    match spec {
                        Spec::ValueSpec(vs) => {
                            let msg = extract_deprecated_message(&vs.doc).or_else(|| {
                                decl_msg.clone()
                            });
                            if let Some(msg) = msg {
                                for n in &vs.names {
                                    out.objects.insert(n.name.clone(), msg.clone());
                                }
                            }
                        }
                        Spec::TypeSpec(ts) => {
                            let msg = extract_deprecated_message(&ts.doc).or_else(|| {
                                decl_msg.clone()
                            });
                            if let Some(msg) = msg {
                                out.objects.insert(ts.name.name.clone(), msg);
                            }
                            // An interface's *methods* carry their own
                            // `Deprecated:` docs, and a call through the
                            // interface value is what the caller writes.
                            // Only concrete methods (`Decl::FuncDecl` with
                            // a receiver) were being collected, so a
                            // deprecated interface method was silent for
                            // every importer.
                            if let Expr::InterfaceType(it) = &ts.ty {
                                for m in &it.methods.list {
                                    let Some(mmsg) = extract_deprecated_message(&m.doc)
                                    else {
                                        continue;
                                    };
                                    for name in &m.names {
                                        out.methods.insert(
                                            method_fact_key(&ts.name.name, &name.name),
                                            mmsg.clone(),
                                        );
                                    }
                                }
                            }
                            // …and a struct's *fields*, for the same reason
                            // one level over: `Deprecated:` on a field is
                            // what the writer of `opts.Old = x` is warned
                            // about, and reading it needs the struct's own
                            // doc comments. Keyed by `Type.Field` rather
                            // than by the bare name, because a field called
                            // `Old` and a package-level `Old` are different
                            // objects that would otherwise collide.
                            if let Expr::StructType(st) = &ts.ty {
                                for f in &st.fields.list {
                                    let Some(fmsg) = extract_deprecated_message(&f.doc)
                                    else {
                                        continue;
                                    };
                                    for name in &f.names {
                                        out.fields.insert(
                                            method_fact_key(&ts.name.name, &name.name),
                                            fmsg.clone(),
                                        );
                                    }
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
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let mut deprs = pass
        .result_of::<DeprecatedResult>(deprecated::analyzer())
        .cloned()
        .unwrap_or_default();

    for (object, fact) in pass.object_facts() {
        if let Some(d) = fact.as_any().downcast_ref::<IsDeprecated>() {
            deprs.objects.insert(object, d.clone());
        }
    }
    for (package, fact) in pass.package_facts() {
        if let Some(d) = fact.as_any().downcast_ref::<IsDeprecated>() {
            deprs.packages.insert(package, d.clone());
        }
    }

    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "SA1019 requires inspect analyzer".to_string())?
        .clone();
    let _generated = pass.result_of::<generated::GeneratedResult>(generated::analyzer());

    let mut pending: Vec<(u32, String)> = Vec::new();
    let mut current_fn: Option<guff_types::arena::ObjectId> = None;
    let mut dep_cache = DepDeprecatedCache::default();

    const WANTED: NodeMask = node_mask!(
        CompositeLit,
        FuncDecl,
        ImportSpec,
        SelectorExpr,
    );
    inspect.preorder_typed(WANTED, pass.files(), |node| {
        match node {
            NodeRef::FuncDecl(f) => {
                current_fn = pass
                    .types_info()
                    .and_then(|info| info.defs.get(&f.name.id).and_then(|o| *o));
            }
            NodeRef::SelectorExpr(sel) => {
                if let Some((pos, msg)) =
                    selector_diagnostic(pass, &deprs, &mut dep_cache, sel, current_fn)
                {
                    pending.push((pos, msg));
                }
            }
            NodeRef::CompositeLit(lit) => {
                for (pos, msg) in struct_lit_diagnostics(pass, &deprs, &mut dep_cache, lit, current_fn)
                {
                    pending.push((pos, msg));
                }
            }
            NodeRef::ImportSpec(spec) => {
                if let Some((pos, msg)) = import_diagnostic(pass, &deprs, &mut dep_cache, spec) {
                    pending.push((pos, msg));
                }
            }
            _ => {}
        }
    });

    for (pos, msg) in pending {
        pass.reportf(pos, msg);
    }
    Ok(None)
}

fn selector_diagnostic(
    pass: &Pass<'_>,
    deprs: &DeprecatedResult,
    dep_cache: &mut DepDeprecatedCache,
    sel: &SelectorExpr,
    current_fn: Option<guff_types::arena::ObjectId>,
) -> Option<(u32, String)> {
    let info = pass.types_info()?;
    // Match go/types ObjectOf (Defs before Uses). For an embedded field
    // `pkg.T`, Defs maps T's Ident to the field Var while Uses maps it to the
    // TypeName — ObjectOf returns the Var, so embedding a deprecated type is
    // not reported (honnef SA1019 parity). Named fields / signatures still
    // resolve the type Ident via Uses → TypeName and are flagged.
    let obj = object_of(pass, &sel.sel)?;
    let pkg_path = object_pkg_path(pass, obj)?;
    if related_pkg_path(pass, &pkg_path) {
        return None;
    }
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    // Selections mark method picks; fall back to signature recv when the
    // selector wasn't recorded (some call shapes).
    // A *field* selection is recorded in `selections` exactly like a method
    // one, so "is there a selection" answers the wrong question: `a.Old` on a
    // struct field took the method branch, looked for `Options.Old` among the
    // methods, missed, and returned — which is why a deprecated field was
    // silent for every importer even once the scanner collected it.
    let sel_kind = info.selections.get(&sel.id).map(|s| s.kind());
    // A struct literal's key is asked as the selector SA1019 builds for it
    // (`T{F: …}` → `T.F`), which the checker never saw, so it has no
    // selection to say "field". The object does.
    let is_field = sel_kind == Some(guff_types::selection::SelectionKind::FieldVal)
        || (sel_kind.is_none()
            && matches!(artifacts.objects.get(obj), ObjectData::Var(v) if v.is_field()));
    let is_method = !is_field
        && (sel_kind.is_some() || func_has_receiver(&artifacts.types, &artifacts.objects, obj));
    let synthetic;
    let depr = if let Some(d) = deprs.objects.get(&obj) {
        d
    } else {
        // Upstream looks the deprecation up by *object* (`deprs.Objects[obj]`)
        // and takes `Origin()` only for a `*types.Func`. Instantiating a
        // generic struct clones exactly the fields whose type mentions a type
        // parameter, so `dep.S2[int]{GenField: 1}` and `x.GenField` (`GenField
        // T`) resolve to a clone no fact names and stay silent, while a
        // `string` field keeps its declared object and is reported
        // (staticcheck issue 1215, `CheckDeprecated_generics.go`). The scan
        // below matches by name, so it has to refuse the clone itself.
        if is_field && guff_types::object::var::var_origin(&artifacts.objects, obj) != obj {
            return None;
        }
        // Lazy PARSE_COMMENTS reparse of dep sources. Do not scan every
        // same-module or third-party call site (prometheus cold wall). Allow:
        // - package already known-deprecated via facts,
        // - small third-party / nested-module allowlist,
        // - local replace / nested go.mod / testdata stubs.
        let obj_pkg = obj.pkg(&artifacts.objects)?;
        let allow_lazy = deprs.packages.contains_key(&obj_pkg)
            || worth_object_doc_scan(&pkg_path)
            || is_local_source_dep(pass, &pkg_path);
        if !allow_lazy {
            return None;
        }
        // For the stdlib, narrow "worth scanning" from the package to this
        // exact symbol. `handle_deprecation` drops a stdlib selector the
        // knowledge table does not name, so scanning GOROOT for one would buy
        // nothing — and `net/http` alone is ~50 files. Gating at the package
        // level instead cost **+0.23s** on prometheus `./...` (2.01s → 2.24s,
        // measured against a clean-HEAD build on the same machine; the regress
        // full profile went red on wall). Gating here keeps `import "net/http"`
        // free and opens GOROOT only for the call sites that can report.
        //
        // `handle_deprecation` also falls back to the *rendered* name, but for
        // the stdlib that can only match a `pkg.Name` key — and for those
        // `knowledge_selector_name` produces the identical string, so this
        // lookup is not narrower than the one that decides the diagnostic.
        //
        // Computed inside the `is_stdlib_path` arm on purpose:
        // `knowledge_selector_name` renders the receiver type for a selection,
        // and hoisting it above this block would put that allocation on every
        // cross-package selector in the run to serve the stdlib ones.
        if is_stdlib_path(&pkg_path) {
            let key = knowledge_selector_name(pass, sel);
            if stdlib_deprecations().get(key.trim_matches('"')).is_none() {
                return None;
            }
        }
        let name = obj.name(&artifacts.objects).to_string();
        let facts = dep_facts(pass, dep_cache, &pkg_path, true);
        let msg = if is_method {
            // The *declaring* type first, as for fields below: a promoted
            // method's object is the one declared on the embedded type, and
            // its signature's receiver names that type. The selection's
            // receiver is the outer type — glamour's `n.Text(source)` on an
            // `*ast.CodeSpan` is `BaseNode.Text` two embeddings down, and
            // `CodeSpan.Text` is a key no scan writes. The receiver stays as
            // a fallback for a signature without a named receiver.
            let by_sig = method_recv_base_from_sig(&artifacts.types, &artifacts.objects, obj)
                .and_then(|recv| facts.methods.get(&method_fact_key(&recv, &name)));
            by_sig.or_else(|| {
                let recv = selection_recv_base_name(pass, sel)?;
                facts.methods.get(&method_fact_key(&recv, &name))
            })
        } else if is_field {
            // The *declaring* struct, not the receiver — see
            // `field_owner_base_name`. They differ for a promoted field.
            let recv = field_owner_base_name(pass, sel)
                .or_else(|| selection_recv_base_name(pass, sel))
                .or_else(|| literal_type_base_name(pass, sel))?;
            facts.fields.get(&method_fact_key(&recv, &name))
        } else {
            facts.objects.get(&name)
        }?
        .clone();
        synthetic = IsDeprecated { msg };
        &synthetic
    };
    let name = knowledge_selector_name(pass, sel);
    // Upstream passes the whole `*ast.SelectorExpr` to `report.Report`, so the
    // position is where `x` starts: `lib.OldFunc` is reported at `lib`,
    // `i.GetOld` at `i`. Since v0.8.1, when `x` is a *type* — a method
    // expression, or the type of a struct literal whose key SA1019 now asks
    // about — it reports at the selected name instead.
    let x_is_type = info
        .types
        .get(&sel.x.id())
        .is_some_and(|tv| tv.mode == OperandMode::TypeExpr);
    let pos = if x_is_type {
        sel.sel.pos().0 as u32
    } else {
        sel.x.pos().0 as u32
    };
    handle_deprecation(pass, deprs, depr, &name, &pkg_path, pos, current_fn).map(|msg| (pos, msg))
}

fn struct_lit_diagnostics(
    pass: &Pass<'_>,
    deprs: &DeprecatedResult,
    dep_cache: &mut DepDeprecatedCache,
    lit: &CompositeLit,
    current_fn: Option<guff_types::arena::ObjectId>,
) -> Vec<(u32, String)> {
    let Some(typ_expr) = lit.ty.as_ref() else {
        return Vec::new();
    };
    let info = match pass.types_info() {
        Some(i) => i,
        None => return Vec::new(),
    };
    let artifacts = match pass.pkg().type_artifacts.as_ref() {
        Some(a) => a,
        None => return Vec::new(),
    };
    let Some(tv) = info.types.get(&typ_expr.id()) else {
        return Vec::new();
    };
    if !matches!(
        artifacts.types.get(tv.typ.underlying(&artifacts.types)),
        TypeData::Struct(_)
    ) {
        return Vec::new();
    }
    let mut out = Vec::new();
    // One selector for the whole literal: only its key changes, and cloning
    // the type expression for every key allocates it again each time.
    let mut synthetic: Option<SelectorExpr> = None;
    for elt in &lit.elts {
        let Expr::KeyValueExpr(kv) = elt else {
            continue;
        };
        let Expr::Ident(key) = &*kv.key else {
            continue;
        };
        let sel = match &mut synthetic {
            Some(sel) => {
                sel.sel = key.clone();
                &*sel
            }
            None => &*synthetic.insert(SelectorExpr {
                x: typ_expr.clone(),
                sel: key.clone(),
                id: 0,
            }),
        };
        if let Some(d) = selector_diagnostic(pass, deprs, dep_cache, sel, current_fn) {
            out.push(d);
        }
    }
    out
}

fn import_diagnostic(
    pass: &Pass<'_>,
    deprs: &DeprecatedResult,
    dep_cache: &mut DepDeprecatedCache,
    spec: &ImportSpec,
) -> Option<(u32, String)> {
    let info = pass.types_info()?;
    // Explicit `import foo "path"` → defs[alias]; bare `import "path"` →
    // implicits keyed on the ImportSpec node (not the path BasicLit).
    let imp_obj = if let Some(name) = &spec.name {
        info.defs.get(&name.id).and_then(|o| *o)
    } else {
        info.implicits.get(&spec.id).copied()
    }?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let ObjectData::PkgName(pn) = artifacts.objects.get(imp_obj) else {
        return None;
    };
    let imported = artifacts.packages.get(pn.imported());
    // `path` is the imported package's own path, which keys guff's lookups of
    // the package fact. Upstream names the package by the literal with its
    // first and last byte cut off (`p[1 : len(p)-1]`) — a raw `` `io/ioutil` ``
    // is `io/ioutil`, an escaped `"io/iouti\x6c"` keeps its escape — and uses
    // that for the message, the stdlib test and the exemptions below.
    let path = imported.path();
    let lit = spec.path.value.as_str();
    let p = lit.get(1..lit.len().saturating_sub(1)).unwrap_or(lit);
    if related_pkg_path(pass, p) {
        return None;
    }
    // Upstream: `if path == "github.com/golang/protobuf/proto" { gen, ok :=
    // code.Generator(pass, spec.Path.Pos()); if ok && gen ==
    // generated.ProtocGenGo { return } }` — protoc-gen-go output may import
    // the deprecated package. Only that generator: mockgen output importing it
    // is still reported.
    if p == "github.com/golang/protobuf/proto"
        && guff_analysis::code::generator_at(pass, spec.path.value_pos.0 as u32)
            == Some(guff_analysis::passes::facts::generated::Generator::ProtocGenGo)
    {
        return None;
    }
    // Export-only stdlib deps never run `fact_deprecated`. Synthesize the
    // package fact from the knowledge table + frozen GOROOT package docs.
    // Third-party: package docs survive Mode::NONE, but fact remapping can
    // miss them — cheap Mode::NONE reparse of file docs only (not full
    // PARSE_COMMENTS object scan).
    let synthetic;
    let depr = if let Some(d) = deprs.packages.get(&pn.imported()) {
        d
    } else if let Some(msg) = stdlib_package_deprecation_msg(path) {
        if stdlib_deprecations().get(path).is_none() {
            return None;
        }
        synthetic = IsDeprecated {
            msg: msg.to_string(),
        };
        &synthetic
    } else if worth_package_doc_scan(path) || is_local_source_dep(pass, path) {
        // Cheap Mode::NONE package-doc reparse when fact remapping missed.
        // Gated: unrestricted third-party import scans dominate cold ./... wall.
        let Some(msg) = dep_facts(pass, dep_cache, path, false).package.clone() else {
            return None;
        };
        synthetic = IsDeprecated { msg };
        &synthetic
    } else {
        return None;
    };
    let pos = spec.path.value_pos.0 as u32;
    // `handleDeprecation(depr, spec.Path, path, path, nil)`: v0.8.1 names the
    // package by its unquoted path; v0.7.0 rendered the quoted literal.
    handle_deprecation(pass, deprs, depr, p, p, pos, None).map(|msg| (pos, msg))
}

fn sa1019_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "SA1019",
        doc: "using a deprecated function, variable, constant or field",
        url: "https://staticcheck.dev/docs/checks/#SA1019",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![
            inspect::analyzer(),
            deprecated::analyzer(),
            generated::analyzer(),
        ],
        fact_types: vec![],
    }
}

/// SA1019 analyzer singleton.
pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(sa1019_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn sa1019_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }

    fn pkg(path: &str, files: &[&str]) -> Package {
        Package {
            id: path.to_string(),
            pkg_path: path.to_string(),
            go_files: files.iter().map(std::path::PathBuf::from).collect(),
            ..Package::default()
        }
    }

    fn with_imports(mut p: Package, imports: &[Package]) -> Package {
        p.imports = imports
            .iter()
            .map(|i| (i.pkg_path.clone(), Arc::new(i.clone())))
            .collect();
        p
    }

    #[test]
    fn resolve_import_finds_a_direct_import() {
        let dep = pkg("example.com/dep", &["dep.go"]);
        let root = with_imports(pkg("example.com/root", &["root.go"]), &[dep]);
        let hit = resolve_import(&root, "example.com/dep").expect("direct import");
        assert_eq!(hit.pkg_path, "example.com/dep");
    }

    #[test]
    fn resolve_import_finds_a_package_only_reachable_transitively() {
        // The shape SA1019 needs: `root` imports `dep`, `dep` embeds a struct
        // from `inner`, and a promoted field's *declaring* package is `inner` —
        // which `root` never imports.
        let inner = pkg("example.com/inner", &["inner.go"]);
        let dep = with_imports(pkg("example.com/dep", &["dep.go"]), &[inner]);
        let root = with_imports(pkg("example.com/root", &["root.go"]), &[dep]);
        let hit = resolve_import(&root, "example.com/inner").expect("transitive import");
        assert_eq!(hit.pkg_path, "example.com/inner");
        assert_eq!(hit.go_files.len(), 1);
    }

    #[test]
    fn resolve_import_skips_a_transitive_stub_with_no_sources() {
        // An import the driver response has no package for stays the id-only
        // stub even after the graph is stitched. Scanning one would cache
        // "scanned, no facts" process-wide and silence the symbol for every
        // other root package, so a fileless hit is not an answer.
        let stub = pkg("example.com/inner", &[]);
        let dep = with_imports(pkg("example.com/dep", &["dep.go"]), &[stub]);
        let root = with_imports(pkg("example.com/root", &["root.go"]), &[dep]);
        assert!(resolve_import(&root, "example.com/inner").is_none());
    }

    #[test]
    fn resolve_import_terminates_on_an_import_cycle() {
        // Test variants make the graph cyclic in practice (`P [P.test]`), and a
        // missing path walks the whole reachable set before giving up.
        let mut a = pkg("example.com/a", &["a.go"]);
        let b = with_imports(pkg("example.com/b", &["b.go"]), &[a.clone()]);
        a = with_imports(a, &[b]);
        let root = with_imports(pkg("example.com/root", &["root.go"]), &[a]);
        assert!(resolve_import(&root, "example.com/nope").is_none());
    }

    /// A prefix read is only an answer when it reaches the `package` clause.
    ///
    /// The scan reads `PACKAGE_DOC_PREFIX` bytes because "the answer lives
    /// entirely before the `package` clause". Two things follow that the first
    /// version of it did not do. A prefix that *straddles* a declaration is not
    /// a parseable Go file, so it has to be cut back to the end of the clause
    /// before parsing — aws-sdk-go's `aws/credentials/credentials.go` is 12 KB
    /// with its doc in the first 2 KB, and parsing the raw 8 KB prefix simply
    /// errored. And a prefix that never reaches the clause cannot answer at
    /// all — `aws/session/doc.go` is 14.7 KB of package doc with the clause at
    /// byte 14677, so the `Deprecated:` line is past the prefix too.
    #[test]
    fn package_clause_end_bounds_the_text_handed_to_the_parser() {
        // Cut at the end of the clause line, not at the start of it.
        let src = b"// Package p is a package.\n//\n// Deprecated: use q.\npackage p\n\nfunc F() {}\n";
        let end = package_clause_end(src).expect("clause found");
        assert_eq!(&src[..end], b"// Package p is a package.\n//\n// Deprecated: use q.\npackage p\n");

        // A file that begins with the clause.
        assert_eq!(package_clause_end(b"package p\n\nfunc F() {}\n"), Some(10));

        // No trailing newline after the clause: the end is the end of input.
        assert_eq!(package_clause_end(b"// d\npackage p"), Some(14));

        // A comment line mentioning the word cannot match: it starts with `//`.
        let commented = b"// this package is fine\npackage p\n";
        let end = package_clause_end(commented).expect("clause found");
        assert_eq!(&commented[..end], commented);

        // No clause at all — the caller must read more of the file.
        assert!(package_clause_end(b"// just a comment, no clause yet\n").is_none());
    }

    /// The cut is what makes the parse succeed: the same bytes, truncated at an
    /// arbitrary offset, are not a Go file.
    #[test]
    fn a_truncated_prefix_does_not_parse_but_the_clause_cut_does() {
        let mut src = Vec::from(
            &b"// Package p is a package.\n//\n// Deprecated: use q.\npackage p\n\n"[..],
        );
        for i in 0..200 {
            src.extend_from_slice(format!("func F{i}() int {{ return {i} }}\n").as_bytes());
        }
        // An arbitrary cut lands inside a declaration.
        let chopped = &src[..src.len() - 12];
        let fset = FileSet::new();
        assert!(
            parse_file(&fset, "p.go", chopped, guff::parser::SKIP_OBJECT_RESOLUTION).is_err(),
            "a truncated file should not parse"
        );

        let end = package_clause_end(&src).expect("clause found");
        let fset = FileSet::new();
        let file = parse_file(&fset, "p.go", &src[..end], guff::parser::SKIP_OBJECT_RESOLUTION)
            .expect("doc + clause is a complete file");
        // The trailing space is upstream's: `doc.Text()` ends the paragraph
        // with one and `strings.Replace(alt, "\\n", " ", -1)` keeps it.
        assert_eq!(
            extract_deprecated_message(&file.doc).as_deref(),
            Some("use q. ")
        );
    }

    /// A package doc is not required to live in `doc.go` or `{basename}.go` —
    /// Go puts it on whichever file carries the comment above `package`.
    /// `prefer_package_doc_files` may *order* those two first, but it must not
    /// drop the rest: go-libp2p's `pstoreds` keeps its deprecation in
    /// `deprecate.go`, and dropping the file meant SA1019 never saw it and
    /// celestia-node's `//nolint:staticcheck` read as unused.
    #[test]
    fn package_doc_scan_keeps_every_file_and_prefers_the_conventional_ones() {
        let files: Vec<std::path::PathBuf> = [
            "/m/pstoreds/cache.go",
            "/m/pstoreds/deprecate.go",
            "/m/pstoreds/pstoreds.go",
            "/m/pstoreds/doc.go",
            "/m/pstoreds/addr_book_test.go",
        ]
        .iter()
        .map(std::path::PathBuf::from)
        .collect();

        let got: Vec<&str> = prefer_package_doc_files(&files, "github.com/libp2p/pstoreds")
            .into_iter()
            .map(|(_, p)| p.file_name().and_then(|s| s.to_str()).unwrap())
            .collect();

        // `doc.go` first, then `{basename}.go`, then the rest in their original
        // order — and `_test.go` is the only thing excluded.
        assert_eq!(
            got,
            vec!["doc.go", "pstoreds.go", "cache.go", "deprecate.go"],
        );
    }

    /// The index each entry keeps is its position in the *original* list, which
    /// the caller uses to ask the package for bytes it already holds. Sorting
    /// must not invalidate it.
    #[test]
    fn package_doc_scan_keeps_the_original_index() {
        let files: Vec<std::path::PathBuf> = ["/m/p/a.go", "/m/p/doc.go", "/m/p/b.go"]
            .iter()
            .map(std::path::PathBuf::from)
            .collect();
        let got = prefer_package_doc_files(&files, "example.com/p");
        assert_eq!(got[0].0, 1, "doc.go is index 1 in the original list");
        assert_eq!(
            got[0].1.file_name().and_then(|s| s.to_str()),
            Some("doc.go")
        );
    }

    fn object_docs(src: &[u8], mode: Mode) -> Option<PkgDeprecatedFacts> {
        let file = parse_file(&FileSet::new(), "dep.go", src, mode).ok()?;
        let mut out = PkgDeprecatedFacts {
            package: extract_deprecated_message(&file.doc),
            ..PkgDeprecatedFacts::default()
        };
        collect_object_docs(&file, &mut out);
        Some(out)
    }

    const FULL_MODE: Mode = Mode(COMMENTS_ONLY.0 | SKIP_STAMP_NODE_IDS.0);

    /// Every place a skipped body could disturb the docs around it.
    const BODIES: &str = r##"// Package dep is old.
//
// Deprecated: package message.
package dep

// Deprecated: before.
func Before() {
	// Deprecated: inside a body.
	type local struct {
		// Deprecated: inside a local type.
		F int
	}
	_ = "}" + `}
// Deprecated: in a raw string.
func NotReal() {}
`
	_ = '}'
	_ = '\''
	_ = "\"}"
	/* } */
	// }
//line other.go:100
	if true {
		_ = func() { _ = map[string]struct{}{"{": {}} }
	}
	// trailing
}
// Deprecated: glued to the previous brace.
func Glued() {}

// Deprecated: no body.
func NoBody(x int) int

type T struct {
	// Deprecated: field message.
	Old, Older int
	New        int // Deprecated: trailing, not a doc.
}

// Deprecated: value receiver.
func (t T) ByValue() { _ = "{" }

// Deprecated: pointer receiver.
func (t *T) ByPointer() {
}

type G[P any] struct{ p P }

// Deprecated: generic receiver.
func (g *G[P]) Get() P { return g.p }

// Deprecated: generic function.
func Generic[P interface{ ~int }](p P) { _ = p }

var V = func() int {
	// Deprecated: inside a literal.
	return len("}")
}()

// Deprecated: after a literal.
var W = 1

// Deprecated: group message.
var (
	A = func() { _ = `{` }
	// Deprecated: spec message.
	B = 2
)

type I interface {
	// Deprecated: interface method.
	Old()
	New()
}

// Deprecated: last.
const Last = 1
"##;

    #[test]
    fn skipping_bodies_keeps_every_object_doc() {
        let skipped = object_docs(BODIES.as_bytes(), OBJECT_DOCS_MODE).expect("parse");
        assert_eq!(
            Some(&skipped),
            object_docs(BODIES.as_bytes(), FULL_MODE).as_ref()
        );

        let sorted = |m: &HashMap<String, String>| {
            let mut v: Vec<String> = m.iter().map(|(k, v)| format!("{k}: {v}")).collect();
            v.sort();
            v
        };
        assert_eq!(skipped.package.as_deref(), Some("package message. "));
        assert_eq!(
            sorted(&skipped.objects),
            [
                "A: group message. ",
                "B: spec message. ",
                "Before: before. ",
                "Generic: generic function. ",
                "Glued: glued to the previous brace. ",
                "Last: last. ",
                "NoBody: no body. ",
                "W: after a literal. ",
            ]
        );
        assert_eq!(skipped.methods.len(), 4, "{:?}", skipped.methods);
        assert_eq!(skipped.fields.len(), 2, "{:?}", skipped.fields);
    }

    /// The package-doc scan skips a file on the seed's hint alone, so the hint
    /// must say "may" for every file the scan's own probe would accept.
    #[test]
    fn package_hint_never_rules_out_an_interesting_file() {
        use guff_analysis::source_hints::SourceHints;
        // (source, may the hint keep the file)
        let cases: &[(&str, bool)] = &[
            ("// Deprecated: x.\npackage p\n", true),
            ("/*\nDeprecated: x.\n*/\npackage p\n", true),
            ("/*\n * Deprecated: x.\n */\npackage p\n", true),
            ("// Deprecated: x.\r\npackage p\r\n", true),
            ("/* Deprecated: x. */ package p\n", true),
            ("package p\n\n// Deprecated: x.\nfunc F() {}\n", false),
            ("// Doc.\npackage p\n\n// Deprecated: x.\nfunc F() {}\n", false),
            ("package p\n\n// Deprecated: x.\nvar s = `\npackage q\n`\n", true),
            ("package p\n", false),
        ];
        for (src, keeps) in cases {
            let hint = SourceHints::of(src.as_bytes()).may_contain_package_deprecated();
            assert_eq!(hint, *keeps, "{src:?}");
            assert!(
                hint || !src_has_package_deprecated_doc(src.as_bytes()),
                "{src:?} is interesting but the hint rules it out"
            );
        }
    }
}
