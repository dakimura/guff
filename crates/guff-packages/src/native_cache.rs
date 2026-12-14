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

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::Config;
use crate::package::{DriverResponse, Module, Package};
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
const NATIVE_LIST_CACHE_VERSION: &str = "native-list-v10";

#[derive(Debug, Serialize, Deserialize)]
struct CachedGraph {
    version: String,
    compiler: String,
    arch: String,
    roots: Vec<String>,
    /// Every distinct id any package's `deps` names; `CachedPackage::deps`
    /// indexes into it.
    dep_names: Vec<String>,
    /// Digits per index in every `CachedPackage::deps` string.
    dep_width: u8,
    packages: Vec<CachedPackage>,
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
    /// (source import path, resolved package id)
    imports: Vec<(String, String)>,
    /// Indices into [`CachedGraph::dep_names`], in `Package::deps` order,
    /// written by [`encode_deps`] with [`CachedGraph::dep_width`] digits each.
    deps: String,
    module: Option<CachedModule>,
    for_test: String,
    #[serde(default)]
    has_cgo: bool,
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

pub(crate) fn try_load(cfg: &Config, patterns: &[String]) -> Option<DriverResponse> {
    if !peek_allowed() {
        return None;
    }
    // Avoid the `.go` filename walk when there is nothing to peek (same as
    // golist `try_peek_golist_cache`).
    let dir = guff_cache_dir()?;
    if !dir.join("native_list").is_dir() {
        return None;
    }
    let key = cache_key(cfg, patterns);
    let path = cache_path(&key)?;
    let bytes = std::fs::read(&path).ok()?;
    let cached: CachedGraph = serde_json::from_slice(&bytes).ok()?;
    if cached.version != NATIVE_LIST_CACHE_VERSION {
        return None;
    }
    // Invalidation is the cache key (go.mod / .go name set / env). No per-file
    // existence walk — that would dominate the warm hit path.
    cached.into_driver_response(cfg)
}

pub(crate) fn store(cfg: &Config, patterns: &[String], response: &DriverResponse) {
    if !cache_enabled(cfg) {
        return;
    }
    let key = cache_key(cfg, patterns);
    let Some(path) = cache_path(&key) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let cached = CachedGraph::from_driver_response(response);
    if let Ok(bytes) = serde_json::to_vec(&cached) {
        let _ = std::fs::write(path, bytes);
    }
}

fn cache_key(cfg: &Config, patterns: &[String]) -> String {
    let mut h = Sha256::new();
    h.update(NATIVE_LIST_CACHE_VERSION.as_bytes());
    h.update(b"\n");
    h.update(format!("dir={}\n", cfg.dir.display()).as_bytes());
    h.update(format!("tests={}\n", cfg.tests).as_bytes());
    h.update(format!("mode={:?}\n", cfg.effective_mode()).as_bytes());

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
        // Vendor mode changes resolution without touching go.mod contents.
        let modules_txt = mod_dir.join("vendor").join("modules.txt");
        match std::fs::read(&modules_txt) {
            Ok(bytes) => {
                h.update(b"file=vendor/modules.txt\n");
                h.update(&bytes);
                h.update(b"\n");
            }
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
    hash_go_file_names(&mut h, &base, mod_dir.as_deref(), &pats, module_path.as_deref());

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
    }

    // The toolchain the native lister builds file sets for.
    crate::golist::hash_toolchain(&mut h);

    hex_encode(&h.finalize())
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

fn hash_go_file_names(
    h: &mut impl Digest,
    base: &Path,
    module_root: Option<&Path>,
    patterns: &[String],
    module_path: Option<&str>,
) {
    let mut files = Vec::new();
    for pat in patterns {
        collect_go_names(base, module_root, pat, module_path, &mut files);
    }
    files.sort();
    files.dedup();
    h.update(format!("go_files={}\n", files.len()).as_bytes());
    for f in files {
        h.update(f.as_bytes());
        h.update(b"\n");
    }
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
    walk_go_names(&walk_root, module_root.unwrap_or(base), recursive, out);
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
        return Some(if p.is_absolute() {
            p.to_path_buf()
        } else {
            base.join(p)
        });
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

fn walk_go_names(dir: &Path, module_root: &Path, recursive: bool, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        // `read_dir` already knows the entry's type; only a symlink needs the
        // `stat` that `Path::is_dir` does (it follows the link, and so must
        // this walk to keep the key unchanged). Saves one syscall per entry on
        // every warm run (PERF V9-64).
        let is_dir = match entry.file_type() {
            Ok(ft) if !ft.is_symlink() => ft.is_dir(),
            _ => path.is_dir(),
        };
        if is_dir {
            if !recursive {
                continue;
            }
            if matches!(
                name.as_ref(),
                "vendor" | "testdata" | "node_modules"
            ) || name.starts_with('.')
            {
                continue;
            }
            if path != module_root && path.join("go.mod").is_file() {
                continue;
            }
            walk_go_names(&path, module_root, true, out);
        } else if name.ends_with(".go") {
            let rel = path
                .strip_prefix(module_root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push(rel);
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
    let mut out = Vec::with_capacity(bytes.len() / width);
    for chunk in bytes.chunks_exact(width) {
        let mut i = 0usize;
        for &b in chunk {
            let d = TABLE[b as usize];
            if d == INVALID {
                return None;
            }
            i = i.checked_mul(64)? | d as usize;
        }
        out.push(dep_names.get(i)?.clone());
    }
    Some(out)
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl CachedGraph {
    fn from_driver_response(response: &DriverResponse) -> Self {
        let mut dep_names: Vec<String> = Vec::new();
        let mut dep_index: HashMap<&str, u32> = HashMap::new();
        let deps: Vec<Vec<u32>> = response
            .packages
            .iter()
            .map(|p| {
                p.deps
                    .iter()
                    .map(|d| {
                        *dep_index.entry(d).or_insert_with(|| {
                            dep_names.push(d.to_string());
                            (dep_names.len() - 1) as u32
                        })
                    })
                    .collect()
            })
            .collect();
        let width = dep_width(dep_names.len());
        Self {
            version: NATIVE_LIST_CACHE_VERSION.to_string(),
            compiler: response.compiler.clone(),
            arch: response.arch.clone(),
            roots: response.roots.clone(),
            dep_names,
            dep_width: width,
            packages: response
                .packages
                .iter()
                .zip(deps)
                .map(|(p, deps)| CachedPackage {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    pkg_path: p.pkg_path.clone(),
                    dir: p.dir.clone(),
                    go_files: p.go_files.clone(),
                    compiled_go_files: (p.compiled_go_files != p.go_files)
                        .then(|| p.compiled_go_files.clone()),
                    ignored_files: p.ignored_files.clone(),
                    imports: {
                        let mut v: Vec<_> = p
                            .imports
                            .iter()
                            .map(|(src, pkg)| (src.clone(), pkg.id.clone()))
                            .collect();
                        v.sort_by(|a, b| a.0.cmp(&b.0));
                        v
                    },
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
                })
                .collect(),
        }
    }

    fn into_driver_response(self, cfg: &Config) -> Option<DriverResponse> {
        let dep_names: Vec<Arc<str>> =
            self.dep_names.iter().map(|d| Arc::from(d.as_str())).collect();
        let width = self.dep_width;
        let packages = self
            .packages
            .into_iter()
            .map(|p| p.into_package(&dep_names, width).map(Arc::new))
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
    fn into_package(self, dep_names: &[Arc<str>], dep_width: u8) -> Option<Package> {
        let deps = decode_deps(&self.deps, dep_width, dep_names)?;
        let mut imports = HashMap::new();
        for (src, id) in &self.imports {
            imports.insert(
                src.clone(),
                Arc::new(Package {
                    id: id.clone(),
                    pkg_path: id.clone(),
                    ..Package::default()
                }),
            );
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

    /// The v9 file (interned deps, compiled files elided when equal) restores
    /// exactly what was stored: dep order and duplicates across packages, and
    /// a cgo-style `compiled_go_files` that differs from `go_files`.
    #[test]
    fn graph_round_trips_through_interned_deps() {
        let response = DriverResponse {
            compiler: "gc".into(),
            arch: "arm64".into(),
            roots: vec!["m/a".into()],
            packages: vec![
                Arc::new(pkg("m/a", &["/m/a/a.go"], &["/m/a/a.go"], &["fmt", "io", "m/b"])),
                Arc::new(pkg("m/b", &["/m/b/b.go"], &["/cache/b.cgo1.go"], &["io", "fmt"])),
                Arc::new(pkg("m/c", &[], &[], &[])),
            ],
            ..DriverResponse::default()
        };
        let cached = CachedGraph::from_driver_response(&response);
        assert_eq!(cached.dep_names, vec!["fmt", "io", "m/b"]);
        assert!(cached.packages[0].compiled_go_files.is_none());
        assert!(cached.packages[1].compiled_go_files.is_some());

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

        let v9 = br#"{"version":"native-list-v9","compiler":"gc","arch":"arm64","roots":[],"dep_names":["fmt"],"packages":[{"id":"m/a","name":"a","pkg_path":"m/a","dir":"/m","go_files":[],"compiled_go_files":null,"ignored_files":[],"imports":[],"deps":[0],"module":null,"for_test":""}]}"#;
        assert!(serde_json::from_slice::<CachedGraph>(v9).is_err());
    }
}
