//! Permanent per-module metadata cache for immutable modules (C-3c §④).
//!
//! GOMODCACHE packages are content-addressed (`module@version`) and GOROOT
//! packages are fixed per toolchain — once scanned for a given GOOS/GOARCH /
//! build-tags fingerprint they never need to be re-read. The main module is
//! never cached here (it changes).
//!
//! Phase 3 stores **one blob per `module@version`** (or stdlib VERSION), not
//! one JSON per package. Warm hits then pay ~N modules of syscalls instead of
//! ~N packages (~1489 → ~250 on prometheus).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use guff_build::{Context, EmbedPattern, Package as BuildPackage};

// v3 adds the `//go:embed` pattern lists. A blob written by v2 has no
// patterns at all, and a package whose patterns are missing resolves to no
// files and no error — which is exactly the silence this cache was hiding.
//
// v4 keys blobs on the whole file-selection context (`ToolTags`, cgo,
// compiler), not just GOOS/GOARCH/user tags. A v3 GOROOT blob written before
// the goexperiment baseline followed the toolchain release kept answering
// `encoding/json` with its v1 files under go1.27 (whose baseline turns
// `goexperiment.jsonv2` on): `GUFF_NATIVE_LIST=verify` showed 18 differences
// on a two-file module until the cache directory was replaced. Bumping the
// version retires those blobs; the wider key stops the next baseline change
// (or a user's `GOEXPERIMENT` / `CGO_ENABLED`) from doing the same.
//
// v6 keys a module blob on its directory: `replace m => fork v1.0.0` and `m
// v1.0.0` itself shared one, and so did every repository's vendored copy.
//
// v7 leaves out a package with C sources and no cgo: it has an error, which a
// v6 blob does not tell.
//
// v8: a v7 blob has the files whose `//go:build` line below a block comment
// went unread, whatever it says.
//
// v9: the same for a constraint after a byte order mark, and for an indented
// `+build` line.
const MODMETA_VERSION: &str = "modmeta-v9";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedPkgMeta {
    pub name: String,
    pub go_files: Vec<String>,
    pub cgo_files: Vec<String>,
    pub ignored_go_files: Vec<String>,
    pub test_go_files: Vec<String>,
    pub xtest_go_files: Vec<String>,
    pub imports: Vec<String>,
    pub test_imports: Vec<String>,
    pub xtest_imports: Vec<String>,
    #[serde(default)]
    pub embed_patterns: Vec<CachedEmbed>,
    #[serde(default)]
    pub test_embed_patterns: Vec<CachedEmbed>,
    #[serde(default)]
    pub xtest_embed_patterns: Vec<CachedEmbed>,
}

/// [`EmbedPattern`] as stored in a module blob.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedEmbed {
    pub pattern: String,
    pub file: String,
    pub line: usize,
    pub column: usize,
}

impl CachedEmbed {
    fn from_pattern(p: &EmbedPattern) -> Self {
        Self {
            pattern: p.pattern.clone(),
            file: p.file.clone(),
            line: p.line,
            column: p.column,
        }
    }

    fn to_pattern(&self) -> EmbedPattern {
        EmbedPattern {
            pattern: self.pattern.clone(),
            file: self.file.clone(),
            line: self.line,
            column: self.column,
        }
    }
}

impl CachedPkgMeta {
    pub fn from_build(pkg: &BuildPackage) -> Self {
        Self {
            name: pkg.name.clone(),
            go_files: pkg.go_files.clone(),
            cgo_files: pkg.cgo_files.clone(),
            ignored_go_files: pkg.ignored_go_files.clone(),
            test_go_files: pkg.test_go_files.clone(),
            xtest_go_files: pkg.xtest_go_files.clone(),
            imports: pkg.imports.clone(),
            test_imports: pkg.test_imports.clone(),
            xtest_imports: pkg.xtest_imports.clone(),
            embed_patterns: pkg.embed_patterns.iter().map(CachedEmbed::from_pattern).collect(),
            test_embed_patterns: pkg
                .test_embed_patterns
                .iter()
                .map(CachedEmbed::from_pattern)
                .collect(),
            xtest_embed_patterns: pkg
                .xtest_embed_patterns
                .iter()
                .map(CachedEmbed::from_pattern)
                .collect(),
        }
    }

    pub fn apply_to(&self, pkg: &mut BuildPackage) {
        pkg.name = self.name.clone();
        pkg.go_files = self.go_files.clone();
        pkg.cgo_files = self.cgo_files.clone();
        pkg.ignored_go_files = self.ignored_go_files.clone();
        pkg.test_go_files = self.test_go_files.clone();
        pkg.xtest_go_files = self.xtest_go_files.clone();
        pkg.imports = self.imports.clone();
        pkg.test_imports = self.test_imports.clone();
        pkg.xtest_imports = self.xtest_imports.clone();
        pkg.embed_patterns = self.embed_patterns.iter().map(CachedEmbed::to_pattern).collect();
        pkg.test_embed_patterns = self
            .test_embed_patterns
            .iter()
            .map(CachedEmbed::to_pattern)
            .collect();
        pkg.xtest_embed_patterns = self
            .xtest_embed_patterns
            .iter()
            .map(CachedEmbed::to_pattern)
            .collect();
    }
}

/// Cache key material for a **module** blob (all packages share one file).
pub struct ModMetaKey<'a> {
    pub module_path: &'a str,
    pub module_version: &'a str,
    /// Where the module was extracted to, which is not `path@version` for one
    /// with a `replace`. Empty for a package of `vendor/`.
    pub module_dir: &'a Path,
    pub pkg_path: &'a str,
    pub goos: &'a str,
    pub goarch: &'a str,
    pub build_tags: &'a [String],
    /// `goexperiment.*` tags: which files a GOROOT package is built from
    /// changes with the toolchain's baseline and with `GOEXPERIMENT`.
    pub tool_tags: &'a [String],
    pub cgo_enabled: bool,
    pub compiler: &'a str,
    /// `true` for GOROOT packages (the blob is per toolchain, not per module).
    pub standard: bool,
    /// `GOROOT/VERSION`, in every key: it decides the release tags.
    pub goroot_version: &'a str,
}

#[derive(Debug, Serialize, Deserialize)]
struct ModuleBlob {
    version: String,
    /// import path → package metadata
    packages: HashMap<String, CachedPkgMeta>,
}

struct BlobState {
    packages: HashMap<String, CachedPkgMeta>,
    dirty: bool,
    path: PathBuf,
}

/// Session-scoped modmeta cache: load each module blob once, flush dirty blobs
/// at the end of a list walk.
pub struct ModMetaSession {
    blobs: Mutex<HashMap<String, BlobState>>,
}

impl ModMetaSession {
    pub fn new() -> Self {
        Self {
            blobs: Mutex::new(HashMap::new()),
        }
    }

    /// Import a package directory, using the module-level modmeta cache for
    /// immutable modules.
    ///
    /// `include_tests` controls whether `*_test.go` headers are opened. Only
    /// pattern roots need them (`list` passes `cfg.tests && is_root`); deps and
    /// cached GOMODCACHE/GOROOT packages never do.
    pub fn import_dir(
        &self,
        ctxt: &Context,
        dir: &Path,
        key: &ModMetaKey<'_>,
        include_tests: bool,
    ) -> Result<BuildPackage, guff_build::BuildError> {
        // A `vendor/` is the repository's own to edit, whatever version its
        // `modules.txt` names.
        let fixed = !key.module_version.is_empty() && !key.module_dir.as_os_str().is_empty();
        if !cache_enabled() || !(key.standard || fixed) {
            return ctxt.scan_dir(dir, include_tests);
        }

        if let Some(meta) = self.lookup(key) {
            let mut pkg = BuildPackage {
                dir: dir.to_path_buf(),
                import_path: key.pkg_path.to_string(),
                goroot: key.standard,
                ..BuildPackage::default()
            };
            meta.apply_to(&mut pkg);
            return Ok(pkg);
        }

        // Immutable modules are never list roots, so tests are never needed.
        // Always scan without tests so the cached blob stays lean and matches
        // what dep walks ask for.
        let pkg = ctxt.scan_dir(dir, false)?;
        // The entry has no room for what is wrong with a package.
        if pkg.invalid_go_files.is_empty() && (key.standard || pkg.misplaced_sources.is_none()) {
            self.insert(key, CachedPkgMeta::from_build(&pkg));
        }
        Ok(pkg)
    }

    fn lookup(&self, key: &ModMetaKey<'_>) -> Option<CachedPkgMeta> {
        let hash = module_key_hash(key);
        let guard = self.blobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(state) = guard.get(&hash) {
            return state.packages.get(key.pkg_path).cloned();
        }
        drop(guard);

        let path = cache_path_for_hash(&hash)?;
        let loaded = load_blob(&path);
        let mut guard = self.blobs.lock().unwrap_or_else(|e| e.into_inner());
        // Another thread may have loaded while we read disk.
        if let Some(state) = guard.get(&hash) {
            return state.packages.get(key.pkg_path).cloned();
        }
        let packages = loaded.unwrap_or_default();
        let hit = packages.get(key.pkg_path).cloned();
        guard.insert(
            hash,
            BlobState {
                packages,
                dirty: false,
                path,
            },
        );
        hit
    }

    fn insert(&self, key: &ModMetaKey<'_>, meta: CachedPkgMeta) {
        let Some(path) = cache_path(key) else {
            return;
        };
        let hash = module_key_hash(key);
        let mut guard = self.blobs.lock().unwrap_or_else(|e| e.into_inner());
        let state = guard.entry(hash).or_insert_with(|| BlobState {
            packages: HashMap::new(),
            dirty: false,
            path,
        });
        state.packages.insert(key.pkg_path.to_string(), meta);
        state.dirty = true;
    }

    /// Persist any module blobs that gained new packages during this session.
    pub fn flush(&self) {
        if !cache_enabled() {
            return;
        }
        let mut guard = self.blobs.lock().unwrap_or_else(|e| e.into_inner());
        for state in guard.values_mut() {
            if !state.dirty {
                continue;
            }
            if let Some(parent) = state.path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let blob = ModuleBlob {
                version: MODMETA_VERSION.to_string(),
                packages: state.packages.clone(),
            };
            if let Ok(bytes) = serde_json::to_vec(&blob) {
                let _ = std::fs::write(&state.path, bytes);
                state.dirty = false;
            }
        }
    }
}

impl Default for ModMetaSession {
    fn default() -> Self {
        Self::new()
    }
}

fn cache_enabled() -> bool {
    for key in ["GUFF_CACHE", "GOLANGCI_LINT_CACHE"] {
        if let Ok(v) = std::env::var(key) {
            if v == "off" {
                return false;
            }
        }
    }
    true
}

fn cache_root() -> Option<PathBuf> {
    for key in ["GUFF_CACHE", "GOLANGCI_LINT_CACHE"] {
        if let Ok(v) = std::env::var(key) {
            if v.is_empty() || v == "off" {
                continue;
            }
            let p = PathBuf::from(&v);
            if p.is_absolute() {
                return Some(p.join("modmeta"));
            }
        }
    }
    if let Ok(xdg) = std::env::var("XDG_CACHE_HOME") {
        if !xdg.is_empty() {
            return Some(PathBuf::from(xdg).join("guff").join("modmeta"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        return std::env::var_os("HOME").map(|h| {
            PathBuf::from(h)
                .join("Library/Caches/guff/modmeta")
        });
    }
    #[cfg(target_os = "windows")]
    {
        return std::env::var_os("LOCALAPPDATA")
            .map(|h| PathBuf::from(h).join("guff").join("modmeta"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join(".cache/guff/modmeta"));
    }
    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

fn module_key_hash(key: &ModMetaKey<'_>) -> String {
    let mut h = Sha256::new();
    h.update(MODMETA_VERSION.as_bytes());
    h.update(b"\n");
    if key.standard {
        h.update(b"stdlib\n");
    } else {
        h.update(key.module_path.as_bytes());
        h.update(b"@");
        h.update(key.module_version.as_bytes());
        h.update(b"\n");
        h.update(key.module_dir.to_string_lossy().as_bytes());
        h.update(b"\n");
    }
    // The toolchain identity for module blobs too: release tags (`go1.N`)
    // follow it, so a `//go:build go1.28` file in a GOMODCACHE module joins
    // the package when the toolchain moves to go1.28 — a key without it kept
    // serving the go1.27 file set whenever the goexperiment baseline happened
    // not to change between the two releases.
    h.update(key.goroot_version.as_bytes());
    h.update(b"\n");
    h.update(key.goos.as_bytes());
    h.update(b"/");
    h.update(key.goarch.as_bytes());
    h.update(b"\n");
    let mut tags = key.build_tags.to_vec();
    tags.sort();
    for t in tags {
        h.update(t.as_bytes());
        h.update(b",");
    }
    h.update(b"\ntool:");
    let mut tool = key.tool_tags.to_vec();
    tool.sort();
    for t in tool {
        h.update(t.as_bytes());
        h.update(b",");
    }
    h.update(b"\ncgo:");
    h.update(if key.cgo_enabled { b"1" } else { b"0" });
    h.update(b"\ncompiler:");
    h.update(key.compiler.as_bytes());
    hex_encode(&h.finalize())
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn cache_path(key: &ModMetaKey<'_>) -> Option<PathBuf> {
    cache_path_for_hash(&module_key_hash(key))
}

fn cache_path_for_hash(hash: &str) -> Option<PathBuf> {
    let root = cache_root()?;
    let prefix = hash.get(..2).unwrap_or("00");
    Some(root.join(prefix).join(format!("{hash}.json")))
}

fn load_blob(path: &Path) -> Option<HashMap<String, CachedPkgMeta>> {
    let bytes = std::fs::read(path).ok()?;
    let blob: ModuleBlob = serde_json::from_slice(&bytes).ok()?;
    if blob.version != MODMETA_VERSION {
        return None;
    }
    Some(blob.packages)
}

/// Read GOROOT/VERSION (or fallback string) for stdlib cache keys.
pub fn goroot_version(goroot: &Path) -> String {
    let path = goroot.join("VERSION");
    std::fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "unknown".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key<'a>(tool: &'a [String], cgo: bool, compiler: &'a str) -> ModMetaKey<'a> {
        ModMetaKey {
            module_path: "std",
            module_version: "",
            module_dir: Path::new(""),
            pkg_path: "encoding/json",
            goos: "linux",
            goarch: "amd64",
            build_tags: &[],
            tool_tags: tool,
            cgo_enabled: cgo,
            compiler,
            standard: true,
            goroot_version: "go1.27.1",
        }
    }

    /// Every input that changes which files `go/build` picks must change the
    /// blob: a GOROOT blob keyed only on GOOS/GOARCH/user tags served the
    /// go1.26 `encoding/json` file set after the go1.27 baseline turned
    /// `goexperiment.jsonv2` on.
    #[test]
    fn key_covers_the_file_selection_context() {
        let v1 = vec!["goexperiment.greenteagc".to_string()];
        let v2 = vec![
            "goexperiment.greenteagc".to_string(),
            "goexperiment.jsonv2".to_string(),
        ];
        let base = module_key_hash(&key(&v1, true, "gc"));
        let mut other_release = key(&v1, true, "gc");
        other_release.standard = false;
        other_release.module_path = "example.com/lib";
        other_release.module_version = "v1.0.0";
        let lib_127 = module_key_hash(&other_release);
        other_release.goroot_version = "go1.28.0";
        assert_ne!(lib_127, module_key_hash(&other_release), "module blob per toolchain");
        // `replace example.com/lib => example.com/fork v1.0.0`.
        other_release.goroot_version = "go1.27.1";
        other_release.module_dir = Path::new("/mod/example.com/fork@v1.0.0");
        assert_ne!(lib_127, module_key_hash(&other_release), "module blob per replacement");
        assert_ne!(base, module_key_hash(&key(&v2, true, "gc")), "tool tags");
        assert_ne!(base, module_key_hash(&key(&v1, false, "gc")), "cgo");
        assert_ne!(base, module_key_hash(&key(&v1, true, "gccgo")), "compiler");
        // Tag order is not identity.
        let v2_rev: Vec<String> = v2.iter().rev().cloned().collect();
        assert_eq!(
            module_key_hash(&key(&v2, true, "gc")),
            module_key_hash(&key(&v2_rev, true, "gc"))
        );
    }
}
