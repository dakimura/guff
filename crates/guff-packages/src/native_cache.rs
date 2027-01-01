//! Warm disk cache for the native package lister (PERF_TASKS_V2 §C-3c).
//!
//! Mirrors the `go list` stdout cache under `$GUFF_CACHE/golist/`: once the
//! package graph is computed, subsequent warm runs reload it instead of
//! re-walking GOMODCACHE + GOROOT (~0.8s → tens of ms).
//!
//! Reads are allowed under `--no-cache` (C-7 golist peek pattern); writes stay
//! gated by [`cache_enabled`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use guff_build::func_bodies::may_have_bodyless_func;

use crate::config::Config;
use crate::package::{DriverResponse, Error, ErrorKind, Module, Package};
use crate::typecheck::TypecheckEnv;

fn guff_cache_dir() -> Option<PathBuf> {
    for key in ["GUFF_CACHE", "GOLANGCI_LINT_CACHE"] {
        if let Ok(v) = std::env::var(key) {
            if v.is_empty() || v == "off" {
                continue;
            }
            let p = PathBuf::from(&v);
            if p.is_absolute() {
                return Some(p);
            }
        }
    }
    if let Ok(xdg) = std::env::var("XDG_CACHE_HOME") {
        if !xdg.is_empty() {
            return Some(PathBuf::from(xdg).join("guff"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        return std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join("Library/Caches/guff"));
    }
    #[cfg(target_os = "windows")]
    {
        return std::env::var_os("LOCALAPPDATA").map(|h| PathBuf::from(h).join("guff"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache/guff"));
    }
    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

fn cache_path(key: &str) -> Option<PathBuf> {
    let dir = guff_cache_dir()?;
    let prefix = key.get(..2).unwrap_or("00");
    Some(
        dir.join("native_list")
            .join(prefix)
            .join(format!("{key}.json")),
    )
}

// v3: the key covers the toolchain and its file-selection tags (below), and
// retires graphs listed before test-only roots / the xtest import edge matched
// `go list`. A v2 graph listed under go1.26 answered go1.27 with the v1
// `encoding/json` files, since nothing in its key named the toolchain.
//
// v4: a go.mod / go.work `godebug` entry `cmd/go` refuses now bails (the run
// fails like golangci-lint's); a v3 graph of such a module would keep
// answering as if the entry were fine.
//
// v5: dependencies in an unversioned module carry their invalid `//go:debug`
// error too (the root shows it as `could not import`); a v4 graph has it on
// roots only.
//
// v6: directories keep the path they were reached by (`$PWD`, go.work `use`,
// local `replace`, a linked package dir) instead of the canonical one, and
// `./...` no longer descends into a symlinked directory. Neither changes the
// key when the working directory itself is not a link, so a v5 graph would
// keep the canonical paths and the extra packages.
//
// v7: a pattern naming a `.go` file (`./a.go`) bails to `go list`, which
// builds the `command-line-arguments` package. The native lister used to
// take it for a directory and list nothing, and v6 kept that empty graph
// under the same key — the fix would never be seen by anyone who had run it.
//
// v8: a directory named by a pattern with no buildable Go file (`./emptydir`,
// `./ign` with only `//go:build ignore` files) bails to `go list`, which
// lists it with its `no Go files` / `build constraints exclude` error. A v7
// graph had silently dropped that root under the same key.
//
// v9: `deps` are indices into a graph-wide `dep_names` table, and
// `compiled_go_files` is left out when it equals `go_files` (PERF V9-64). Same
// graph, smaller file: prometheus `./...` holds 368k `deps` entries naming only
// 1,718 distinct ids, and those strings were two thirds of a 15.7 MB file the
// warm path parses on every run.
//
// v10: each package's `deps` is one string of fixed-width base-64 digits
// ([`encode_deps`]) instead of a JSON array of integers (PERF V9-74). Parsing
// 356k integers was 2.7ms of the 6.5ms prometheus `./...` spends in
// `serde_json::from_slice`; scanning one string per package and decoding it
// with a table is 0.6ms.
//
// v11: `imports` name their package ids the same way, as one base-64 string
// of indices into the (now graph-wide id) table, with the few source paths
// that differ from the id kept on the side (PERF V9-75). The 18k
// `[path, id]` string pairs of prometheus `./...` were 1.3ms of parsing, and
// giving each its own stub `Package` another 2ms; the stubs are now one per
// distinct id, shared by every importer (`connect_imports` only reads their
// `id` and replaces them).
//
// v12: the graph carries the listing-relevant state of every `.go` file in
// the main modules' package directories ([`CachedDir`]). The key holds only
// file *names*, so an edit that added an import used to be served the graph
// from before it, with the new import and its package missing.
//
// v13: `...` reaches `node_modules`, leaves out go.mod's `ignore` directories
// and matches nothing under `./_x/...`; a directory of another module or with
// two package names bails. A v12 graph has the wrong roots under the same key.
//
// v14: a listing with a package error is not stored (a v13 graph had dropped
// the error, so the second run lost its `typecheck` issue), and what decides
// such an error outside the headers is checked: whether the `//go:embed`
// patterns resolve, and the bodies and assembly of a package that declares a
// function without a body.
//
// v15: the files checked are those of every directory that can change
// (`replace => ../x`, a workspace module elsewhere) and of the directories
// under the patterns that gave no package: with all its files excluded by a
// build constraint, a directory was in no graph, so taking the constraint
// away went unnoticed.
//
// v16: an import is looked for in every module that could hold it, and not in
// a directory below another `go.mod`: a v15 graph has `x/api` in the module
// `x`, read from `./api` even where the `go.mod` requires a published one.
//
// v17: a module replaced by a local directory carries the `go` line of its
// `go.mod`; a v16 graph has it empty, which now reads as go1.16.
//
// v18: in a workspace the `go.mod` files of the dependencies have a say in the
// versions; a v17 graph can hold sources older than those `go list` selects.
//
// v20: a graph is only made of `go.mod` / `go.work` files that `go` reads
// without an error; a v19 one may stand for files `go list` refuses.
//
// v21: a package in a directory named `x.test` gets its `[P.test]` variant like
// any other; a v20 graph leaves it, and what it imports, on the plain `P`.
// One in a directory `P_test` no longer counts as the external test of `P`.
//
// v22: a load without export data leaves the `//go:embed` patterns outside
// test files unresolved; a v21 graph of one has their files.
//
// v23: with a `vendor/`, a listing is only made when `modules.txt` agrees with
// the `go.mod` files; a v22 one may stand for a tree `go list` refuses. And a
// C file in a package without cgo is an error, which a v22 graph leaves out.
//
// v24: the files of `P [P.test]` that import "C" come after its test files; a
// v23 graph has them before.
//
// v25: a listing with a package error that the checked files alone decide is
// stored, with the error; a guff that reads v24 would drop it. And a v24 graph
// has the files whose `//go:build` line below a block comment went unread.
//
// v26: a v25 graph has the files whose constraint comes after a byte order
// mark, or is an indented `+build` line.
//
// v27: a v26 graph can have an import `cmd/go` refuses (`use of internal
// package p not allowed`, a `package main`, a path with `vendor` in it).
//
// v28: a graph tells which packages use SWIG.
//
// v29: a v28 graph can be of modules that `go.sum` has no checksum of.
// v30: nor were the sums of a workspace looked at in a v29 graph.
const NATIVE_LIST_CACHE_VERSION: &str = "native-list-v30";

#[derive(Debug, Serialize, Deserialize)]
struct CachedGraph {
    version: String,
    compiler: String,
    arch: String,
    roots: Vec<String>,
    /// Every distinct id any package's `deps` or `imports` names;
    /// `CachedPackage::deps` and `CachedPackage::imports` index into it.
    dep_names: Vec<String>,
    /// Digits per index in every `CachedPackage::deps` and
    /// `CachedPackage::imports` string.
    dep_width: u8,
    packages: Vec<CachedPackage>,
    /// What the lister read from each `.go` file outside the module cache and
    /// GOROOT ([`snapshot_local`]), checked by [`validate_local`] on every
    /// load.
    local: Local,
}

/// The files that decided a listing and can change.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Local {
    dirs: Vec<CachedDir>,
    /// The nearest `go.mod` above each package directory, with a digest of it:
    /// a `replace => ../x` target's is in no key.
    mods: Vec<(PathBuf, String)>,
    /// The directories from a package's up to that `go.mod`: another one in
    /// them takes the package out of its module.
    inner: Vec<PathBuf>,
    /// Where an import was looked for and not found, as `(directory, module
    /// root)`: a package there makes the import ambiguous, or another's. Of
    /// the native lister only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rejected: Vec<(PathBuf, PathBuf)>,
}

impl Local {
    /// Have the entry end with a change of `go_mod` as well.
    pub(crate) fn watch_mod(&mut self, go_mod: PathBuf) {
        let digest = file_digest(&go_mod);
        self.mods.push((go_mod, digest));
    }
}

/// One directory whose files can change: every `.go` file in it, by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CachedDir {
    dir: String,
    /// Sorted by name.
    files: Vec<CachedFile>,
    /// Each `//go:embed` pattern of the files, with the error it resolves to
    /// (empty for none): the embedded files come and go without a `.go` file
    /// changing. Per pattern, and with the files a build constraint leaves
    /// out, so an error here need not be one of the package.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    embeds: Vec<(String, String)>,
    /// Set when some file may declare a function without a body: the names of
    /// the directory's non-Go sources. One of them, or a `//go:linkname` in
    /// any of the Go files, is what makes such a function legal, so the
    /// `sig` of every file here is of the whole file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bodyless: Option<Vec<String>>,
    /// The C, C++, Objective-C, Fortran and SWIG sources, as `(name, size,
    /// mtime)`: in a package without cgo they are an error of it, unless a
    /// build constraint in them leaves them out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    foreign: Vec<(String, u64, u64)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CachedFile {
    name: String,
    size: u64,
    /// Modification time, nanoseconds since the epoch.
    mtime: u64,
    /// [`listing_signature`] of the file.
    sig: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct CachedPackage {
    id: String,
    name: String,
    pkg_path: String,
    dir: PathBuf,
    go_files: Vec<PathBuf>,
    /// `None` when it equals `go_files` (always, unless cgo rewrote it).
    compiled_go_files: Option<Vec<PathBuf>>,
    ignored_files: Vec<PathBuf>,
    /// Resolved package ids of the imports, sorted by source import path,
    /// as [`encode_deps`] indices into [`CachedGraph::dep_names`].
    imports: String,
    /// `(position in imports, source import path)` for the imports whose
    /// source path is not the id (vendored, test variants), ascending by
    /// position; every other import's source path is its id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    import_paths: Vec<(u32, String)>,
    /// Indices into [`CachedGraph::dep_names`], in `Package::deps` order,
    /// written by [`encode_deps`] with [`CachedGraph::dep_width`] digits each.
    deps: String,
    module: Option<CachedModule>,
    for_test: String,
    #[serde(default)]
    has_cgo: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    uses_swig: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cgo_files: Vec<PathBuf>,
    /// Messages for which [`follows_from_files`] holds. They have no position.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    errors: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct CachedModule {
    path: String,
    version: String,
    main: bool,
    indirect: bool,
    dir: PathBuf,
    go_mod: PathBuf,
    go_version: String,
}

pub(crate) fn cache_enabled(cfg: &Config) -> bool {
    if cfg.disable_cache {
        return false;
    }
    peek_allowed()
}

/// Read path remains open under `--no-cache` (C-7 golist peek pattern).
/// Writes stay gated by [`cache_enabled`].
fn peek_allowed() -> bool {
    for key in ["GUFF_CACHE", "GOLANGCI_LINT_CACHE"] {
        if let Ok(v) = std::env::var(key) {
            if v == "off" {
                return false;
            }
        }
    }
    true
}

/// Where the graph for one load is cached.
pub(crate) struct Slot {
    path: PathBuf,
    /// The directories under the patterns that hold a `.go` file.
    walked: Vec<PathBuf>,
}

/// `None` when there is nothing to read and nothing may be written: the key
/// takes a walk over the `.go` file names.
///
/// Made before listing, and used for the store as well: a file that appears
/// while the lister runs must not end up in the key of a graph without it.
pub(crate) fn slot(cfg: &Config, patterns: &[String]) -> Option<Slot> {
    if !peek_allowed() {
        return None;
    }
    if !cache_enabled(cfg) && !guff_cache_dir()?.join("native_list").is_dir() {
        return None;
    }
    let (key, walked) = cache_key(cfg, patterns);
    Some(Slot { path: cache_path(&key)?, walked })
}

/// `validate: false` is for the speculative peek only: a graph it guesses
/// from is checked against the authoritative one before anything uses it
/// (`SpeculativeSeed::matches`), so it need not pay for the file check.
pub(crate) fn try_load(cfg: &Config, slot: &Slot, validate: bool) -> Option<DriverResponse> {
    let path = &slot.path;
    let bytes = std::fs::read(path).ok()?;
    let cached: CachedGraph = serde_json::from_slice(&bytes).ok()?;
    if cached.version != NATIVE_LIST_CACHE_VERSION {
        return None;
    }
    // The key covers go.mod, the env and the `.go` name set under the
    // patterns. Edits to the files the lister read are checked here: a stat
    // per file, and a re-read only of a file whose size or time moved.
    let mut cached = cached;
    if !validate {
        return cached.into_driver_response(cfg);
    }
    match validate_local(&cached.local)? {
        Fresh::Unchanged => {}
        Fresh::Restat(local) => {
            // Same listing, new stats: store them, so the next run does not
            // read the edited files again.
            cached.local = local;
            if cache_enabled(cfg) {
                if let Ok(bytes) = serde_json::to_vec(&cached) {
                    let tmp = path.with_extension("tmp");
                    if std::fs::write(&tmp, bytes).is_ok() {
                        let _ = std::fs::rename(&tmp, path);
                    }
                }
            }
        }
    }
    cached.into_driver_response(cfg)
}

pub(crate) enum Fresh {
    Unchanged,
    /// Some file was touched without changing what the lister reads from it.
    Restat(Local),
}

/// Whether the recorded files still read as they did when the packages were
/// listed; `None` when one does not (or a `.go` file came or went).
pub(crate) fn validate_local(local: &Local) -> Option<Fresh> {
    use rayon::prelude::*;

    if local.mods.iter().any(|(path, digest)| file_digest(path) != *digest)
        || local.inner.par_iter().any(|d| d.join("go.mod").is_file())
        || local.rejected.par_iter().any(|(dir, module_dir)| {
            !guff_golist::Rejected { dir: dir.clone(), module_dir: module_dir.clone() }.still_holds()
        })
    {
        return None;
    }
    let checked: Vec<Option<CachedDir>> = local
        .dirs
        .par_iter()
        .map(|d| -> Option<Option<CachedDir>> {
            let dir = Path::new(&d.dir);
            let (names, foreign) = source_names(dir)?;
            if with_stat(dir, foreign)? != d.foreign {
                return None;
            }
            if names.len() != d.files.len() || names.iter().zip(&d.files).any(|(n, f)| *n != f.name) {
                return None;
            }
            let mut refreshed: Option<Vec<CachedFile>> = None;
            for (i, f) in d.files.iter().enumerate() {
                let (size, mtime) = stat(&dir.join(&f.name))?;
                if size == f.size && mtime == f.mtime {
                    continue;
                }
                let (now, _) = snapshot_file(dir, &f.name, d.bodyless.is_some())?;
                if now.sig != f.sig {
                    return None;
                }
                refreshed.get_or_insert_with(|| d.files.clone())[i] = now;
            }
            if d.embeds.iter().any(|(p, e)| embed_error(dir, p) != *e) {
                return None;
            }
            if d.bodyless.as_ref().is_some_and(|names| guff_golist::non_go_sources(dir) != *names) {
                return None;
            }
            Some(refreshed.map(|files| CachedDir { files, ..d.clone() }))
        })
        .collect::<Option<Vec<_>>>()?;
    if checked.iter().all(Option::is_none) {
        return Some(Fresh::Unchanged);
    }
    let dirs = checked
        .into_iter()
        .zip(&local.dirs)
        .map(|(new, old)| new.unwrap_or_else(|| old.clone()))
        .collect();
    Some(Fresh::Restat(Local { dirs, ..local.clone() }))
}

/// Of the content; empty for a file that cannot be read.
fn file_digest(path: &Path) -> String {
    std::fs::read(path).map(|b| hex_encode(&Sha256::digest(b)[..16])).unwrap_or_default()
}

/// The `.go` file names in `dir`, sorted. Without those `go/build` does not
/// look at: a directory (`nats.go/`), and a name starting with `.` or `_`,
/// whatever it is (an editor's `.#a.go` lock is a dangling link).
pub(crate) fn go_file_names(dir: &Path) -> Option<Vec<String>> {
    source_names(dir).map(|(go, _)| go)
}

/// [`go_file_names`], and the names for [`CachedDir::foreign`].
fn source_names(dir: &Path) -> Option<(Vec<String>, Vec<String>)> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let is_source = name.ends_with(".go") || guff_build::is_foreign_source(&name);
            if !is_source || name.starts_with(['.', '_']) {
                return None;
            }
            let kind = e.file_type().ok()?;
            let is_dir = kind.is_dir() || (kind.is_symlink() && e.path().is_dir());
            (!is_dir).then_some(name)
        })
        .collect();
    names.sort();
    Some(names.into_iter().partition(|name| name.ends_with(".go")))
}

fn with_stat(dir: &Path, names: Vec<String>) -> Option<Vec<(String, u64, u64)>> {
    names
        .into_iter()
        .map(|name| {
            let (size, mtime) = stat(&dir.join(&name))?;
            Some((name, size, mtime))
        })
        .collect()
}

fn stat(path: &Path) -> Option<(u64, u64)> {
    let md = std::fs::metadata(path).ok()?;
    let mtime = md
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos() as u64;
    Some((md.len(), mtime))
}

/// The error `pattern` alone gives in `dir`; empty when it resolves.
fn embed_error(dir: &Path, pattern: &str) -> String {
    guff_golist::resolve_embed(dir, &[pattern.to_string()])
        .err()
        .map(|e| e.msg)
        .unwrap_or_default()
}

/// The file's entry and its content. `whole`: see [`CachedDir::bodyless`].
fn snapshot_file(dir: &Path, name: &str, whole: bool) -> Option<(CachedFile, Vec<u8>)> {
    let path = dir.join(name);
    let (size, mtime) = stat(&path)?;
    let content = std::fs::read(&path).ok()?;
    let file = CachedFile {
        name: name.to_string(),
        size,
        mtime,
        sig: listing_signature(&content, whole),
    };
    Some((file, content))
}

/// `listed`: whether a file is in some package of the listing, which has no
/// error. `None` as well when a pattern of such a file does not resolve: the
/// target went away since, and the listing is not to be kept.
fn snapshot_dir(dir: &Path, listed: &(dyn Fn(&Path) -> bool + Sync)) -> Option<CachedDir> {
    let (names, foreign) = source_names(dir)?;
    let mut files = names
        .iter()
        .map(|n| snapshot_file(dir, n, false))
        .collect::<Option<Vec<_>>>()?;
    let bodyless = files
        .iter()
        .any(|(_, content)| may_have_bodyless_func(content))
        .then(|| guff_golist::non_go_sources(dir));
    if bodyless.is_some() {
        for (file, content) in &mut files {
            file.sig = listing_signature(content, true);
        }
    }
    let mut embeds: Vec<(String, String)> = Vec::new();
    for (file, content) in files.iter().filter(|(_, content)| imports_embed(content)) {
        for e in guff_build::parse_go_embeds(content) {
            let error = embed_error(dir, &e.pattern);
            if !error.is_empty() && listed(&dir.join(&file.name)) {
                return None;
            }
            embeds.push((e.pattern, error));
        }
    }
    embeds.sort();
    embeds.dedup();
    Some(CachedDir {
        dir: dir.to_str()?.to_string(),
        files: files.into_iter().map(|(f, _)| f).collect(),
        embeds,
        bodyless,
        foreign: with_stat(dir, foreign)?,
    })
}

fn imports_embed(content: &[u8]) -> bool {
    guff_build::go_source::parse_go_file_info(content)
        .is_ok_and(|info| info.imports.iter().any(|i| i == "embed"))
}

/// A digest of what `go/build` reads from a file to list its package: the
/// comments before `package` (build constraints, `//go:debug`), the package
/// name, the imports, and — when it imports `embed` — the `//go:embed`
/// patterns with their positions. A body edit leaves it alone; a file that
/// does not scan is digested whole, and so is one that may declare a function
/// without a body (or, with `whole`, that shares a package with one).
fn listing_signature(content: &[u8], whole: bool) -> String {
    let mut h = Sha256::new();
    if whole || may_have_bodyless_func(content) {
        h.update(b"\0whole\0");
        h.update(content);
        return hex_encode(&h.finalize()[..16]);
    }
    h.update(&content[..guff_build::go_source::leading_comments_len(content)]);
    match guff_build::go_source::parse_go_file_info(content) {
        // One with an error in it is digested whole, too.
        Ok(info) if guff_build::go_source::header_is_plain(content) => {
            h.update(format!("\0{}\0{}\0{:?}", info.package_name, info.imports_c, info.imports).as_bytes());
            if info.imports.iter().any(|i| i == "embed") {
                h.update(format!("\0{:?}", guff_build::parse_go_embeds(content)).as_bytes());
            }
        }
        _ => {
            h.update(b"\0unparsed\0");
            h.update(content);
        }
    }
    hex_encode(&h.finalize()[..16])
}

/// The files that decide the listing in `packages` and can change: those of
/// every package directory but the ones [`immutable_dir`] vouches for, and of
/// the directories in `walked`, which need not have given a package.
///
/// `None` when the listing is not to be kept: a file cannot be read, and so
/// not be checked later, or something changed after `started`, when the lister
/// may have been there already. A file that went away, or was moved into place
/// with its old time, shows in the time of the directory.
///
/// [`immutable_dir`]: crate::immutable::immutable_dir
pub(crate) fn snapshot_local(
    packages: &[Arc<Package>],
    walked: &[PathBuf],
    started: SystemTime,
) -> Option<Local> {
    use rayon::prelude::*;

    let mut dirs = mutable_dirs(packages);
    let mut go_files: std::collections::HashSet<&Path> = std::collections::HashSet::new();
    let mut go_mods: std::collections::BTreeSet<&Path> = std::collections::BTreeSet::new();
    let mut inner: std::collections::BTreeSet<&Path> = std::collections::BTreeSet::new();
    for p in packages.iter().filter(|p| dirs.binary_search(&p.dir.as_path()).is_ok()) {
        go_files.extend(p.go_files.iter().map(PathBuf::as_path));
    }
    // The `go.mod` that is there: one added below the module the listing names
    // takes the package out of it.
    for dir in dirs.iter().filter(|d| d.is_absolute()) {
        for d in dir.ancestors() {
            if inner.contains(d) || go_mods.contains(d) {
                break;
            }
            if d.join("go.mod").is_file() {
                go_mods.insert(d);
                break;
            }
            inner.insert(d);
        }
    }
    let go_mods: Vec<PathBuf> = go_mods.iter().map(|d| d.join("go.mod")).collect();
    dirs.extend(walked.iter().map(PathBuf::as_path));
    dirs.sort();
    dirs.dedup();

    // A time in the future is a clock that is off, not an edit.
    let nanos = |t: SystemTime| t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let from = nanos(started);
    let edited = |mtime: u64| mtime >= from && mtime <= nanos(SystemTime::now());
    let local = Local {
        inner: inner.iter().map(|d| d.to_path_buf()).collect(),
        mods: go_mods.iter().map(|m| (m.clone(), file_digest(m))).collect(),
        rejected: Vec::new(),
        dirs: dirs
            .par_iter()
            .map(|dir| {
                let snapshot = snapshot_dir(dir, &|file| go_files.contains(file))?;
                // After the files were read: they are covered by it.
                let changed = edited(stat(dir)?.1) || snapshot.files.iter().any(|f| edited(f.mtime)) || snapshot.foreign.iter().any(|f| edited(f.2));
                (!changed).then_some(snapshot)
            })
            .collect::<Option<_>>()?,
    };
    let mod_edited = go_mods.iter().any(|m| stat(m).is_some_and(|(_, mtime)| edited(mtime)));
    (!mod_edited).then_some(local)
}

/// The package directories whose files can change, sorted.
pub(crate) fn mutable_dirs(packages: &[Arc<Package>]) -> Vec<&Path> {
    let goroot = crate::immutable::released_goroot(packages.iter().map(Arc::as_ref));
    let mut dirs: Vec<&Path> = packages
        .iter()
        .filter(|p| {
            !p.dir.as_os_str().is_empty() && crate::immutable::immutable_dir(p, goroot.as_ref()).is_none()
        })
        .map(|p| p.dir.as_path())
        .collect();
    dirs.sort();
    dirs.dedup();
    dirs
}

/// Whether `msg` is a `go list` error that the names, headers and foreign
/// sources in the package's own directory decide, which [`Local`] has: every
/// Go file is excluded, or there is a C file and no cgo.
pub(crate) fn follows_from_files(msg: &str) -> bool {
    msg.contains("build constraints exclude all Go files in ")
        || msg.contains(" source files not allowed when not using cgo or SWIG: ")
}

/// `started`: when the lister did.
pub(crate) fn store(
    cfg: &Config,
    slot: &Slot,
    response: &DriverResponse,
    rejected: Vec<guff_golist::Rejected>,
    started: SystemTime,
) {
    if !cache_enabled(cfg) {
        return;
    }
    // Of any other error, what would make it go away is not in the entry.
    let keeps = |e: &Error| e.kind == ErrorKind::List && e.pos.is_empty() && follows_from_files(&e.msg);
    if response.packages.iter().flat_map(|p| &p.errors).any(|e| !keeps(e)) {
        return;
    }
    let Some(mut local) = snapshot_local(&response.packages, &slot.walked, started) else {
        return;
    };
    local.rejected = rejected.into_iter().map(|r| (r.dir, r.module_dir)).collect();
    if let Some(parent) = slot.path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut cached = CachedGraph::from_driver_response(response);
    cached.local = local;
    if let Ok(bytes) = serde_json::to_vec(&cached) {
        let _ = std::fs::write(&slot.path, bytes);
    }
}

/// The key, and the directories under `patterns` that hold a `.go` file.
fn cache_key(cfg: &Config, patterns: &[String]) -> (String, Vec<PathBuf>) {
    let mut h = Sha256::new();
    h.update(NATIVE_LIST_CACHE_VERSION.as_bytes());
    h.update(b"\n");
    h.update(format!("dir={}\n", cfg.dir.display()).as_bytes());
    h.update(format!("tests={}\n", cfg.tests).as_bytes());
    h.update(format!("mode={:?}\n", cfg.effective_mode()).as_bytes());
    // Only such a load compiles the roots, and so finds the functions without
    // a body: a clean graph listed for the other kind says nothing about them.
    h.update(format!("export={}\n", cfg.upstream_export_data).as_bytes());

    let mut flags = cfg.build_flags.clone();
    flags.sort();
    for f in &flags {
        h.update(format!("flag={f}\n").as_bytes());
    }

    let mut pats = patterns.to_vec();
    if pats.is_empty() {
        pats.push(".".into());
    }
    pats.sort();
    for p in &pats {
        h.update(format!("pat={p}\n").as_bytes());
    }

    let mod_dir = find_go_mod_dir(&cfg.dir);
    if let Some(mod_dir) = mod_dir.as_ref() {
        for name in ["go.mod", "go.sum", "go.work", "go.work.sum"] {
            let path = mod_dir.join(name);
            match std::fs::read(&path) {
                Ok(bytes) => {
                    h.update(format!("file={name}\n").as_bytes());
                    h.update(&bytes);
                    h.update(b"\n");
                }
                Err(_) => {
                    h.update(format!("file={name}=missing\n").as_bytes());
                }
            }
        }
        // A go.work above the module makes it a workspace (and its
        // `godebug` entries are the ones `cmd/go` checks), yet the loop above
        // only reads one next to go.mod.
        if let Some(ws_dir) = find_go_work_dir_above(mod_dir) {
            match std::fs::read(ws_dir.join("go.work")) {
                Ok(bytes) => {
                    h.update(format!("file={}/go.work\n", ws_dir.display()).as_bytes());
                    h.update(&bytes);
                    h.update(b"\n");
                }
                Err(_) => h.update(b"file=ancestor go.work=unreadable\n"),
            }
        }
        hash_workspace_modules(&mut h, mod_dir);
        // Vendor mode changes resolution without touching go.mod contents.
        let modules_txt = mod_dir.join("vendor").join("modules.txt");
        match std::fs::read(&modules_txt) {
            Ok(bytes) => {
                h.update(b"file=vendor/modules.txt\n");
                h.update(&bytes);
                h.update(b"\n");
            }
            // An empty `vendor/` is one `go list` refuses.
            Err(_) if mod_dir.join("vendor").is_dir() => h.update(b"file=vendor/modules.txt=missing, vendor\n"),
            Err(_) => {
                h.update(b"file=vendor/modules.txt=missing\n");
            }
        }
    }

    let base = if cfg.dir.as_os_str().is_empty() {
        std::env::current_dir().unwrap_or_default()
    } else {
        cfg.dir.clone()
    };
    let module_path = mod_dir
        .as_ref()
        .and_then(|d| read_module_path(&d.join("go.mod")));
    let walked = hash_go_file_names(
        &mut h,
        &base,
        mod_dir.as_deref(),
        &pats,
        module_path.as_deref(),
    );

    let env = cfg.resolved_env();
    let mut interesting: Vec<(String, String)> = Vec::new();
    for entry in &env {
        if let Some((k, v)) = entry.split_once('=') {
            if matches!(
                k,
                "GOOS"
                    | "GOARCH"
                    | "CGO_ENABLED"
                    | "GOTOOLCHAIN"
                    | "GOROOT"
                    | "GOFLAGS"
                    | "GOEXPERIMENT"
                    | "GOWORK"
            ) {
                interesting.push((k.to_string(), v.to_string()));
            }
        }
    }
    interesting.sort();
    for (k, v) in interesting {
        h.update(format!("env {k}={v}\n").as_bytes());
        if k == "GOWORK" {
            hash_named_workspace(&mut h, &v);
        }
    }

    // The toolchain the native lister builds file sets for.
    crate::golist::hash_toolchain(&mut h);

    (hex_encode(&h.finalize()), walked)
}

/// The nearest directory strictly above `mod_dir` holding a `go.work`.
fn find_go_work_dir_above(mod_dir: &Path) -> Option<PathBuf> {
    let mut cur = mod_dir.to_path_buf();
    for _ in 0..64 {
        if !cur.pop() {
            break;
        }
        if cur.join("go.work").is_file() {
            return Some(cur);
        }
    }
    None
}

fn find_go_mod_dir(dir: &Path) -> Option<PathBuf> {
    let mut cur = if dir.as_os_str().is_empty() {
        std::env::current_dir().ok()?
    } else {
        dir.to_path_buf()
    };
    for _ in 0..64 {
        if cur.join("go.mod").is_file() {
            return Some(cur);
        }
        if !cur.pop() {
            break;
        }
    }
    None
}

fn read_module_path(go_mod: &Path) -> Option<String> {
    let text = std::fs::read_to_string(go_mod).ok()?;
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("module ") {
            let path = rest.split("//").next().unwrap_or(rest).trim();
            if !path.is_empty() {
                return Some(path.to_string());
            }
        }
    }
    None
}

/// Fold the `go.work` that holds for `dir` into a cache key, with the `go.mod`
/// of every module it uses: each has a say in what is listed under it
/// (`ignore`, `replace`, `require`). So has that of a directory one of them
/// puts in the place of a module, whether or not a package of it is listed:
/// what it requires counts towards the versions selected. And so have the
/// checksums of all of them: one that is wrong is an error.
pub(crate) fn hash_workspace_modules(h: &mut impl Digest, dir: &Path) {
    let Some(ws_dir) = guff_golist::find_workspace_root(dir) else {
        return;
    };
    hash_workspace_file(h, &ws_dir.join("go.work"));
    // `go work vendor`.
    h.update(std::fs::read(ws_dir.join("vendor/modules.txt")).unwrap_or_default());
    // A `go.work` that does not load is `go list`'s to report.
    let Ok(workspace) = guff_golist::load_workspace(dir, dir) else {
        return;
    };
    let used: std::collections::HashSet<&Path> = workspace.modules.iter().map(|m| m.dir.as_path()).collect();
    let replaced: std::collections::BTreeSet<PathBuf> = workspace
        .modules
        .iter()
        .map(|m| (&m.dir, &m.mod_file.replaces))
        .chain([(&workspace.root, &workspace.replaces)])
        .flat_map(|(dir, replaces)| replaces.iter().map(move |r| (dir, r)))
        .filter(|(_, r)| r.new_version.is_empty())
        // The lister leaves quotes to `go list`, whose answers are kept by
        // this key too.
        .map(|(dir, r)| guff_build::join_clean(dir, Path::new(r.new_path.trim_matches(['"', '`']))))
        .filter(|dir| !used.contains(dir.as_path()))
        .collect();
    for dir in replaced {
        h.update(format!("replace={}\n", dir.display()).as_bytes());
        h.update(std::fs::read(dir.join("go.mod")).unwrap_or_default());
        h.update(b"\n");
    }
}

/// Fold the workspace file `GOWORK` names into a cache key.
pub(crate) fn hash_named_workspace(h: &mut impl Digest, gowork: &str) {
    if Path::new(gowork).is_absolute() {
        hash_workspace_file(h, Path::new(gowork));
    }
}

/// A `go.work` by any name, its checksums, and the `go.mod` and `go.sum` of
/// every directory it uses.
///
/// Whatever it names that is a module counts, `use`d or not: also where the
/// lister leaves the file to `go list`, for a quote say, whose answer is kept.
fn hash_workspace_file(h: &mut impl Digest, file: &Path) {
    let mut add = |path: &Path| {
        let bytes = std::fs::read(path).unwrap_or_default();
        h.update(format!("{} {}\n", path.display(), bytes.len()).as_bytes());
        h.update(&bytes);
    };
    add(file);
    let mut sums = file.as_os_str().to_owned();
    sums.push(".sum");
    add(Path::new(&sums));
    let text = std::fs::read(file).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let Some(root) = file.parent() else {
        return;
    };
    let words = text.lines().flat_map(|line| {
        // A quoted path may have a space in it.
        let quoted = line.split(['"', '`']).skip(1).step_by(2);
        quoted.chain(line.split(|c: char| c.is_whitespace() || c == '(' || c == ')'))
    });
    let dirs: std::collections::BTreeSet<PathBuf> = words
        .filter(|word| !word.is_empty())
        .map(|word| guff_build::join_clean(root, Path::new(word)))
        .filter(|dir| dir.join("go.mod").is_file())
        .collect();
    for dir in dirs {
        add(&dir.join("go.mod"));
        add(&dir.join("go.sum"));
    }
}

/// The `ignore` directives a walk goes by: those of the module it starts in,
/// which in a workspace need not be the working directory's.
///
/// What the listing does not walk need not be in the key, and `ignore` is how
/// a module keeps `go` out of a large `node_modules`. An ignored package that
/// is imported all the same is checked by [`validate_local`].
pub(crate) struct WalkIgnores {
    module_root: PathBuf,
    patterns: guff_build::IgnorePatterns,
}

impl WalkIgnores {
    pub(crate) fn of(walk_root: &Path) -> Option<Self> {
        let module_root = guff_build::find_module_root(walk_root)?;
        let patterns = guff_build::parse_mod_file(&module_root.join("go.mod")).ok()?.ignores;
        Some(Self { module_root, patterns })
    }

    pub(crate) fn skips(&self, dir: &Path) -> bool {
        dir.strip_prefix(&self.module_root).is_ok_and(|rel| self.patterns.should_ignore(rel))
    }
}

/// Returns the directories the names are in, but for those below a `_x`, where
/// `...` finds nothing.
fn hash_go_file_names(
    h: &mut impl Digest,
    base: &Path,
    module_root: Option<&Path>,
    patterns: &[String],
    module_path: Option<&str>,
) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for pat in patterns {
        collect_go_names(base, module_root, pat, module_path, &mut files);
    }
    files.sort();
    files.dedup();
    h.update(format!("go_files={}\n", files.len()).as_bytes());
    for f in &files {
        h.update(f.as_bytes());
        h.update(b"\n");
    }
    let listed = |dir: &&str| Path::new(dir).is_absolute() || !dir.split('/').any(|c| c.starts_with('_'));
    parent_dirs(&files).filter(listed).map(|d| module_root.unwrap_or(base).join(d)).collect()
}

/// The distinct directories of sorted, `/`-separated file names.
pub(crate) fn parent_dirs(files: &[String]) -> impl Iterator<Item = &str> {
    let dirs: std::collections::BTreeSet<&str> =
        files.iter().map(|f| f.rsplit_once('/').map_or("", |(dir, _)| dir)).collect();
    dirs.into_iter()
}

fn collect_go_names(
    base: &Path,
    module_root: Option<&Path>,
    pattern: &str,
    module_path: Option<&str>,
    out: &mut Vec<String>,
) {
    let walk_root = match pattern {
        "." | "" | "./..." => base.to_path_buf(),
        "..." => module_root.unwrap_or(base).to_path_buf(),
        p if p.ends_with("/...") => {
            let prefix = p.trim_end_matches("/...");
            resolve_pattern_dir(base, module_root, module_path, prefix)
                .unwrap_or_else(|| base.join(prefix.trim_start_matches("./")))
        }
        p => resolve_pattern_dir(base, module_root, module_path, p)
            .unwrap_or_else(|| base.join(p.trim_start_matches("./"))),
    };
    let recursive = pattern == "./..."
        || pattern == "..."
        || pattern.ends_with("/...");
    let ignores = if recursive { WalkIgnores::of(&walk_root) } else { None };
    walk_go_names(&walk_root, module_root.unwrap_or(base), recursive, ignores.as_ref(), out);
}

fn resolve_pattern_dir(
    base: &Path,
    module_root: Option<&Path>,
    module_path: Option<&str>,
    pattern: &str,
) -> Option<PathBuf> {
    if pattern == "." || pattern.is_empty() {
        return Some(base.to_path_buf());
    }
    let p = Path::new(pattern);
    if pattern.starts_with('.') || p.is_absolute() {
        // Clean, as the lister has it: `sub/../keep` is not under `sub`.
        return Some(guff_build::clean_path(&base.join(p)));
    }
    let (root, mpath) = (module_root?, module_path?);
    if pattern == mpath || pattern.starts_with(&format!("{mpath}/")) {
        let rel = pattern.trim_start_matches(mpath).trim_start_matches('/');
        return Some(if rel.is_empty() {
            root.to_path_buf()
        } else {
            root.join(rel)
        });
    }
    None
}

fn walk_go_names(
    dir: &Path,
    module_root: &Path,
    recursive: bool,
    ignores: Option<&WalkIgnores>,
    out: &mut Vec<String>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        // The entry's own type, without a `stat` (PERF V9-64). A symlinked
        // directory is not followed, as `go list` does not: the workspaces of
        // pnpm and yarn link the packages under `node_modules` to each other.
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        if is_dir {
            if !recursive {
                continue;
            }
            if matches!(
                name.as_ref(),
                "vendor" | "testdata"
            ) || name.starts_with('.')
            {
                continue;
            }
            subdirs.push(path);
        } else if name.ends_with(".go") {
            let rel = path
                .strip_prefix(module_root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push(rel);
        }
    }
    // The walk is on the warm run's critical path (the listing waits for this
    // key), and nearly all of it is `opendir`/`getdirentries` latency, so the
    // subdirectories are walked in parallel (PERF V9-86). The caller sorts
    // the names, so the order they arrive in does not matter.
    let walk_sub = |path: PathBuf| -> Vec<String> {
        let mut names = Vec::new();
        if path != module_root && path.join("go.mod").is_file() {
            return names;
        }
        if ignores.is_some_and(|i| i.skips(&path)) {
            return names;
        }
        walk_go_names(&path, module_root, true, ignores, &mut names);
        names
    };
    match subdirs.len() {
        0 => {}
        1 => out.extend(walk_sub(subdirs.pop().expect("one subdirectory"))),
        _ => {
            use rayon::prelude::*;
            let nested: Vec<Vec<String>> = subdirs.into_par_iter().map(walk_sub).collect();
            out.extend(nested.into_iter().flatten());
        }
    }
}

/// Digit alphabet of the `deps` strings: no character JSON escapes, so the
/// string is scanned without unescaping.
const DEP_DIGITS: &[u8; 64] =
    b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz-_";

/// Fewest base-64 digits that write every index below `names` (at least one).
fn dep_width(names: usize) -> u8 {
    let mut width = 1u8;
    let mut cap = 64usize;
    while cap < names {
        width += 1;
        cap = cap.saturating_mul(64);
    }
    width
}

/// Writes each index as `width` base-64 digits, most significant first.
fn encode_deps(indices: &[u32], width: u8) -> String {
    let mut out = Vec::with_capacity(indices.len() * width as usize);
    for &i in indices {
        for shift in (0..width as u32).rev() {
            out.push(DEP_DIGITS[((i as u64 >> (6 * shift)) & 63) as usize]);
        }
    }
    String::from_utf8(out).expect("DEP_DIGITS is ASCII")
}

/// Inverse of [`encode_deps`], resolving each index in `dep_names`. `None`
/// when the string is not whole digits of `width` or names an index outside
/// the table: such a file is not ours to trust.
fn decode_deps(s: &str, width: u8, dep_names: &[Arc<str>]) -> Option<Vec<Arc<str>>> {
    let mut out = Vec::with_capacity(s.len() / (width.max(1) as usize));
    decode_indices(s, width, dep_names.len(), |i| out.push(dep_names[i].clone()))?;
    Some(out)
}

/// Calls `f` with each index of an [`encode_deps`] string, in order. `None`
/// (possibly after some calls) when the string is not whole digits of
/// `width` or an index is not below `len`.
fn decode_indices(s: &str, width: u8, len: usize, mut f: impl FnMut(usize)) -> Option<()> {
    const INVALID: u8 = 0xff;
    const TABLE: [u8; 256] = {
        let mut t = [INVALID; 256];
        let mut i = 0;
        while i < 64 {
            t[DEP_DIGITS[i] as usize] = i as u8;
            i += 1;
        }
        t
    };
    let width = width as usize;
    let bytes = s.as_bytes();
    if width == 0 || bytes.len() % width != 0 {
        return None;
    }
    for chunk in bytes.chunks_exact(width) {
        let mut i = 0usize;
        for &b in chunk {
            let d = TABLE[b as usize];
            if d == INVALID {
                return None;
            }
            i = i.checked_mul(64)? | d as usize;
        }
        if i >= len {
            return None;
        }
        f(i);
    }
    Some(())
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl CachedGraph {
    fn from_driver_response(response: &DriverResponse) -> Self {
        let mut dep_names: Vec<String> = Vec::new();
        let mut dep_index: HashMap<&str, u32> = HashMap::new();
        let mut intern = |d| -> u32 {
            *dep_index.entry(d).or_insert_with(|| {
                dep_names.push(d.to_string());
                (dep_names.len() - 1) as u32
            })
        };
        let deps: Vec<Vec<u32>> = response
            .packages
            .iter()
            .map(|p| p.deps.iter().map(|d| intern(d)).collect())
            .collect();
        // (source path, resolved id) sorted by source path, per package.
        // Interned after sorting: `imports` is a `HashMap`, and the table's
        // order must not follow its iteration order.
        let imports: Vec<Vec<(&str, u32)>> = response
            .packages
            .iter()
            .map(|p| {
                let mut v: Vec<(&str, &str)> = p
                    .imports
                    .iter()
                    .map(|(src, pkg)| (src.as_str(), pkg.id.as_str()))
                    .collect();
                v.sort_by(|a, b| a.0.cmp(b.0));
                v.into_iter().map(|(src, id)| (src, intern(id))).collect()
            })
            .collect();
        let width = dep_width(dep_names.len());
        let packages = response
            .packages
            .iter()
            .zip(deps)
            .zip(imports)
            .map(|((p, deps), imports)| CachedPackage {
                id: p.id.clone(),
                name: p.name.clone(),
                pkg_path: p.pkg_path.clone(),
                dir: p.dir.clone(),
                go_files: p.go_files.clone(),
                compiled_go_files: (p.compiled_go_files != p.go_files)
                    .then(|| p.compiled_go_files.clone()),
                ignored_files: p.ignored_files.clone(),
                import_paths: imports
                    .iter()
                    .enumerate()
                    .filter(|(_, (src, id))| *src != dep_names[*id as usize])
                    .map(|(pos, (src, _))| (pos as u32, src.to_string()))
                    .collect(),
                imports: encode_deps(
                    &imports.iter().map(|&(_, id)| id).collect::<Vec<_>>(),
                    width,
                ),
                deps: encode_deps(&deps, width),
                module: p.module.as_ref().map(|m| CachedModule {
                    path: m.path.clone(),
                    version: m.version.clone(),
                    main: m.main,
                    indirect: m.indirect,
                    dir: m.dir.clone(),
                    go_mod: m.go_mod.clone(),
                    go_version: m.go_version.clone(),
                }),
                for_test: p.for_test.clone(),
                has_cgo: p.has_cgo,
                uses_swig: p.uses_swig,
                cgo_files: p.cgo_files.clone(),
                errors: p.errors.iter().map(|e| e.msg.clone()).collect(),
            })
            .collect();
        Self {
            version: NATIVE_LIST_CACHE_VERSION.to_string(),
            compiler: response.compiler.clone(),
            arch: response.arch.clone(),
            roots: response.roots.clone(),
            dep_names,
            dep_width: width,
            packages,
            local: Local::default(),
        }
    }

    fn into_driver_response(self, cfg: &Config) -> Option<DriverResponse> {
        let dep_names: Vec<Arc<str>> =
            self.dep_names.iter().map(|d| Arc::from(d.as_str())).collect();
        let width = self.dep_width;
        let mut stubs: Vec<Option<Arc<Package>>> = vec![None; dep_names.len()];
        let packages = self
            .packages
            .into_iter()
            .map(|p| p.into_package(&dep_names, width, &mut stubs).map(Arc::new))
            .collect::<Option<Vec<_>>>()?;
        let env = cfg.resolved_env();
        let arch = if self.arch.is_empty() {
            TypecheckEnv::from_env(&env, "gc").arch
        } else {
            self.arch
        };
        Some(DriverResponse {
            compiler: if self.compiler.is_empty() {
                "gc".into()
            } else {
                self.compiler
            },
            arch,
            roots: self.roots,
            packages,
            ..DriverResponse::default()
        })
    }
}

impl CachedPackage {
    /// `stubs[i]` is the import stub for `dep_names[i]`, made on first use
    /// and shared by every later importer.
    fn into_package(
        self,
        dep_names: &[Arc<str>],
        dep_width: u8,
        stubs: &mut [Option<Arc<Package>>],
    ) -> Option<Package> {
        let deps = decode_deps(&self.deps, dep_width, dep_names)?;
        let mut imports =
            HashMap::with_capacity(self.imports.len() / (dep_width.max(1) as usize));
        let mut paths = self.import_paths.into_iter().peekable();
        let mut pos = 0u32;
        decode_indices(&self.imports, dep_width, dep_names.len(), |i| {
            let src = match paths.next_if(|(p, _)| *p == pos) {
                Some((_, src)) => src,
                None => dep_names[i].to_string(),
            };
            let stub = stubs[i].get_or_insert_with(|| {
                Arc::new(Package {
                    id: dep_names[i].to_string(),
                    pkg_path: dep_names[i].to_string(),
                    ..Package::default()
                })
            });
            imports.insert(src, stub.clone());
            pos += 1;
        })?;
        // A source path for a position past the end, or out of order.
        if paths.next().is_some() {
            return None;
        }
        Some(Package {
            id: self.id,
            name: self.name,
            pkg_path: self.pkg_path,
            dir: self.dir,
            compiled_go_files: self
                .compiled_go_files
                .unwrap_or_else(|| self.go_files.clone()),
            go_files: self.go_files,
            ignored_files: self.ignored_files,
            imports,
            deps,
            module: self.module.map(|m| Module {
                path: m.path,
                version: m.version,
                replace: None,
                main: m.main,
                indirect: m.indirect,
                dir: m.dir,
                go_mod: m.go_mod,
                go_version: m.go_version,
                error: None,
            }),
            for_test: self.for_test,
            has_cgo: self.has_cgo,
            uses_swig: self.uses_swig,
            cgo_files: self.cgo_files,
            errors: self
                .errors
                .into_iter()
                .map(|msg| Error { pos: String::new(), msg, kind: ErrorKind::List })
                .collect(),
            ..Package::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkg(id: &str, go: &[&str], compiled: &[&str], deps: &[&str]) -> Package {
        let mut imports = HashMap::new();
        if let Some(first) = deps.first() {
            imports.insert(
                first.to_string(),
                Arc::new(Package {
                    id: first.to_string(),
                    pkg_path: first.to_string(),
                    ..Package::default()
                }),
            );
        }
        Package {
            id: id.into(),
            name: "p".into(),
            pkg_path: id.into(),
            dir: PathBuf::from("/m"),
            go_files: go.iter().map(PathBuf::from).collect(),
            compiled_go_files: compiled.iter().map(PathBuf::from).collect(),
            deps: deps.iter().map(|&d| d.into()).collect(),
            imports,
            ..Package::default()
        }
    }

    fn with_import(mut p: Package, src: &str, id: &str) -> Package {
        p.imports.insert(
            src.into(),
            Arc::new(Package {
                id: id.into(),
                pkg_path: id.into(),
                ..Package::default()
            }),
        );
        p
    }

    /// The cached graph (interned deps and imports, compiled files elided
    /// when equal) restores exactly what was stored: dep order and
    /// duplicates across packages, a cgo-style `compiled_go_files` that
    /// differs from `go_files`, and imports whose source path is not the id
    /// they resolve to — including one naming an id no package's `deps` has.
    #[test]
    fn graph_round_trips_through_interned_deps() {
        let a = pkg("m/a", &["/m/a/a.go"], &["/m/a/a.go"], &["fmt", "io", "m/b"]);
        let a = with_import(a, "io", "io");
        let a = with_import(a, "m/b", "m/b [m/a.test]");
        let a = with_import(a, "golang.org/x/net", "vendor/golang.org/x/net");
        let b = pkg("m/b", &["/m/b/b.go"], &["/cache/b.cgo1.go"], &["io", "fmt"]);
        let b = with_import(b, "fmt", "fmt");
        let response = DriverResponse {
            compiler: "gc".into(),
            arch: "arm64".into(),
            roots: vec!["m/a".into()],
            packages: vec![
                Arc::new(a),
                Arc::new(b),
                Arc::new(pkg("m/c", &[], &[], &[])),
            ],
            ..DriverResponse::default()
        };
        let cached = CachedGraph::from_driver_response(&response);
        assert_eq!(
            cached.dep_names,
            vec!["fmt", "io", "m/b", "vendor/golang.org/x/net", "m/b [m/a.test]"]
        );
        assert!(cached.packages[0].compiled_go_files.is_none());
        assert!(cached.packages[1].compiled_go_files.is_some());
        // Sorted by source path: fmt, golang.org/x/net, io, m/b.
        assert_eq!(cached.packages[0].imports, "0314");
        assert_eq!(
            cached.packages[0].import_paths,
            vec![(1, "golang.org/x/net".to_string()), (3, "m/b".to_string())]
        );
        assert_eq!(cached.packages[1].imports, "01");
        assert!(cached.packages[1].import_paths.is_empty());

        let bytes = serde_json::to_vec(&cached).unwrap();
        let back: CachedGraph = serde_json::from_slice(&bytes).unwrap();
        let back = back.into_driver_response(&Config::default()).unwrap();
        assert_eq!(back.roots, response.roots);
        assert_eq!(back.packages.len(), response.packages.len());
        for (got, want) in back.packages.iter().zip(&response.packages) {
            assert_eq!(got.id, want.id);
            assert_eq!(got.go_files, want.go_files);
            assert_eq!(got.compiled_go_files, want.compiled_go_files);
            assert_eq!(got.deps, want.deps);
            let mut gi: Vec<_> = got.imports.iter().map(|(k, v)| (k.clone(), v.id.clone())).collect();
            let mut wi: Vec<_> = want.imports.iter().map(|(k, v)| (k.clone(), v.id.clone())).collect();
            gi.sort();
            wi.sort();
            assert_eq!(gi, wi);
        }
        // One allocation per distinct id, shared by every package naming it
        // (V9-70): `fmt` of m/a and m/b is the same `Arc`.
        let fmt_a = &back.packages[0].deps[0];
        let fmt_b = &back.packages[1].deps[1];
        assert_eq!(&**fmt_a, "fmt");
        assert!(Arc::ptr_eq(fmt_a, fmt_b), "deps are not interned");
        // One import stub per id (V9-75), shared across importers.
        let fmt_a = &back.packages[0].imports["fmt"];
        let fmt_b = &back.packages[1].imports["fmt"];
        assert_eq!(fmt_a.id, "fmt");
        assert_eq!(fmt_a.pkg_path, "fmt");
        assert!(Arc::ptr_eq(fmt_a, fmt_b), "import stubs are not shared");
    }

    /// Every index of tables at and around the width boundaries survives the
    /// base-64 `deps` string (V9-74), in order and with repeats.
    #[test]
    fn deps_strings_round_trip_at_every_width() {
        assert_eq!(dep_width(0), 1);
        assert_eq!(dep_width(64), 1);
        assert_eq!(dep_width(65), 2);
        assert_eq!(dep_width(4096), 2);
        assert_eq!(dep_width(4097), 3);
        for names in [1usize, 2, 63, 64, 65, 1718, 4096, 4097, 300_000] {
            let table: Vec<Arc<str>> = (0..names).map(|i| Arc::from(i.to_string())).collect();
            let width = dep_width(names);
            let last = (names - 1) as u32;
            let indices = vec![last, 0, last / 2, 0, last];
            let s = encode_deps(&indices, width);
            assert_eq!(s.len(), indices.len() * width as usize);
            assert!(s.bytes().all(|b| DEP_DIGITS.contains(&b)));
            let back = decode_deps(&s, width, &table).unwrap();
            let want: Vec<&str> = indices.iter().map(|&i| &*table[i as usize]).collect();
            let got: Vec<&str> = back.iter().map(|d| &**d).collect();
            assert_eq!(got, want, "{names} names");
            assert_eq!(decode_deps("", width, &table), Some(vec![]));
        }
    }

    /// A `deps` string that is cut short, holds a foreign character, or names
    /// an id past the table fails the load instead of indexing out of bounds;
    /// so does a v9 file (integer arrays).
    #[test]
    fn malformed_deps_strings_are_rejected() {
        let table: Vec<Arc<str>> = (0..100).map(|i| Arc::from(i.to_string())).collect();
        assert!(decode_deps("01", 2, &table).is_some());
        assert!(decode_deps("012", 2, &table).is_none());
        assert!(decode_deps("0+", 2, &table).is_none());
        assert_eq!(&*decode_deps("1D", 2, &table).unwrap()[0], "77"); // 64 + 13
        assert!(decode_deps("1d", 2, &table).is_none()); // 64 + 39 = 103
        assert!(decode_deps("00", 0, &table).is_none());
        assert!(decode_deps("__________________", 18, &table).is_none());

        let response = DriverResponse {
            packages: vec![Arc::new(pkg("m/a", &[], &[], &["fmt"]))],
            ..DriverResponse::default()
        };
        let mut cached = CachedGraph::from_driver_response(&response);
        assert_eq!(cached.packages[0].deps, "0");
        cached.packages[0].deps = "1".into();
        assert!(cached.into_driver_response(&Config::default()).is_none());

        // An import past the table, and a source path for a position past
        // the imports or out of order.
        let response = DriverResponse {
            packages: vec![Arc::new(with_import(
                with_import(pkg("m/a", &[], &[], &["fmt"]), "x", "vendor/x"),
                "y",
                "vendor/y",
            ))],
            ..DriverResponse::default()
        };
        let good = CachedGraph::from_driver_response(&response);
        assert_eq!(good.packages[0].imports, "012");
        assert_eq!(good.packages[0].import_paths.len(), 2);
        let bytes = serde_json::to_vec(&good).unwrap();
        let load = |edit: &dyn Fn(&mut CachedPackage)| {
            let mut g: CachedGraph = serde_json::from_slice(&bytes).unwrap();
            edit(&mut g.packages[0]);
            g.into_driver_response(&Config::default())
        };
        assert!(load(&|_| {}).is_some());
        assert!(load(&|p| p.imports = "3".into()).is_none());
        assert!(load(&|p| p.import_paths[1].0 = 3).is_none());
        assert!(load(&|p| p.import_paths.reverse()).is_none());

        let v10 = br#"{"version":"native-list-v10","compiler":"gc","arch":"arm64","roots":[],"dep_names":["fmt"],"dep_width":1,"packages":[{"id":"m/a","name":"a","pkg_path":"m/a","dir":"/m","go_files":[],"compiled_go_files":null,"ignored_files":[],"imports":[["fmt","fmt"]],"deps":"0","module":null,"for_test":""}]}"#;
        assert!(serde_json::from_slice::<CachedGraph>(v10).is_err());

        let v9 = br#"{"version":"native-list-v9","compiler":"gc","arch":"arm64","roots":[],"dep_names":["fmt"],"packages":[{"id":"m/a","name":"a","pkg_path":"m/a","dir":"/m","go_files":[],"compiled_go_files":null,"ignored_files":[],"imports":[],"deps":[0],"module":null,"for_test":""}]}"#;
        assert!(serde_json::from_slice::<CachedGraph>(v9).is_err());
    }
}

