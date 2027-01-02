//! `go list -json` driver.
//!
//! Port of `golist.go` (`goListDriver`, `createDriverResponse`).

use crate::hash::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::load_mode::LoadMode;
use crate::native_cache::{go_file_names, mutable_dirs, snapshot_local, validate_local, Fresh, Local};
use crate::package::{DriverResponse, Error, ErrorKind, Module, ModuleError, Package};
use crate::typecheck::TypecheckEnv;

/// Errors from the `go list` driver.
#[derive(Debug)]
pub enum GoListError {
    GoNotFound(String),
    CommandFailed { status: String, stderr: String, stdout: String },
    /// A failure go/packages returns from `Load` in these words, which ends
    /// golangci-lint's run ([`answer_to_failure`]).
    GoPackages(String),
    Json(String),
    List(Error),
    Internal(String),
}

impl std::fmt::Display for GoListError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::GoNotFound(msg) => write!(f, "'go list' driver requires 'go': {msg}"),
            Self::GoPackages(msg) => write!(f, "{msg}"),
            Self::CommandFailed { status, stderr, .. } => {
                write!(f, "go list failed ({status}): {stderr}")
            }
            Self::Json(msg) => write!(f, "JSON decoding failed: {msg}"),
            Self::List(err) => write!(f, "{err}"),
            Self::Internal(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for GoListError {}

impl GoListError {
    /// `gocommand`'s friendly error, `err: <ExitError>: stderr: <stderr>`.
    fn friendly(&self) -> Option<String> {
        match self {
            Self::CommandFailed { status, stderr, .. } => Some(format!("err: {status}: stderr: {stderr}")),
            _ => None,
        }
    }
}

impl From<GoListError> for crate::LoadError {
    fn from(value: GoListError) -> Self {
        // `createDriverResponse`'s `Error{Pos, Msg}` for an entry without an
        // import path: go/packages returns it from `Load`, so golangci-lint's
        // whole run fails with it (`-: named files must be .go files: ./dir`).
        if let GoListError::List(err) = &value {
            return Self::GoPackages(err.to_string());
        }
        match value {
            GoListError::GoPackages(msg) => Self::GoPackages(msg),
            _ => Self::Driver(value.to_string()),
        }
    }
}

/// Loads packages by invoking `go list -json`.
///
/// Warm runs reuse a disk cache of the stdout under `$GUFF_CACHE/golist/`
/// (R24.4) when the go.mod/sum fingerprint, **the set of `.go` file names under
/// the root patterns**, args, and env are unchanged and every cached `Export`
/// path still exists on disk. File *contents* are intentionally not hashed
/// here — the issue cache already keys on content; this fingerprint only has
/// to catch package add/remove (X-1).
pub fn go_list_driver(cfg: &Config, patterns: &[String]) -> Result<DriverResponse, GoListError> {
    let timing = crate::debug::enabled();
    let t_invoke = std::time::Instant::now();
    let mode = cfg.effective_mode();
    let args = golist_args(cfg, patterns, go_minor_version(cfg));
    let stdout = load_or_invoke_go(cfg, patterns, &args)?;
    if timing {
        eprintln!(
            "guff:   golist invoke(main) {:.2}s ({} bytes)",
            t_invoke.elapsed().as_secs_f64(),
            stdout.len(),
        );
    }
    let t_parse = std::time::Instant::now();

    let mut response = DriverResponse::default();
    let env = cfg.resolved_env();
    response.compiler = "gc".to_string();
    response.arch = TypecheckEnv::from_env(&env, "gc").arch;
    let mut seen: HashMap<String, JsonPackage> = HashMap::default();
    let mut additional_errors: HashMap<String, Vec<Error>> = HashMap::default();

    let mut root_dirs: Option<Vec<(PathBuf, String)>> = None;

    let stream = serde_json::Deserializer::from_str(&stdout).into_iter::<JsonPackage>();
    for item in stream {
        let mut p = item.map_err(|e| GoListError::Json(e.to_string()))?;
        if p.import_path.is_empty() {
            if let Some(err) = p.error {
                return Err(GoListError::List(Error {
                    pos: err.pos,
                    msg: err.err,
                    kind: ErrorKind::List,
                }));
            }
            return Err(GoListError::Internal(format!(
                "package missing import path: {p:?}"
            )));
        }

        // Work around https://golang.org/issue/33157 (go/packages): for an
        // absolute-path argument with no package there (`no Go files in`,
        // `directory not found`), `go list -e` names the fake package by the
        // path itself; it is renamed to the package path it would have in a
        // main/replaced module (or GOPATH entry), so golangci-lint reports
        // `package example.com/m/emptydir: no go files to analyze`.
        if p.error.is_some() && Path::new(&p.import_path).is_absolute() {
            let roots = root_dirs.get_or_insert_with(|| determine_root_dirs(cfg));
            if let Some(pkg_path) = pkg_path_in_roots(roots, Path::new(&p.import_path)) {
                p.import_path = pkg_path;
            }
        }

        if let Some(old) = seen.get(&p.import_path) {
            if old.error.is_none() && p.error.is_none() {
                if old != &p {
                    return Err(GoListError::Internal(format!(
                        "go list gives conflicting information for package {}",
                        p.import_path
                    )));
                }
                continue;
            }
            if old.error.is_some() && p.error.is_none() {
                continue;
            }
        }
        seen.insert(p.import_path.clone(), p.clone());

        let pkg = json_package_to_package(&p, cfg)?;
        if !p.dep_only {
            response.roots.push(pkg.id.clone());
        }
        response.packages.push(Arc::new(pkg));
    }

    for (id, pkg) in response
        .packages
        .iter_mut()
        .map(|p| (p.id.clone(), Arc::make_mut(p)))
    {
        if let Some(extra) = additional_errors.remove(&id) {
            pkg.errors.extend(extra);
        }
    }

    if timing {
        eprintln!(
            "guff:   golist parse+build {:.2}s ({} pkgs)",
            t_parse.elapsed().as_secs_f64(),
            response.packages.len(),
        );
    }
    let t_stdlib = std::time::Instant::now();

    // Hybrid source mode: the main call ran without `-export` (so third-party
    // deps are not compiled). Type info for those comes from source, but stdlib
    // is still resolved from export data — build only the stdlib `.a` here (a
    // small, ~4s-cold subset) via a second, stdlib-restricted `go list -export`.
    //
    // Optional warm-GOCACHE reuse: when the build cache already holds third-party
    // `.a` files, a further `go list -export` returns those paths cheaply and
    // `build_source_seed` prefers them over source typecheck (large seed win).
    // Gated by [`export_reuse_enabled`] so a cold empty GOCACHE stays source-only.
    if cfg.dep_source {
        let stdlib: Vec<String> = seen
            .values()
            .filter(|p| p.standard && p.import_path != "unsafe" && p.error.is_none())
            .map(|p| p.import_path.clone())
            .collect();
        // C-3a: the main call ran with `-compiled=false`, so the cgo/SWIG
        // packages still need their real `CompiledGoFiles`. That query and the
        // stdlib export query are independent subprocesses, and each is mostly
        // the ~0.078s `go` startup, so run them together rather than back to
        // back.
        let want_compiled = if defers_compiled(cfg) {
            needs_compiled_query(cfg, &seen, &response.roots, &response.packages)
        } else {
            Vec::new()
        };

        let compiled_query = (!want_compiled.is_empty())
            .then(|| CompiledQuery::new(want_compiled, &response.packages).with_patterns(patterns));

        // C-3d: hybrid cold path type-checks stdlib from GOROOT source (seed
        // overlays persist under GUFF_CACHE). Skipping `go list -export` removes
        // the warm/cold subprocess and is findings-identical after the
        // export-importer Pkg / CacheImporter fixes. Opt back into `.a` with
        // `GUFF_STDLIB_SOURCE=0` / `export` / `off`.
        let skip_stdlib_export = !stdlib_export_requested();
        let (exports, compiled) = std::thread::scope(|s| {
            let compiled_job = compiled_query
                .as_ref()
                .map(|q| s.spawn(move || load_or_fetch_compiled_files(cfg, q, timing)));
            let exports = if stdlib.is_empty() || skip_stdlib_export {
                if timing && skip_stdlib_export && !stdlib.is_empty() {
                    eprintln!(
                        "guff:   golist stdlib-export skipped ({} pkgs from source)",
                        stdlib.len(),
                    );
                }
                Ok(HashMap::default())
            } else {
                load_or_fetch_stdlib_exports(cfg, &stdlib, timing)
            };
            let compiled = compiled_job.map_or(Ok(CompiledAnswer::default()), |j| {
                j.join().unwrap_or_else(|_| {
                    Err(GoListError::Internal("compiled-files query panicked".into()))
                })
            });
            (exports, compiled)
        });

        let exports = exports?;
        for pkg in response.packages.iter_mut() {
            if let Some(export) = exports.get(&pkg.id) {
                if !export.is_empty() {
                    Arc::make_mut(pkg).export_file = PathBuf::from(export);
                }
            }
        }

        // A failed cgo query must not abort the run: the packages keep the
        // `GoFiles` fallback, exactly as before this call existed.
        match compiled {
            Ok(answer) => {
                attach_compiled_errors(&mut response.packages, &answer);
                let attached = attach_compiled_files(&mut response.packages, &answer.files);
                if let (true, Some(q)) = (timing, &compiled_query) {
                    eprintln!(
                        "guff:   golist compiled-files {attached} attached / {} cgo pkgs",
                        q.paths.len(),
                    );
                }
            }
            Err(e) if timing => {
                eprintln!("guff:   golist compiled-files failed ({e}); using GoFiles");
            }
            Err(_) => {}
        }

        let third_party: Vec<String> = seen
            .values()
            .filter(|p| {
                !p.standard
                    && p.error.is_none()
                    && p.import_path != "unsafe"
                    // Test-variant ids look like `pkg [pkg.test]` — not valid
                    // `go list` arguments and would abort the whole run.
                    && !p.import_path.contains(' ')
                    && !p.import_path.ends_with(".test")
                    // Only external modules: main-module packages would force
                    // `go list -export` to recompile local sources (net loss).
                    && p.module.as_ref().is_some_and(|m| !m.main)
            })
            .map(|p| p.import_path.clone())
            .collect();
        if !third_party.is_empty() {
            let mode = export_reuse_mode();
            if mode != ExportReuseMode::Off {
                let t_reuse = std::time::Instant::now();
                let exports = match mode {
                    ExportReuseMode::Off => HashMap::default(),
                    ExportReuseMode::CachedOnly => load_dep_export_cache(cfg, &third_party),
                    ExportReuseMode::Fetch => {
                        match fetch_package_exports(cfg, &third_party) {
                            Ok(map) => {
                                store_dep_export_cache(cfg, &map);
                                map
                            }
                            Err(e) => {
                                if timing {
                                    eprintln!(
                                        "guff:   golist dep-export-reuse failed after {:.2}s ({e}); using source seed",
                                        t_reuse.elapsed().as_secs_f64(),
                                    );
                                }
                                HashMap::default()
                            }
                        }
                    }
                };
                if !exports.is_empty() {
                    let mut attached = 0usize;
                    for pkg in response.packages.iter_mut() {
                        if let Some(export) = exports.get(&pkg.id) {
                            if !export.is_empty() && Path::new(export).exists() {
                                Arc::make_mut(pkg).export_file = PathBuf::from(export);
                                attached += 1;
                            }
                        }
                    }
                    if timing {
                        eprintln!(
                            "guff:   golist dep-export-reuse {:.2}s ({} attached / {} candidates, mode={:?})",
                            t_reuse.elapsed().as_secs_f64(),
                            attached,
                            third_party.len(),
                            mode,
                        );
                    }
                } else if timing && mode == ExportReuseMode::CachedOnly {
                    eprintln!(
                        "guff:   golist dep-export-reuse cache miss ({} candidates); source seed",
                        third_party.len(),
                    );
                }
            }
        }
    }

    if timing {
        if !stdlib_export_requested() {
            eprintln!(
                "guff:   golist stdlib-export skipped+cgo {:.2}s",
                t_stdlib.elapsed().as_secs_f64(),
            );
        } else {
            eprintln!(
                "guff:   golist stdlib-export {:.2}s",
                t_stdlib.elapsed().as_secs_f64(),
            );
        }
    }

    attach_build_errors(cfg, &seen, &mut response);

    let _ = mode; // mode informs golist_args; refine clears fields later.
    Ok(response)
}

/// Stdlib export paths, from disk cache when possible (PERF_TASKS_V2 B-8).
///
/// The stdlib `go list -export` is the *dominant* cost of a warm run: measured
/// on prometheus `./...`, warm `load_graph` is 0.22s and this subprocess is
/// 0.15s of it — 42% of the whole 0.36s warm wall. The main `go list` stdout is
/// already cached (`load_or_invoke_go`), and re-parsing its 14MB of JSON costs
/// only 0.03s, so this second subprocess is what warm runs actually wait on.
///
/// The answer is a pure function of the toolchain and the requested package
/// set, both of which are in the key, so caching the `import_path → .a` map
/// removes the subprocess entirely on a warm run.
fn load_or_fetch_stdlib_exports(
    cfg: &Config,
    paths: &[String],
    timing: bool,
) -> Result<HashMap<String, String>, GoListError> {
    if !golist_cache_enabled(cfg) {
        return fetch_package_exports(cfg, paths);
    }
    let cache_path = stdlib_export_cache_path(cfg, paths);
    if let Some(p) = cache_path.as_ref() {
        if let Some(map) = load_stdlib_export_cache(p) {
            if timing {
                eprintln!(
                    "guff:   golist stdlib-export cache hit ({} pkgs)",
                    map.len(),
                );
            }
            return Ok(map);
        }
    }
    let map = fetch_package_exports(cfg, paths)?;
    if let Some(p) = cache_path.as_ref() {
        store_stdlib_export_cache(p, &map);
    }
    Ok(map)
}

/// Bump when the on-disk shape of the stdlib export cache changes; an old file
/// then simply misses instead of being misread (`PERF_TASKS.md` Task 4 lesson).
const STDLIB_EXPORT_CACHE_VERSION: &str = "stdlib-export-v1";

fn stdlib_export_cache_path(cfg: &Config, paths: &[String]) -> Option<PathBuf> {
    let dir = guff_cache_dir()?;
    // Feed the version, the toolchain identity and the exact requested set
    // through `golist_cache_key`, which already folds in dir/tests/mode, build
    // flags, go.mod+go.sum and the `go list`-relevant env subset.
    let mut args = Vec::with_capacity(paths.len() + 2);
    args.push(STDLIB_EXPORT_CACHE_VERSION.to_string());
    args.push(go_toolchain_fingerprint());
    let mut sorted = paths.to_vec();
    sorted.sort();
    args.extend(sorted);
    let key = golist_cache_key(cfg, &[], &args, false);
    let prefix = key.get(..2).unwrap_or("00");
    Some(
        dir.join("stdlib_exports")
            .join(prefix)
            .join(format!("{key}.json")),
    )
}

/// Identity of the `go` toolchain that produced the cached export paths.
///
/// "The cached `.a` still exists" is not sufficient on its own: the archives
/// live in GOCACHE, which survives a toolchain upgrade, so after upgrading Go
/// the previous stdlib archives can still be on disk and we would type-check
/// against them. `golist_cache_key`'s env subset only covers this when GOROOT /
/// GOVERSION happen to be exported, which they usually are not. So resolve the
/// `go` binary on `PATH` (matching [`invoke_go`], which spawns plain `go`) and
/// fingerprint it. A few `stat` calls; asking `go env GOVERSION` would cost a
/// subprocess, which is the very thing this cache exists to avoid.
fn go_toolchain_fingerprint() -> String {
    let Some(path) = std::env::var_os("PATH") else {
        return "go=unknown".to_string();
    };
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(guff_build::go_binary_name());
        // `metadata` follows symlinks, so version-manager shims report the
        // real toolchain rather than the (stable) link.
        let Ok(meta) = std::fs::metadata(&candidate) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        let real = std::fs::canonicalize(&candidate).unwrap_or(candidate);
        return format!("go={} len={} mtime={}", real.display(), meta.len(), mtime);
    }
    "go=unknown".to_string()
}

/// Go minor version of the toolchain that will serve `go list` (26 for
/// go1.26.4), or 0 when it cannot be determined.
///
/// This gates `-json=<fields>` (Go 1.19+) and `-pgo=off` (Go 1.21+), so it runs
/// on every load. `go env GOVERSION` would answer it exactly — and costs a
/// 0.074s subprocess, which is the same order as the flag it is deciding about.
/// `$GOROOT/VERSION` is a one-line file (measured 0.011ms) holding the same
/// string, so read that instead. Returning 0 is always safe: the caller falls
/// back to the pre-1.19 flag set.
fn go_minor_version(cfg: &Config) -> u32 {
    static CACHE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    // The env override is per-Config, so only the PATH-derived answer is worth
    // memoizing; an explicit GOROOT is a cheap path join.
    if let Some(root) = env_goroot(cfg) {
        if let Some(v) = parse_goroot_version(&root) {
            return v;
        }
    }
    *CACHE.get_or_init(|| {
        go_root_from_path()
            .as_deref()
            .and_then(parse_goroot_version)
            .unwrap_or(0)
    })
}

fn env_goroot(cfg: &Config) -> Option<PathBuf> {
    for entry in cfg.resolved_env() {
        if let Some(v) = entry.strip_prefix("GOROOT=") {
            if !v.is_empty() {
                return Some(PathBuf::from(v));
            }
        }
    }
    None
}

/// GOROOT inferred from the `go` binary on PATH, without running it.
///
/// After canonicalization `…/bin/go`'s grandparent is GOROOT for both the
/// upstream layout (`/usr/local/go/bin/go`) and Homebrew's
/// (`…/Cellar/go/1.26.4/libexec/bin/go`). The `libexec` child is tried too for
/// packagings that do not resolve the symlink into it. A candidate only counts
/// when it holds both `VERSION` and `src/`, so a wrong guess degrades to 0
/// rather than to a wrong version.
pub fn go_root_from_path() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(guff_build::go_binary_name());
        if !candidate.is_file() {
            continue;
        }
        let real = std::fs::canonicalize(&candidate).unwrap_or(candidate);
        let Some(base) = real.parent().and_then(Path::parent) else {
            continue;
        };
        for root in [base.to_path_buf(), base.join("libexec")] {
            if root.join("VERSION").is_file() && root.join("src").is_dir() {
                return Some(root);
            }
        }
    }
    None
}

/// First line of `$GOROOT/VERSION` (e.g. `go1.26.4`), or `None` when unreadable.
fn read_goroot_version_line(root: &Path) -> Option<String> {
    let text = std::fs::read_to_string(root.join("VERSION")).ok()?;
    let line = text.lines().next()?.trim().to_string();
    if line.starts_with("go") && line.len() > 2 {
        Some(line)
    } else {
        None
    }
}

/// Minor version from a `$GOROOT/VERSION` first line such as `go1.26.4`.
fn parse_goroot_version(root: &Path) -> Option<u32> {
    let line = read_goroot_version_line(root)?;
    let rest = line.strip_prefix("go")?;
    let minor = rest.split('.').nth(1)?;
    // Trim any pre-release suffix (`1.21rc1` → `21`).
    let digits: String = minor.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// Toolchain version string (`go1.26.4`), without spawning `go` when possible.
///
/// Order: `$GOVERSION` → `$GOROOT/VERSION` (via PATH-derived GOROOT) →
/// `go env GOVERSION` as a last-resort fallback. Memoized: cold runs used to
/// pay this subprocess 3× on the critical path (docs/PERF_TASKS_V2.md §C-3b).
pub fn detect_go_version_string() -> String {
    static CACHE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    CACHE
        .get_or_init(|| {
            if let Ok(v) = std::env::var("GOVERSION") {
                let v = v.trim().to_string();
                if !v.is_empty() {
                    return v;
                }
            }
            if let Some(v) = go_root_from_path()
                .as_deref()
                .and_then(read_goroot_version_line)
            {
                return v;
            }
            std::process::Command::new("go")
                .args(["env", "GOVERSION"])
                .output()
                .ok()
                .and_then(|o| {
                    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
                    (!s.is_empty()).then_some(s)
                })
                .unwrap_or_default()
        })
        .clone()
}

/// Load a cached stdlib export map, or `None` when it is missing, unreadable,
/// corrupt, or references an archive that is no longer on disk (GOCACHE is
/// cleaned independently of `GUFF_CACHE`). Every failure falls back to a fresh
/// `go list -export` — a bad cache file must never abort the run.
fn load_stdlib_export_cache(path: &Path) -> Option<HashMap<String, String>> {
    let bytes = std::fs::read(path).ok()?;
    let map: HashMap<String, String> = serde_json::from_slice(&bytes).ok()?;
    if map.is_empty() {
        return None;
    }
    if map
        .values()
        .any(|v| v.is_empty() || !Path::new(v).exists())
    {
        return None;
    }
    Some(map)
}

fn store_stdlib_export_cache(path: &Path, map: &HashMap<String, String>) {
    if map.is_empty() {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let Ok(bytes) = serde_json::to_vec(map) else {
        return;
    };
    // tmp + rename so a concurrent reader never sees a half-written file.
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, bytes).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

/// Second `go list -export` for hybrid source mode: resolve export `.a` paths
/// for the given packages (stdlib and/or warm-GOCACHE third-party reuse).
///
/// Large candidate sets are batched to stay under `ARG_MAX`.
fn fetch_package_exports(
    cfg: &Config,
    paths: &[String],
) -> Result<HashMap<String, String>, GoListError> {
    if paths.is_empty() {
        return Ok(HashMap::default());
    }
    const BATCH: usize = 200;
    let mut map = HashMap::default();
    for chunk in paths.chunks(BATCH) {
        let mut args = vec![
            "list".to_string(),
            "-json=ImportPath,Export".to_string(),
            "-export".to_string(),
        ];
        args.extend(chunk.iter().cloned());
        let stdout = invoke_go(cfg, &args)?;
        let stream = serde_json::Deserializer::from_str(&stdout).into_iter::<JsonExport>();
        for item in stream {
            let e = item.map_err(|e| GoListError::Json(e.to_string()))?;
            if !e.export.is_empty() {
                map.insert(e.import_path, e.export);
            }
        }
    }
    Ok(map)
}

/// Bump when the on-disk shape of the compiled-files cache changes.
// v2: the query gained `-test`, so a cached v1 map has no test-variant keys.
//
// v3: the entry records the state of the sources it was made from. A v2 entry
// answered for as long as its files existed, and cgo's output for the old
// source stays in GOCACHE after an edit.
const COMPILED_FILES_CACHE_VERSION: &str = "compiled-files-v3";

/// The compiled-files cache entry: the answer, and what it was made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CompiledFilesEntry {
    /// `import_path → CompiledGoFiles`, absolute.
    files: HashMap<String, Vec<String>>,
    sources: Vec<SourceDir>,
}

/// The files of one package directory that `cmd/go` reads to build it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SourceDir {
    dir: PathBuf,
    /// Sorted by name.
    files: Vec<SourceFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SourceFile {
    name: String,
    size: u64,
    mtime: u64,
    /// Of the content. A checkout moves every mtime without changing a byte,
    /// and that alone should not cost a `go list`.
    hash: String,
}

/// Whether `go/build` assigns `name` to one of a package's file lists
/// (`GoFiles`, `CFiles`, `HFiles`, `SwigFiles`, …; `(*Context).matchFile`).
///
/// Headers outside the package directory are left out on purpose: `cmd/go`
/// does not track them either, so its own cache answers with the old file.
fn is_package_source(name: &str) -> bool {
    matches!(
        name.rsplit_once('.').map(|(_, ext)| ext),
        Some(
            "go" | "c"
                | "cc"
                | "cpp"
                | "cxx"
                | "m"
                | "h"
                | "hh"
                | "hpp"
                | "hxx"
                | "f"
                | "F"
                | "for"
                | "f90"
                | "s"
                | "S"
                | "sx"
                | "swig"
                | "swigcxx"
                | "syso"
        )
    )
}

/// `(name, size, mtime)` of the package sources in `dir`, sorted by name.
/// `None` when any of it cannot be read.
fn stat_sources(dir: &Path) -> Option<Vec<(String, u64, u64)>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).ok()? {
        let Ok(name) = entry.ok()?.file_name().into_string() else {
            continue;
        };
        if !is_package_source(&name) {
            continue;
        }
        // Not `DirEntry::metadata`: a linked source file is its target.
        let Ok(md) = std::fs::metadata(dir.join(&name)) else {
            // A dangling link (an editor's `.#a.go` lock); `go/build` skips it.
            continue;
        };
        if md.is_dir() {
            continue;
        }
        let mtime = md
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos() as u64;
        out.push((name, md.len(), mtime));
    }
    out.sort();
    Some(out)
}

fn hash_source(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    Some(hex_encode(Sha256::digest(std::fs::read(path).ok()?)))
}

impl SourceDir {
    fn snapshot(dir: &Path) -> Option<Self> {
        let files = stat_sources(dir)?
            .into_iter()
            .map(|(name, size, mtime)| {
                let hash = hash_source(&dir.join(&name))?;
                Some(SourceFile { name, size, mtime, hash })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            dir: dir.to_path_buf(),
            files,
        })
    }

    fn is_unchanged(&self) -> bool {
        let Some(now) = stat_sources(&self.dir) else {
            return false;
        };
        now.len() == self.files.len()
            && now.iter().zip(&self.files).all(|((name, size, mtime), was)| {
                *name == was.name
                    && *size == was.size
                    && (*mtime == was.mtime
                        || hash_source(&self.dir.join(name)).as_ref() == Some(&was.hash))
            })
    }
}

/// A compiled-files query: the import paths to ask `go list` about, and the
/// directories the graph found them in.
struct CompiledQuery {
    paths: Vec<String>,
    /// The `.go` arguments of the run, when [`FILE_ARGS_PACKAGE`] is in `paths`.
    file_args: Vec<String>,
    /// `path\tdir` per package. In the cache key, so that an import path that
    /// moves to another directory (`replace`, a go.work `use`, `vendor/`) is
    /// another entry.
    located: Vec<String>,
    /// The directories whose files can change, which an entry has to record.
    mutable_dirs: Vec<PathBuf>,
    /// The import paths of the packages in `mutable_dirs`.
    mutable_paths: HashSet<String>,
    /// Which GOROOT the standard library's own cgo packages come from.
    goroot: String,
}

/// The package `go list` makes of `.go` arguments. No import path names it: to
/// ask about it is to give the same files again.
const FILE_ARGS_PACKAGE: &str = "command-line-arguments";

impl CompiledQuery {
    /// `patterns` are the run's.
    fn with_patterns(mut self, patterns: &[String]) -> Self {
        if self.paths.iter().any(|p| p == FILE_ARGS_PACKAGE) {
            self.file_args = patterns.to_vec();
        }
        self
    }

    fn new(paths: Vec<String>, packages: &[Arc<Package>]) -> Self {
        let goroot = crate::immutable::released_goroot(packages.iter().map(Arc::as_ref));
        let want: HashSet<&str> = paths.iter().map(String::as_str).collect();
        let mut located = Vec::new();
        let mut mutable_dirs = Vec::new();
        let mut mutable_paths = HashSet::default();
        for p in packages {
            if p.id.contains(' ') || !(want.contains(p.id.as_str()) || want.contains(p.pkg_path.as_str())) {
                continue;
            }
            located.push(format!("{}\t{}", p.id, p.dir.display()));
            if crate::immutable::immutable_dir(p, goroot.as_ref()).is_none() {
                mutable_dirs.push(p.dir.clone());
                mutable_paths.insert(p.id.clone());
            }
        }
        located.sort();
        mutable_dirs.sort();
        mutable_dirs.dedup();
        Self {
            paths,
            file_args: Vec::new(),
            located,
            mutable_dirs,
            mutable_paths,
            goroot: goroot.map(|g| g.identity).unwrap_or_default(),
        }
    }

    fn snapshot(&self) -> Option<Vec<SourceDir>> {
        self.mutable_dirs.iter().map(|d| SourceDir::snapshot(d)).collect()
    }

    /// Whether `map` has files for every package asked about and each test
    /// variant of the user's own ones. `go list -e` leaves `CompiledGoFiles`
    /// out for a package cgo failed on, and for those importing it. What
    /// repairs that may be outside anything recorded here — a C library gets
    /// installed — so such an answer is not kept.
    ///
    /// The query's `-test` also covers dependencies, whose variants no run
    /// loads: a test import missing from go.sum there is not a reason to ask
    /// again every time.
    fn is_answered_by(&self, map: &HashMap<String, Vec<String>>, unanswered: &[String]) -> bool {
        self.paths.iter().all(|p| map.contains_key(p))
            && !unanswered.iter().any(|id| {
                // `p [p.test]` or `p_test [p.test]`. The test main, `p.test`,
                // comes back without files even when all is well.
                id.split_once(" [")
                    .and_then(|(_, v)| v.strip_suffix(".test]"))
                    .is_some_and(|p| self.mutable_paths.contains(p))
            })
    }
}

/// The environment that decides what cgo generates and which files it is given
/// (`(*Builder).buildActionID` hashes most of it; `PKG_CONFIG*` reaches cgo
/// through the flags `pkg-config` prints), sorted, plus the `go env -w` file
/// that supplies the same settings.
fn cgo_env(cfg: &Config) -> Vec<String> {
    let env = cfg.resolved_env();
    let mut out: Vec<String> = env
        .iter()
        .filter(|e| {
            let k = e.split_once('=').map_or("", |(k, _)| k);
            matches!(k, "CC" | "CXX" | "FC" | "GCCGO" | "GOENV" | "GOWORK")
                || k.starts_with("CGO_")
                || k.starts_with("PKG_CONFIG")
                // `cfg.GetArchEnv`: feature build tags such as `amd64.v3`.
                || matches!(
                    k,
                    "GO386"
                        | "GOAMD64"
                        | "GOARM"
                        | "GOARM64"
                        | "GOMIPS"
                        | "GOMIPS64"
                        | "GOPPC64"
                        | "GORISCV64"
                        | "GOWASM"
                )
        })
        .map(|e| format!("cgo-env {e}"))
        .collect();
    out.sort();
    if let Some(bytes) = go_env_file(&env).and_then(|p| std::fs::read(p).ok()) {
        out.push(format!("go-env-file {}", String::from_utf8_lossy(&bytes)));
    }
    out
}

/// `cfg.EnvFile`: where `go env -w` writes. `None` for `GOENV=off`.
fn go_env_file(env: &[String]) -> Option<PathBuf> {
    let get = |name: &str| {
        env.iter()
            .rev()
            .filter_map(|e| e.split_once('='))
            .find(|(k, v)| *k == name && !v.is_empty())
            .map(|(_, v)| v)
    };
    match get("GOENV") {
        Some("off") => return None,
        Some(file) => return Some(PathBuf::from(file)),
        None => {}
    }
    // `os.UserConfigDir`.
    let dir = if cfg!(windows) {
        PathBuf::from(get("AppData").or_else(|| get("APPDATA"))?)
    } else if cfg!(target_os = "macos") {
        PathBuf::from(get("HOME")?).join("Library/Application Support")
    } else {
        match get("XDG_CONFIG_HOME") {
            Some(d) => PathBuf::from(d),
            None => PathBuf::from(get("HOME")?).join(".config"),
        }
    };
    Some(dir.join("go").join("env"))
}

fn compiled_files_cache_path(cfg: &Config, query: &CompiledQuery) -> Option<PathBuf> {
    let dir = guff_cache_dir()?;
    let mut args = Vec::with_capacity(query.located.len() + 8);
    args.push(COMPILED_FILES_CACHE_VERSION.to_string());
    args.push(go_toolchain_fingerprint());
    args.push(query.goroot.clone());
    args.extend(cgo_env(cfg));
    args.extend(query.located.iter().cloned());
    args.extend(query.file_args.iter().map(|f| format!("file {f}")));
    let key = golist_cache_key(cfg, &[], &args, false);
    let prefix = key.get(..2).unwrap_or("00");
    Some(
        dir.join("compiled_files")
            .join(prefix)
            .join(format!("{key}.json")),
    )
}

/// `import_path → CompiledGoFiles` for the cgo/SWIG packages, from disk when
/// possible (a warm run must not pay a subprocess the main call no longer pays).
///
/// Mirrors [`load_or_fetch_stdlib_exports`]: cgo-generated files live in
/// GOCACHE, which is cleaned independently of `GUFF_CACHE`, so a cached entry
/// naming a file that is gone must miss rather than resurrect a dead path.
///
/// The opposite does not hold: the file still being there says nothing about
/// the source it was generated from. GOCACHE keeps the old output next to the
/// new one, and an entry checked only for existence went on answering with the
/// code from before an edit. Hence the check against [`SourceDir`].
fn load_compiled_files_cache(path: &Path) -> Option<HashMap<String, Vec<String>>> {
    let bytes = std::fs::read(path).ok()?;
    let entry: CompiledFilesEntry = serde_json::from_slice(&bytes).ok()?;
    if entry.files.is_empty() || !entry.sources.iter().all(SourceDir::is_unchanged) {
        return None;
    }
    if entry
        .files
        .values()
        .any(|files| files.is_empty() || files.iter().any(|f| !Path::new(f).exists()))
    {
        return None;
    }
    Some(entry.files)
}

fn store_compiled_files_cache(path: &Path, entry: &CompiledFilesEntry) {
    if entry.files.is_empty() {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let Ok(bytes) = serde_json::to_vec(entry) else {
        return;
    };
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, bytes).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

fn load_or_fetch_compiled_files(
    cfg: &Config,
    query: &CompiledQuery,
    timing: bool,
) -> Result<CompiledAnswer, GoListError> {
    if !golist_cache_enabled(cfg) {
        return fetch_compiled_files(cfg, query);
    }
    let cache_path = compiled_files_cache_path(cfg, query);
    if let Some(p) = cache_path.as_ref() {
        if let Some(map) = load_compiled_files_cache(p) {
            if timing {
                eprintln!(
                    "guff:   golist compiled-files cache hit ({} pkgs)",
                    map.len(),
                );
            }
            return Ok(CompiledAnswer { files: map, ..CompiledAnswer::default() });
        }
    }
    // Before the query, not after: a file saved while `go list` runs must not
    // be recorded as the one it read.
    let sources = cache_path.as_ref().and_then(|_| query.snapshot());
    let mut answer = fetch_compiled_files(cfg, query)?;
    if let (Some(p), Some(sources)) = (cache_path.as_ref(), sources) {
        if query.is_answered_by(&answer.files, &answer.unanswered) {
            let entry = CompiledFilesEntry { files: answer.files, sources };
            store_compiled_files_cache(p, &entry);
            answer.files = entry.files;
        }
    }
    Ok(answer)
}

/// Read-only compiled-files map from disk (no subprocess). `None` on miss.
fn peek_compiled_files_cache(
    cfg: &Config,
    query: &CompiledQuery,
) -> Option<HashMap<String, Vec<String>>> {
    for key in ["GUFF_CACHE", "GOLANGCI_LINT_CACHE"] {
        if let Ok(v) = std::env::var(key) {
            if v == "off" {
                return None;
            }
        }
    }
    let path = compiled_files_cache_path(cfg, query)?;
    load_compiled_files_cache(&path)
}

/// Second `go list -compiled=true -test`, restricted to the cgo/SWIG packages.
///
/// `CompiledGoFiles` mixes two kinds of path: the package's own sources come
/// back as bare file names relative to `Dir`, while the cgo-generated ones are
/// absolute GOCACHE paths. `Dir` is requested so both can be stored absolute —
/// the cache validates entries by testing that every file still exists, and a
/// bare name would fail that test from any working directory.
///
/// `-test` is what makes the answer cover the *test variant*. Without it
/// `go list` answers only for `pkg`, and since [`attach_compiled_files`] falls
/// back to `pkg_path` when an id has no entry, the variant `pkg [pkg.test]`
/// was handed the production file list — which does not contain the package's
/// own `_test.go` files. The whole in-package test half of every cgo package
/// then went unanalysed: elastic/beats `auditbeat/module/file_integrity` alone
/// accounted for 311 golangci-only findings (measured 2026-09-20). With
/// `-test` the response also carries `pkg [pkg.test]`, `pkg.test` and
/// `pkg_test [pkg.test]`, each keyed by its own ImportPath, so `attach` hits
/// the variant by id. External test packages were never affected: they are a
/// separate package with no cgo of their own.
/// The argv for one chunk of [`fetch_compiled_files`]'s `go list` call.
///
/// Split out so a unit test can assert the flags without a `go` toolchain —
/// `-test` in particular, which is the whole reason the test variant of a cgo
/// package gets a file list of its own.
fn compiled_files_args(chunk: &[String], build_flags: &[String]) -> Vec<String> {
    let mut args = vec![
        "list".to_string(),
        "-e".to_string(),
        "-json=ImportPath,Dir,CompiledGoFiles,Error".to_string(),
        "-compiled=true".to_string(),
        "-test".to_string(),
    ];
    args.extend(build_flags.iter().cloned());
    args.push("--".to_string());
    args.extend(chunk.iter().cloned());
    args
}

/// What `go list -compiled` says about the cgo/SWIG packages, by its
/// `ImportPath` (`p`, `p [p.test]`, …).
#[derive(Debug, Default)]
struct CompiledAnswer {
    /// `CompiledGoFiles`, absolute.
    files: HashMap<String, Vec<String>>,
    /// Named without any files.
    unanswered: Vec<String>,
    /// Why there are none: cgo failed on the package (a header that is not
    /// there, an error in the preamble, an unknown `C.name`, `pkg-config`).
    /// Only running cgo shows it, so the main listing has no such error. Not
    /// cached, `unanswered` being a reason not to.
    errors: HashMap<String, Error>,
}

fn fetch_compiled_files(cfg: &Config, query: &CompiledQuery) -> Result<CompiledAnswer, GoListError> {
    const BATCH: usize = 200;
    let mut answer = CompiledAnswer::default();
    let paths: Vec<String> = query.paths.iter().filter(|p| *p != FILE_ARGS_PACKAGE).cloned().collect();
    // Files and import paths do not go in one command.
    let files = (!query.file_args.is_empty()).then_some(query.file_args.as_slice());
    for chunk in paths.chunks(BATCH).chain(files) {
        let args = compiled_files_args(chunk, &cfg.build_flags);
        let stdout = invoke_go(cfg, &args)?;
        let stream = serde_json::Deserializer::from_str(&stdout).into_iter::<JsonCompiled>();
        for item in stream {
            let c = item.map_err(|e| GoListError::Json(e.to_string()))?;
            if c.compiled_go_files.is_empty() {
                if let Some(err) = &c.error {
                    answer.errors.insert(c.import_path.clone(), list_error(err));
                }
                answer.unanswered.push(c.import_path);
                continue;
            }
            let files = abs_join(Path::new(&c.dir), &c.compiled_go_files)
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            answer.files.insert(c.import_path, files);
        }
    }
    Ok(answer)
}

/// The error `go list -export` has for the package `id` because it does not
/// compile (`# <ID>⏎<the compiler's output>`). Builds its dependencies.
pub(crate) fn compile_report(id: &str, build_flags: &[String]) -> Option<String> {
    let cfg = Config { build_flags: build_flags.to_vec(), ..Config::default() };
    let mut args: Vec<String> =
        ["list", "-e", "-export", "-json=ImportPath,Error"].map(String::from).to_vec();
    // `P [P.test]` and `P_test [P.test]` are listed for `P`.
    let pattern = match id.split_once(" [").and_then(|(_, test)| test.strip_suffix(".test]")) {
        Some(tested) => {
            args.push("-test".to_string());
            tested
        }
        None => id,
    };
    args.extend(build_flags.iter().cloned());
    args.extend(["--".to_string(), pattern.to_string()]);
    let stdout = invoke_go(&cfg, &args).ok()?;
    serde_json::Deserializer::from_str(&stdout)
        .into_iter::<JsonCompiled>()
        .filter_map(Result::ok)
        .find(|p| p.import_path == id)
        .and_then(|p| p.error)
        .map(|e| list_error(&e).msg)
        .filter(|msg| msg.starts_with("# "))
}

/// Give the packages cgo failed on their error, as go/packages does with the
/// `Error` of its one `go list`: a root shows it as a `typecheck` issue, and an
/// importer as `could not import`. A package has one `go list` error at most.
///
/// golangci-lint throws away the errors that say `# command-line-arguments`
/// (`parseLoadedPackagesErrors`), so such a package only lacks cgo's output.
fn attach_compiled_errors(packages: &mut [Arc<Package>], answer: &CompiledAnswer) {
    if answer.unanswered.is_empty() {
        return;
    }
    let unanswered: HashSet<&str> = answer.unanswered.iter().map(String::as_str).collect();
    for pkg in packages.iter_mut() {
        if pkg.errors.iter().any(|e| e.kind == ErrorKind::List) {
            continue;
        }
        let known = |id: &str| unanswered.contains(id) || answer.files.contains_key(id);
        let key = if known(&pkg.id) { pkg.id.clone() } else { pkg.pkg_path.clone() };
        if !unanswered.contains(key.as_str()) {
            continue;
        }
        let err = answer.errors.get(&key).filter(|e| !e.msg.contains("# command-line-arguments"));
        if err.is_none() && pkg.cgo_files.is_empty() {
            continue;
        }
        let pkg = Arc::make_mut(pkg);
        pkg.errors.extend(err.cloned());
        pkg.cgo_failed = !pkg.cgo_files.is_empty();
    }
}

/// Give the packages the error their build fails with, which golangci-lint's
/// `go list` reports and the ones above do not, for they build nothing
/// (`-export=false`, `-compiled` for cgo packages alone): an invalid
/// `//go:debug`, and `missing function body`.
///
/// After the cgo errors: `go list` has one error for a package, and builds none
/// that imports a failed one. Done on every run, the cached answer being the
/// one `go list` gave.
fn attach_build_errors(cfg: &Config, seen: &HashMap<String, JsonPackage>, response: &mut DriverResponse) {
    if uses_export_data(cfg) {
        return;
    }
    let base = if cfg.dir.as_os_str().is_empty() { guff_build::getwd() } else { guff_build::abs_path(&cfg.dir) };
    let Ok(base) = base else {
        return;
    };
    // What the files of an `-overlay` say is not what is built.
    let go_flags = guff_golist::goenv::GoEnv::load(Path::new(&guff_build::DEFAULT.goroot)).get("GOFLAGS");
    if go_flags.contains("-overlay") || cfg.build_flags.iter().any(|f| f.contains("-overlay")) {
        return;
    }
    // `GOTOOLCHAIN` may have run another one than the one on PATH. The answer
    // has its GOROOT if a standard package is in it.
    let goroot = || {
        seen.values()
            .filter(|p| p.standard && !p.dir.is_empty() && !p.import_path.contains(' '))
            .find_map(|p| Path::new(&p.dir).ancestors().nth(Path::new(&p.import_path).components().count() + 1))
            .map(Path::to_path_buf)
            .or_else(|| {
                let out = invoke_go(cfg, &["env".to_string(), "GOROOT".to_string()]).ok()?;
                Some(PathBuf::from(out.trim())).filter(|p| p.is_absolute())
            })
    };

    let roots: HashSet<&str> = response.roots.iter().map(String::as_str).collect();
    let failed_already = |p: &Package| p.errors.iter().any(|e| e.kind == ErrorKind::List);
    // golangci-lint throws away what says `# command-line-arguments`, see
    // `attach_compiled_errors`.
    let candidates: Vec<(usize, &JsonPackage)> = response
        .packages
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.go_files.is_empty() && !failed_already(p) && !p.id.contains(FILE_ARGS_PACKAGE))
        .filter_map(|(i, p)| Some((i, seen.get(&p.id)?)))
        // As the native lister has it (`GodebugCheck::checks`).
        .filter(|(_, p)| roots.contains(p.import_path.as_str()) || is_local(p))
        .collect();
    let built: Vec<guff_golist::BuiltPackage> = candidates
        .iter()
        .map(|&(i, json)| {
            let p = &response.packages[i];
            guff_golist::BuiltPackage {
                id: &p.id,
                dir: &p.dir,
                go_files: &p.go_files,
                has_non_go: !json.cgo_files.is_empty() || other_files(json).len() != json.h_files.len(),
                // Some standard packages leave it to the runtime to have the
                // body, and are built without `-complete` (`work/gc.go`).
                check_bodies: cfg.upstream_export_data && !json.standard && response.arch != "wasm",
            }
        })
        .collect();
    let errors: Vec<(usize, String)> = guff_golist::build_errors(&built, &base, &goroot)
        .into_iter()
        .zip(&candidates)
        .filter_map(|(e, (i, _))| Some((*i, e?)))
        .collect();
    if errors.is_empty() {
        return;
    }

    let mut failed: rustc_hash::FxHashSet<String> = response
        .packages
        .iter()
        // Of tests alone: `no non-test Go files in p`, if it is built.
        .filter(|p| {
            failed_already(p)
                || (cfg.upstream_export_data && p.go_files.is_empty() && !p.uses_swig && p.id != "unsafe")
        })
        .map(|p| p.id.clone())
        .collect();
    failed.extend(errors.iter().map(|(i, _)| response.packages[*i].id.clone()));
    for (i, msg) in errors {
        let pkg = &mut response.packages[i];
        if !guff_golist::unreached(pkg.deps.iter().map(|d| &**d), &failed) {
            Arc::make_mut(pkg).errors.push(Error { pos: String::new(), msg, kind: ErrorKind::List });
        }
    }
}

/// Overwrite `compiled_go_files` for the packages the second call answered for.
fn attach_compiled_files(
    packages: &mut [Arc<Package>],
    compiled: &HashMap<String, Vec<String>>,
) -> usize {
    if compiled.is_empty() {
        return 0;
    }
    let mut attached = 0;
    for pkg in packages.iter_mut() {
        let Some(files) = compiled.get(&pkg.id).or_else(|| compiled.get(&pkg.pkg_path)) else {
            continue;
        };
        Arc::make_mut(pkg).compiled_go_files =
            filter_compiled_go_files(files.iter().map(PathBuf::from).collect());
        attached += 1;
    }
    attached
}

/// C-3e: fetch + attach `CompiledGoFiles` for the given import paths only.
///
/// Used by the native lister after a successful graph walk. Failures are
/// returned to the caller (which treats them as non-fatal).
pub(crate) fn attach_compiled_files_for_paths(
    cfg: &Config,
    packages: &mut [Arc<Package>],
    paths: &[String],
) -> Result<usize, GoListError> {
    if paths.is_empty() {
        return Ok(0);
    }
    let timing = crate::debug::enabled();
    let query = CompiledQuery::new(paths.to_vec(), packages);
    let answer = load_or_fetch_compiled_files(cfg, &query, timing)?;
    attach_compiled_errors(packages, &answer);
    Ok(attach_compiled_files(packages, &answer.files))
}

/// How hybrid mode may attach warm-GOCACHE third-party export `.a` files.
///
/// - unset / `0|false|off` → [`Off`] (default). Pure hybrid source seed.
/// - `auto` → [`CachedOnly`]: reuse a prior path map from
///   `~/.cache/guff/dep_exports/` when `.a` files still exist. Never invokes
///   `go list -export`. Measured slower+fatter on prometheus (export-decoded
///   SSA); leave opt-in until that cost is fixed.
/// - `1|true|on|fetch` → [`Fetch`]: run `go list -export` and refresh the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExportReuseMode {
    Off,
    CachedOnly,
    Fetch,
}

fn export_reuse_mode() -> ExportReuseMode {
    match std::env::var("GUFF_EXPORT_REUSE") {
        Err(_) => ExportReuseMode::Off,
        Ok(v) => {
            let v = v.to_ascii_lowercase();
            if matches!(v.as_str(), "0" | "false" | "off" | "no") {
                ExportReuseMode::Off
            } else if matches!(v.as_str(), "1" | "true" | "on" | "yes" | "fetch") {
                ExportReuseMode::Fetch
            } else if v == "auto" {
                ExportReuseMode::CachedOnly
            } else {
                ExportReuseMode::Off
            }
        }
    }
}

fn dep_export_cache_dir() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_CACHE_HOME") {
        if !xdg.is_empty() {
            return Some(PathBuf::from(xdg).join("guff").join("dep_exports"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        return std::env::var_os("HOME").map(|h| {
            PathBuf::from(h)
                .join("Library/Caches/guff/dep_exports")
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache/guff/dep_exports"))
    }
}

fn dep_export_cache_path(cfg: &Config) -> Option<PathBuf> {
    let dir = dep_export_cache_dir()?;
    let key = golist_cache_key(
        cfg,
        &[],
        &["dep-export-reuse-v1".into()],
        false,
    );
    Some(dir.join(format!("{key}.json")))
}

/// Load a previously stored import_path → Export map, keeping only entries
/// whose files still exist. Returns empty when the cache is missing/stale.
fn load_dep_export_cache(cfg: &Config, want: &[String]) -> HashMap<String, String> {
    let Some(path) = dep_export_cache_path(cfg) else {
        return HashMap::default();
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return HashMap::default();
    };
    let Ok(stored) = serde_json::from_slice::<HashMap<String, String>>(&bytes) else {
        return HashMap::default();
    };
    let want: HashSet<&str> = want.iter().map(String::as_str).collect();
    let mut out = HashMap::default();
    for (k, v) in stored {
        if want.contains(k.as_str()) && !v.is_empty() && Path::new(&v).exists() {
            out.insert(k, v);
        }
    }
    // Require a useful fraction so a nearly-empty stale cache doesn't attach
    // a handful of deps and leave the rest on a mixed (riskier) seed path.
    if out.len() * 10 < want.len() * 8 {
        return HashMap::default();
    }
    out
}

fn store_dep_export_cache(cfg: &Config, map: &HashMap<String, String>) {
    let Some(path) = dep_export_cache_path(cfg) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec(map) {
        let _ = std::fs::write(path, bytes);
    }
}

fn load_or_invoke_go(
    cfg: &Config,
    patterns: &[String],
    args: &[String],
) -> Result<String, GoListError> {
    // `detail` splits the level-1 `golist invoke(main)` total into the parts that
    // behave differently: the disk-cache probe (warm) and the `go list`
    // subprocess (cold, and the one C-3 would have to replace).
    let detail = crate::debug::detailed();
    let t_probe = std::time::Instant::now();
    // Made before `go list` runs, and used for the store as well: a file that
    // appears meanwhile must not end up in the key of an answer without it.
    let slot = golist_cache_enabled(cfg).then(|| golist_slot(cfg, patterns, args)).flatten();
    if let Some(cached) = slot.as_ref().and_then(try_load_golist_cache) {
        // Another parse of the whole answer (0.14s on kubernetes), for paths
        // that only an `-export` one has.
        if !args.iter().any(|a| a == "-export=true") || export_paths_exist(&cached) {
            if detail {
                eprintln!(
                    "guff:     golist cache probe {:.2}s (hit, {} bytes)",
                    t_probe.elapsed().as_secs_f64(),
                    cached.len(),
                );
            }
            return Ok(cached);
        }
    }
    if detail {
        eprintln!(
            "guff:     golist cache probe {:.2}s (miss)",
            t_probe.elapsed().as_secs_f64(),
        );
    }
    let started = SystemTime::now();
    let t_exec = std::time::Instant::now();
    let stdout = match invoke_go(cfg, args) {
        Ok(stdout) => stdout,
        // Not cached: it answers for a file or directory that is not there,
        // or a setting that is wrong, and the cache key would not notice that
        // changing.
        Err(err) => return answer_to_failure(cfg, args, err),
    };
    let exec = t_exec.elapsed();
    let t_store = std::time::Instant::now();
    if let Some(slot) = &slot {
        store_golist_cache(cfg, slot, args, &stdout, started);
    }
    if detail {
        eprintln!(
            "guff:     golist subprocess {:.2}s ({} bytes), cache store {:.2}s",
            exec.as_secs_f64(),
            stdout.len(),
            t_store.elapsed().as_secs_f64(),
        );
    }
    Ok(stdout)
}

/// What go/packages makes of a main `go list` that exits non-zero: the stdout
/// to go on with, or the error `Load` returns.
///
/// Two commands have a say, as in `goListDriver`:
///
/// - `getSizesForArgs`, `go list -f … -- unsafe`, which runs alongside when the
///   load wants types ([`Config::upstream_export_data`]) and whose failure
///   wins. It fails when the module does not load, or the `go` command does
///   not run at all. Asked for here only once the main command has failed: a
///   `go` that lists packages lists `unsafe`.
/// - the main command (`invokeGo`): first what it knows from the stderr
///   ([`adhoc_error_entry`]); then a load of export data keeps the stdout,
///   whatever there is of it, and any other fails.
fn answer_to_failure(cfg: &Config, args: &[String], err: GoListError) -> Result<String, GoListError> {
    let GoListError::CommandFailed { stderr, stdout, .. } = &err else {
        return Err(err);
    };
    if cfg.upstream_export_data {
        if let Some(msg) = sizes_error(cfg) {
            return Err(GoListError::GoPackages(msg));
        }
    }
    let fatal = ["flag provided but not defined", "unexpected directory layout", "go: no such tool"];
    if !fatal.iter().any(|m| stderr.contains(m)) {
        if let Some(entry) = adhoc_error_entry(stderr) {
            return Ok(entry);
        }
        // `containsGoFile`.
        if cfg.upstream_export_data || args.iter().any(|a| a.ends_with(".go")) {
            return Ok(stdout.clone());
        }
    }
    Err(err.friendly().map_or(err, GoListError::GoPackages))
}

/// `getSizesForArgs`, for its error. `unsafe` lists outside a module too.
fn sizes_error(cfg: &Config) -> Option<String> {
    let mut args = vec!["list".to_string()];
    args.extend(cfg.build_flags.iter().cloned());
    args.extend(["-f", "{{context.GOARCH}} {{context.Compiler}}", "--", "unsafe"].map(String::from));
    invoke_go(cfg, &args).err()?.friendly()
}

/// `invokeGo`'s workarounds for a `go list -e` that exits non-zero over an
/// argument it could not load (golang/go#29280, #31344, #34273): instead of
/// failing, go/packages answers with one synthesized entry carrying the
/// trimmed stderr as its error, which golangci-lint later logs as
/// `typechecking error: …`. Checked in upstream's order (x/tools v0.52.0
/// `golist.go`).
///
/// Shapes this reaches today: `./a.go ./x/missing.go` and `./a.go ./a/gone.go`
/// (`stat ./x/missing.go: no such file or directory`), `./p/a.go ./q/b.go`
/// (`named files must all be in one directory; have p and q`), and in a load
/// without types a `go.work` that uses a directory without a `go.mod`. The `no
/// Go files in` branch (which keeps a non-empty stdout) is not ported.
fn adhoc_error_entry(stderr: &str) -> Option<String> {
    if stderr.is_empty() || stderr.starts_with("# ") {
        return None;
    }
    let msg = stderr.trim_matches('\n');
    let entry = |import_path: &str| {
        serde_json::json!({
            "ImportPath": import_path,
            "Incomplete": true,
            "Error": {"Pos": "", "Err": msg},
        })
        .to_string()
    };
    const CLA: &str = "command-line-arguments";
    if stderr.contains("named files must be .go files")
        || stderr.contains("named files must all be in one directory")
    {
        return Some(entry(CLA));
    }
    const NO_SUCH_DIRECTORY: &str = "no such directory";
    if let Some(i) = stderr.find(NO_SUCH_DIRECTORY) {
        return Some(entry(stderr[i + NO_SUCH_DIRECTORY.len()..].trim()));
    }
    if [
        "no such file or directory",
        "The system cannot find the file specified",
        "The system cannot find the path specified",
        "outside available modules",
        "outside module root",
    ]
    .iter()
    .any(|m| stderr.contains(m))
    {
        return Some(entry(CLA));
    }
    None
}

/// Bump when the key composition changes so stale entries under the old hash
/// space are never looked up (they just rot and get cleaned eventually).
///
/// v4: an entry starts with the state of the files it was made from
/// ([`ListedFiles`]).
const GOLIST_CACHE_VERSION: &str = "golist-v4";

pub(crate) fn golist_cache_enabled(cfg: &Config) -> bool {
    if cfg.disable_cache {
        return false;
    }
    for key in ["GUFF_CACHE", "GOLANGCI_LINT_CACHE"] {
        if let Ok(v) = std::env::var(key) {
            if v == "off" {
                return false;
            }
        }
    }
    true
}

pub(crate) fn guff_cache_dir() -> Option<PathBuf> {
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

/// Build the golist / stdlib-export / dep-export cache key.
///
/// When `include_go_files` is true (main `go list` stdout cache only), the
/// sorted set of `.go` **file names** under the root patterns is folded in so
/// that adding or deleting a package directory invalidates the cache (X-1).
/// File contents are not hashed: an entry is checked against the files it was
/// made from ([`ListedFiles`]).
/// Stdlib/dep-export callers pass `false` so local package churn does not
/// needlessly bust their keys.
fn golist_cache_key(
    cfg: &Config,
    patterns: &[String],
    args: &[String],
    include_go_files: bool,
) -> String {
    golist_cache_key_and_dirs(cfg, patterns, args, include_go_files).0
}

/// The key, and the directories under `patterns` that hold a `.go` file (none
/// unless `include_go_files`).
fn golist_cache_key_and_dirs(
    cfg: &Config,
    patterns: &[String],
    args: &[String],
    include_go_files: bool,
) -> (String, Vec<PathBuf>) {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(GOLIST_CACHE_VERSION.as_bytes());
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

    for a in args {
        h.update(format!("arg={a}\n").as_bytes());
    }

    // Fingerprint go.mod / go.sum near cfg.dir (walk up a few levels).
    let mod_dir = find_go_mod_dir(&cfg.dir);
    if let Some(mod_dir) = mod_dir.as_ref() {
        // `vendor/modules.txt`: vendoring moves the dependencies' directories.
        for name in ["go.mod", "go.sum", "vendor/modules.txt"] {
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
    }

    let mut walked = Vec::new();
    if include_go_files {
        let base = if cfg.dir.as_os_str().is_empty() {
            std::env::current_dir().unwrap_or_default()
        } else {
            cfg.dir.clone()
        };
        // Also without a go.mod above: `go list ./x/...` next to a go.work.
        crate::native_cache::hash_workspace_modules(&mut h, &base);
        let module_path = mod_dir
            .as_ref()
            .and_then(|d| read_module_path(&d.join("go.mod")));
        walked = hash_go_file_set(
            &mut h,
            &base,
            mod_dir.as_deref(),
            &pats,
            module_path.as_deref(),
        );
    }

    // Env subset that affects `go list` / export paths.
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
                    | "GOVERSION"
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
            crate::native_cache::hash_named_workspace(&mut h, &v);
        }
    }
    hash_toolchain(&mut h);

    (hex_encode(&h.finalize()), walked)
}

/// Fold the toolchain `go` resolves to into a cache key: its GOROOT, the
/// `GOROOT/VERSION` line, and the tags that pick files (`goexperiment.*`
/// follow both the release's baseline and `GOEXPERIMENT`; release tags follow
/// the release). The env subsets in the keys only see `GOROOT` when it is set
/// explicitly, so swapping the `go` on PATH — go1.26 for go1.27 — kept
/// answering with the old toolchain's graph: `encoding/json` from its v1 files
/// (`GUFF_NATIVE_LIST=verify`: 18 differences until the cache was replaced).
pub(crate) fn hash_toolchain(h: &mut impl sha2::Digest) {
    let ctxt = &*guff_build::DEFAULT;
    let version = std::fs::read_to_string(Path::new(&ctxt.goroot).join("VERSION"))
        .map(|s| s.lines().next().unwrap_or_default().trim().to_string())
        .unwrap_or_default();
    h.update(format!("goroot={}\nversion={version}\n", ctxt.goroot).as_bytes());
    h.update(format!("cgo={}\n", ctxt.cgo_enabled).as_bytes());
    for t in ctxt.tool_tags.iter().chain(&ctxt.release_tags) {
        h.update(format!("tag={t}\n").as_bytes());
    }
    // Set by `go env -w` as well as by the environment.
    let go_env = guff_golist::goenv::GoEnv::load(Path::new(&ctxt.goroot));
    for key in guff_golist::goenv::KEYS {
        h.update(format!("{key}={}\n", go_env.get(key)).as_bytes());
    }
}

/// Fold the sorted set of relative `.go` paths under `patterns` into `h`.
///
/// Cost on prometheus `./...` is ~4–6 ms (725 files) — fine next to warm
/// `load_graph` of ~0.07 s. Names only; see [`golist_cache_key`]. Returns the
/// directories they are in.
fn hash_go_file_set(
    h: &mut impl sha2::Digest,
    base: &Path,
    module_root: Option<&Path>,
    patterns: &[String],
    module_path: Option<&str>,
) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for pat in patterns {
        collect_go_files_for_pattern(base, module_root, pat, module_path, &mut files);
    }
    files.sort();
    files.dedup();
    h.update(format!("go_files={}\n", files.len()).as_bytes());
    for f in &files {
        h.update(f.as_bytes());
        h.update(b"\n");
    }
    files.retain(|f| !f.starts_with(UNRESOLVED) && !f.starts_with(MISSING));
    crate::native_cache::parent_dirs(&files).map(|d| base.join(d)).collect()
}

/// What [`collect_go_files_for_pattern`] lists for a pattern it finds no
/// directory for.
const UNRESOLVED: &str = "unresolved:";
const MISSING: &str = "missing:";

/// Collect `.go` file paths (relative to `base`, `/`-separated) matching a
/// single `go list` pattern. Local (`./…`, `.`, absolute) and current-module
/// path patterns are walked; other patterns (std, other modules) are skipped
/// — those trees are not under `base` and go.mod already covers them.
fn collect_go_files_for_pattern(
    base: &Path,
    module_root: Option<&Path>,
    pattern: &str,
    module_path: Option<&str>,
    out: &mut Vec<String>,
) {
    // `./o...` matches from the last directory it spells out.
    let widened;
    let pattern = match pattern.split_once("...") {
        Some((dir, rest)) if !(rest.is_empty() && (dir.is_empty() || dir.ends_with('/'))) => {
            widened = match dir.rfind('/') {
                Some(i) => format!("{}/...", &dir[..i]),
                None => "...".to_string(),
            };
            &widened
        }
        _ => pattern,
    };
    let (root, recursive) = match resolve_pattern_root(base, module_root, pattern, module_path) {
        Some(v) => v,
        None => {
            // Record the unresolved pattern so a later resolution (e.g. after
            // `go get`) still changes the key rather than silently sticking.
            out.push(format!("{UNRESOLVED}{pattern}"));
            return;
        }
    };
    if !root.exists() {
        out.push(format!("{MISSING}{}", root.display()));
        return;
    }
    if recursive {
        walk_go_files(base, &root, out);
    } else {
        collect_go_files_in_dir(base, &root, out);
    }
}

fn resolve_pattern_root(
    base: &Path,
    module_root: Option<&Path>,
    pattern: &str,
    module_path: Option<&str>,
) -> Option<(PathBuf, bool)> {
    let (prefix, recursive) = if pattern == "..." {
        (".", true)
    } else if let Some(p) = pattern.strip_suffix("/...") {
        (if p.is_empty() { "." } else { p }, true)
    } else {
        (pattern, false)
    };

    let p = Path::new(prefix);
    if prefix == "." || prefix.is_empty() {
        return Some((base.to_path_buf(), recursive));
    }
    if prefix.starts_with('.') || p.is_absolute() {
        return Some((guff_build::clean_path(&base.join(p)), recursive));
    }
    // `example.com/mod/...` → filesystem under the go.mod directory.
    if let (Some(mod_path), Some(mod_root)) = (module_path, module_root) {
        if prefix == mod_path {
            return Some((mod_root.to_path_buf(), recursive));
        }
        if let Some(rel) = prefix.strip_prefix(mod_path) {
            let rel = rel.trim_start_matches('/');
            let root = if rel.is_empty() {
                mod_root.to_path_buf()
            } else {
                mod_root.join(rel)
            };
            return Some((root, recursive));
        }
    }
    None
}

/// Wider than what `...` matches: a nested module (through `replace`), a
/// directory go.mod `ignore`s and one behind a symlink can all be imported, so
/// their files are in the listing.
///
/// `node_modules` is the exception, being large and linked in cycles: no
/// symlink is followed in it, and `ignore` keeps the walk out.
fn walk_go_files(base: &Path, root: &Path, out: &mut Vec<String>) {
    let ignores = crate::native_cache::WalkIgnores::of(root);
    // Where the followed symlinks led. Each is walked once, so cycles end.
    let mut linked: HashSet<PathBuf> = HashSet::default();
    let mut stack = vec![(root.to_path_buf(), false)];
    while let Some((dir, mut in_node_modules)) = stack.pop() {
        if let Some(name) = dir.file_name().and_then(|s| s.to_str()) {
            // Match `go list ./...` skips (also mirrored in offline::walk_packages).
            if dir != root
                && (name == "vendor"
                    || name == "testdata"
                    || name.starts_with('.')
                    || name.starts_with('_'))
            {
                continue;
            }
            if name == "node_modules" {
                if dir != root && ignores.as_ref().is_some_and(|i| i.skips(&dir)) {
                    continue;
                }
                in_node_modules = true;
            }
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                stack.push((path, in_node_modules));
            } else if kind.is_symlink() && !in_node_modules && path.is_dir() {
                if std::fs::canonicalize(&path).is_ok_and(|real| linked.insert(real)) {
                    stack.push((path, in_node_modules));
                }
            } else {
                // A `go.mod` takes its directory out of the module around it.
                if entry.file_name() == "go.mod" {
                    out.push(path.strip_prefix(base).unwrap_or(&path).to_string_lossy().replace('\\', "/"));
                }
                push_go_file(base, &path, out);
            }
        }
    }
}

fn collect_go_files_in_dir(base: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        push_go_file(base, &entry.path(), out);
    }
}

fn push_go_file(base: &Path, path: &Path, out: &mut Vec<String>) {
    let is_go = path.file_name().and_then(|s| s.to_str()).is_some_and(|n| n.ends_with(".go"));
    if is_go && path.is_file() {
        let rel = path.strip_prefix(base).unwrap_or(path);
        out.push(rel.to_string_lossy().replace('\\', "/"));
    }
}

/// Best-effort `module` path from a go.mod (first `module …` line). Used only
/// to map `example.com/mod/...` patterns onto the filesystem under `base`.
fn read_module_path(go_mod: &Path) -> Option<String> {
    let text = std::fs::read_to_string(go_mod).ok()?;
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("module ") {
            let path = rest.trim().trim_matches('"');
            if !path.is_empty() {
                return Some(path.to_string());
            }
        }
    }
    None
}

fn find_go_mod_dir(start: &Path) -> Option<PathBuf> {
    let mut cur = if start.as_os_str().is_empty() {
        std::env::current_dir().ok()?
    } else {
        start.to_path_buf()
    };
    for _ in 0..32 {
        if cur.join("go.mod").is_file() {
            return Some(cur);
        }
        if !cur.pop() {
            break;
        }
    }
    None
}

fn golist_cache_path(key: &str) -> Option<PathBuf> {
    let dir = guff_cache_dir()?;
    let prefix = key.get(..2).unwrap_or("00");
    Some(dir.join("golist").join(prefix).join(format!("{key}.json")))
}

/// Where one `go list` answer is cached.
struct GolistSlot {
    path: PathBuf,
    /// The directories under the patterns that hold a `.go` file.
    walked: Vec<PathBuf>,
}

fn golist_slot(cfg: &Config, patterns: &[String], args: &[String]) -> Option<GolistSlot> {
    let (key, walked) = golist_cache_key_and_dirs(cfg, patterns, args, true);
    Some(GolistSlot { path: golist_cache_path(&key)?, walked })
}

/// The files a `go list` answer was made from, as far as they can change: the
/// first line of a cache entry, before the answer.
#[derive(Debug, Serialize, Deserialize)]
struct ListedFiles {
    /// What decides the graph (headers, `//go:embed` targets).
    local: Local,
    /// The non-Go sources of each directory (`SFiles`, `CFiles`, …), by name.
    others: Vec<(PathBuf, Vec<String>)>,
    /// Every source, by content, when the answer names build products
    /// (`-export`, `-compiled`): those are of the bodies too.
    sources: Vec<SourceDir>,
    /// The directories in which the packages that were not found would be.
    absent: Vec<PathBuf>,
}

impl ListedFiles {
    /// `None` when the answer is not to be kept; see [`snapshot_local`].
    fn snapshot(
        packages: &[Arc<Package>],
        walked: &[PathBuf],
        missing: Missing,
        builds: bool,
        started: SystemTime,
    ) -> Option<Self> {
        // Files in there, and still not found: it is not known what mends it.
        let Missing { absent, go_mods } = missing;
        if !absent.iter().all(|d| has_no_go_file(d)) {
            return None;
        }
        let mut local = snapshot_local(packages, walked, started)?;
        for go_mod in go_mods {
            local.watch_mod(go_mod);
        }
        let dirs = mutable_dirs(packages);
        let sources = if builds { dirs.as_slice() } else { &[] };
        Some(Self {
            local,
            others: dirs.iter().map(|d| (d.to_path_buf(), guff_golist::non_go_sources(d))).collect(),
            sources: sources.iter().map(|d| SourceDir::snapshot(d)).collect::<Option<_>>()?,
            absent,
        })
    }

    fn validate(&self) -> Option<Fresh> {
        use rayon::prelude::*;

        let same = self.absent.iter().all(|d| has_no_go_file(d))
            && self.others.par_iter().all(|(dir, names)| guff_golist::non_go_sources(dir) == *names)
            && self.sources.iter().all(SourceDir::is_unchanged);
        if !same {
            return None;
        }
        validate_local(&self.local)
    }
}

fn has_no_go_file(dir: &Path) -> bool {
    go_file_names(dir).is_none_or(|names| names.is_empty())
}

/// An entry's [`ListedFiles`] line and its answer.
fn read_golist_entry(path: &Path) -> Option<(String, String)> {
    let mut files = std::fs::read_to_string(path).ok()?;
    let answer = files.split_off(files.find('\n')? + 1);
    Some((files, answer))
}

fn write_golist_entry(path: &Path, files: &ListedFiles, answer: &str) {
    use std::io::Write;

    let Ok(mut head) = serde_json::to_vec(files) else {
        return;
    };
    head.push(b'\n');
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // Of this write alone: half an entry reads as a shorter answer. The time
    // is for containers that share a cache, and their process ids.
    let nanos = SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let tmp = path.with_extension(format!("{}-{nanos}.tmp", std::process::id()));
    let written = std::fs::File::create(&tmp)
        .and_then(|mut f| f.write_all(&head).and_then(|()| f.write_all(answer.as_bytes())));
    if written.is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

fn try_load_golist_cache(slot: &GolistSlot) -> Option<String> {
    let (files, answer) = read_golist_entry(&slot.path)?;
    let mut files: ListedFiles = serde_json::from_str(&files).ok()?;
    if let Fresh::Restat(local) = files.validate()? {
        // The next run need not read the touched files again.
        files.local = local;
        write_golist_entry(&slot.path, &files, &answer);
    }
    Some(answer)
}

/// Like [`try_load_golist_cache`], but ignores `cfg.disable_cache`.
///
/// Used by C-7 speculation: `--no-cache` still wants to *read* a previous warm
/// run's golist stdout so seed can start while the authoritative `go list`
/// subprocess is in flight. Writes remain gated by [`golist_cache_enabled`].
/// The files are not checked: the seed is, against the authoritative graph.
fn try_peek_golist_cache(cfg: &Config, patterns: &[String], args: &[String]) -> Option<String> {
    for key in ["GUFF_CACHE", "GOLANGCI_LINT_CACHE"] {
        if let Ok(v) = std::env::var(key) {
            if v == "off" {
                return None;
            }
        }
    }
    // Avoid the X-1 `.go` filename walk when there is nothing to peek.
    let dir = guff_cache_dir()?;
    if !dir.join("golist").is_dir() {
        return None;
    }
    let slot = golist_slot(cfg, patterns, args)?;
    read_golist_entry(&slot.path).map(|(_, answer)| answer)
}

/// Read-only stdlib-export map from disk (no subprocess). `None` on miss.
fn peek_stdlib_export_cache(
    cfg: &Config,
    paths: &[String],
) -> Option<HashMap<String, String>> {
    for key in ["GUFF_CACHE", "GOLANGCI_LINT_CACHE"] {
        if let Ok(v) = std::env::var(key) {
            if v == "off" {
                return None;
            }
        }
    }
    let path = stdlib_export_cache_path(cfg, paths)?;
    load_stdlib_export_cache(&path)
}

/// Package graph recovered from a previous run's golist + stdlib-export caches.
pub struct PeekedGraph {
    pub roots: Vec<String>,
    pub packages: Vec<Arc<Package>>,
}

/// Best-effort read of the disk caches for C-7 speculation.
///
/// Ignores `disable_cache`. Returns `Ok(None)` when there is no usable cache
/// (or stdlib exports are missing — without them the seed fingerprint would
/// almost always miss against the authoritative fetch).
pub fn peek_cached_graph(
    cfg: &Config,
    patterns: &[String],
) -> Result<Option<PeekedGraph>, GoListError> {
    let args = golist_args(cfg, patterns, go_minor_version(cfg));
    let Some(stdout) = try_peek_golist_cache(cfg, patterns, &args) else {
        // No `go list` stdout to peek at — which since C-3c is the *normal*
        // case, not the exception. The native lister became the default on
        // 2026-07-31 and writes `native_list/` instead, so nothing has written
        // `golist/` since; C-7 has been skipping on every run for a fortnight
        // ("seed speculate skip (no golist/stdlib cache peek)" even on the
        // third run of a warm cache) and nobody noticed, because a speculation
        // that does not start is silent by construction.
        return Ok(peek_native_cached_graph(cfg, patterns));
    };
    if !export_paths_exist(&stdout) {
        return Ok(None);
    }

    let mut roots = Vec::new();
    let mut packages = Vec::new();
    let mut seen: HashMap<String, JsonPackage> = HashMap::default();
    let stream = serde_json::Deserializer::from_str(&stdout).into_iter::<JsonPackage>();
    for item in stream {
        let p = item.map_err(|e| GoListError::Json(e.to_string()))?;
        if p.import_path.is_empty() {
            return Ok(None);
        }
        if seen.contains_key(&p.import_path) {
            continue;
        }
        seen.insert(p.import_path.clone(), p.clone());
        let pkg = json_package_to_package(&p, cfg)?;
        if !p.dep_only {
            roots.push(pkg.id.clone());
        }
        packages.push(Arc::new(pkg));
    }
    if packages.is_empty() {
        return Ok(None);
    }

    if cfg.dep_source {
        let stdlib: Vec<String> = seen
            .values()
            .filter(|p| p.standard && p.import_path != "unsafe" && p.error.is_none())
            .map(|p| p.import_path.clone())
            .collect();
        // C-3d: when stdlib is sourced, the seed fingerprint does not need `.a`
        // paths — skip the export-cache requirement.
        if !stdlib.is_empty() && stdlib_export_requested() {
            let Some(exports) = peek_stdlib_export_cache(cfg, &stdlib) else {
                return Ok(None);
            };
            for pkg in packages.iter_mut() {
                if let Some(export) = exports.get(&pkg.id) {
                    if !export.is_empty() && Path::new(export).exists() {
                        Arc::make_mut(pkg).export_file = PathBuf::from(export);
                    }
                }
            }
        }

        // Speculation is only useful when it reproduces the authoritative
        // graph, so a cgo package whose `CompiledGoFiles` is not already
        // cached means the fingerprint would miss anyway — give up instead of
        // seeding from the `GoFiles` fallback.
        let want_compiled = if defers_compiled(cfg) {
            needs_compiled_query(cfg, &seen, &roots, &packages)
        } else {
            Vec::new()
        };
        if !want_compiled.is_empty() {
            let query = CompiledQuery::new(want_compiled, &packages).with_patterns(patterns);
            let Some(compiled) = peek_compiled_files_cache(cfg, &query) else {
                return Ok(None);
            };
            attach_compiled_files(&mut packages, &compiled);
        }
        // Default dep-export reuse is Off; when CachedOnly/Fetch is on, attach
        // whatever the dep-export cache already holds (no subprocess).
        let third_party: Vec<String> = seen
            .values()
            .filter(|p| {
                !p.standard
                    && p.error.is_none()
                    && p.import_path != "unsafe"
                    && !p.import_path.contains(' ')
                    && !p.import_path.ends_with(".test")
                    && p.module.as_ref().is_some_and(|m| !m.main)
            })
            .map(|p| p.import_path.clone())
            .collect();
        if !third_party.is_empty() {
            let mode = export_reuse_mode();
            if mode != ExportReuseMode::Off {
                let exports = load_dep_export_cache(cfg, &third_party);
                for pkg in packages.iter_mut() {
                    if let Some(export) = exports.get(&pkg.id) {
                        if !export.is_empty() && Path::new(export).exists() {
                            Arc::make_mut(pkg).export_file = PathBuf::from(export);
                        }
                    }
                }
            }
        }
    }

    Ok(Some(PeekedGraph { roots, packages }))
}

/// The same peek, against the cache the native lister actually writes.
///
/// Speculation only pays off if the graph it guesses from reproduces the
/// authoritative one — otherwise `SpeculativeSeed::matches` rejects the seed
/// and the work is thrown away. So this deliberately does not run when
/// `GUFF_NATIVE_LIST` says the run will be answered by `go list`: the two
/// listers agree on packages, but guessing from the wrong one is a fingerprint
/// miss waiting to happen, and a miss costs a thread's worth of parsing.
fn peek_native_cached_graph(cfg: &Config, patterns: &[String]) -> Option<PeekedGraph> {
    use crate::native::NativeListMode;

    if matches!(
        NativeListMode::from_env(),
        NativeListMode::Off | NativeListMode::Verify
    ) {
        return None;
    }
    let slot = crate::native_cache::slot(cfg, patterns)?;
    let mut cached = crate::native_cache::try_load(cfg, &slot, false)?;
    if cached.packages.is_empty() || cached.roots.is_empty() {
        return None;
    }

    // The real load runs `attach_hybrid_exports` over the driver response
    // before refining it, which fills in `CompiledGoFiles` for cgo packages —
    // and the native cache stores the response from *before* that step. Left
    // out, prometheus's `client_golang/prometheus` guesses 28 compiled files
    // where the run has 30, and the fingerprint misses on that one package.
    // Read the same compiled-files cache the golist peek reads, and give up
    // rather than seed from the `GoFiles` fallback: a guess that cannot match
    // is worse than not guessing, because the seed thread runs either way.
    if defers_compiled(cfg) {
        let want = crate::native::cgo_query_paths(cfg, &cached.roots, &cached.packages);
        if !want.is_empty() {
            let query = CompiledQuery::new(want, &cached.packages);
            let compiled = peek_compiled_files_cache(cfg, &query)?;
            attach_compiled_files(&mut cached.packages, &compiled);
        }
    }

    // The raw response is not the graph the run will analyze — see
    // `load::peeked_graph_shape`. Guessing from the raw one is what made the
    // target list miss every time.
    let (roots, packages) = crate::load::peeked_graph_shape(cached);
    if roots.is_empty() {
        return None;
    }
    Some(PeekedGraph { roots, packages })
}

/// Keep `stdout`, unless a package of the user's own has an error in it: what
/// repairs that need not be in a file recorded here. It is when the build
/// constraints exclude the whole package, or it has a C file and no cgo
/// ([`follows_from_files`]): a program for another system always has such
/// imports.
///
/// [`follows_from_files`]: crate::native_cache::follows_from_files
///
/// A package no module has ([`is_not_found`]) is no reason not to: some trees
/// always have such an import in their documentation or examples. Its module
/// is go.mod's matter, which the key has, and if the module is one of the
/// user's, the package appears where [`Missing`] says. Any other error without
/// a `Dir` — a download that failed, a missing go.sum entry — may be gone the
/// next time.
fn store_golist_cache(cfg: &Config, slot: &GolistSlot, args: &[String], stdout: &str, started: SystemTime) {
    let listed: Result<Vec<JsonPackage>, _> = serde_json::Deserializer::from_str(stdout).into_iter().collect();
    let Ok(listed) = listed else {
        return;
    };
    let keeps = |p: &JsonPackage, e: &JsonPackageError| if p.dir.is_empty() {
        is_not_found(e)
    } else {
        !is_local(p) || crate::native_cache::follows_from_files(&e.err)
    };
    if listed.iter().any(|p| p.error.as_ref().is_some_and(|e| !keeps(p, e))) {
        return;
    }
    let packages: Result<Vec<_>, _> = listed.iter().map(|p| json_package_to_package(p, cfg).map(Arc::new)).collect();
    let Ok(packages) = packages else {
        return;
    };
    let missing: Vec<&str> = listed
        .iter()
        .filter(|p| p.error.is_some() && p.dir.is_empty())
        .map(|p| p.import_path.as_str())
        .collect();
    let missing = if missing.is_empty() { Missing::default() } else { Missing::locate(cfg, &missing, &packages) };
    let builds = args.iter().any(|a| a == "-export=true" || a == "-compiled=true");
    if let Some(files) = ListedFiles::snapshot(&packages, &slot.walked, missing, builds, started) {
        write_golist_entry(&slot.path, &files, stdout);
    }
}

/// Whether `go list` looked for a package everywhere it could be.
fn is_not_found(e: &JsonPackageError) -> bool {
    e.err.contains("is not in std") || e.err.contains("no required module provides package")
}

/// Where packages that were not found would be in the modules whose files can
/// change: the main ones, and those a `replace` finds in a directory.
#[derive(Default)]
struct Missing {
    absent: Vec<PathBuf>,
    /// The `go.mod` of a module inside such a module, which is why a package
    /// whose directory is there was not found.
    go_mods: Vec<PathBuf>,
}

impl Missing {
    fn locate(cfg: &Config, paths: &[&str], packages: &[Arc<Package>]) -> Self {
        let modules = local_modules(cfg, packages);
        let mut out = Self::default();
        for (module, root) in &modules {
            for path in paths {
                let Some(rel) = path.strip_prefix(module.as_str()) else {
                    continue;
                };
                if !(rel.is_empty() || rel.starts_with('/')) {
                    continue;
                }
                let dir = root.join(rel.trim_start_matches('/'));
                let own = dir.ancestors().take_while(|d| d != root).map(|d| d.join("go.mod")).find(|m| m.is_file());
                match own {
                    Some(go_mod) => out.go_mods.push(go_mod),
                    None => out.absent.push(dir),
                }
            }
        }
        for v in [&mut out.absent, &mut out.go_mods] {
            v.sort();
            v.dedup();
        }
        out
    }
}

/// `(path, directory)` of the modules whose files can change.
fn local_modules(cfg: &Config, packages: &[Arc<Package>]) -> Vec<(String, PathBuf)> {
    let mut modules: Vec<(String, PathBuf)> = Vec::new();
    // The listed ones: with `GOWORK` set, no directory leads to the others.
    let dirs = mutable_dirs(packages);
    for p in packages.iter().filter(|p| dirs.binary_search(&p.dir.as_path()).is_ok()) {
        if let Some(m) = p.module.as_ref().filter(|m| !m.dir.as_os_str().is_empty()) {
            modules.push((m.path.clone(), m.dir.clone()));
        }
    }
    let base = if cfg.dir.as_os_str().is_empty() {
        std::env::current_dir().unwrap_or_default()
    } else {
        cfg.dir.clone()
    };
    let root = find_go_mod_dir(&base).unwrap_or_else(|| base.clone());
    if let Ok(ws) = guff_golist::load_workspace(&base, &root) {
        let mut add = |from: &Path, replaces: &[guff_build::Replace]| {
            for r in replaces.iter().filter(|r| r.new_version.is_empty()) {
                modules.push((r.old_path.clone(), guff_build::join_clean(from, Path::new(&r.new_path))));
            }
        };
        add(&ws.root, &ws.replaces);
        for m in &ws.modules {
            add(&m.dir, &m.mod_file.replaces);
        }
        modules.extend(ws.modules.iter().map(|m| (m.mod_file.module_path.clone(), m.dir.clone())));
    }
    modules.sort();
    modules.dedup();
    modules
}

/// Whether `p` is a package found in a directory of the user's own.
fn is_local(p: &JsonPackage) -> bool {
    !p.dir.is_empty()
        && !p.standard
        && p.module.as_ref().is_none_or(|m| {
            m.main || m.replace.as_ref().is_some_and(|r| r.version.is_none())
        })
}

/// Returns false when any non-empty Export path in the cached stdout is missing
/// (GOCACHE may have been cleaned independently of GUFF_CACHE).
fn export_paths_exist(stdout: &str) -> bool {
    let stream = serde_json::Deserializer::from_str(stdout).into_iter::<JsonPackage>();
    for item in stream {
        let Ok(p) = item else {
            return false;
        };
        if !p.export.is_empty() && !Path::new(&p.export).exists() {
            return false;
        }
    }
    true
}

fn hex_encode(bytes: impl AsRef<[u8]>) -> String {
    bytes
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn json_package_to_package(p: &JsonPackage, cfg: &Config) -> Result<Package, GoListError> {
    let dir = PathBuf::from(&p.dir);
    let mut pkg = Package {
        name: p.name.clone(),
        id: p.import_path.clone(),
        dir: dir.clone(),
        target: path_from_maybe_relative(&p.target, &dir),
        go_files: abs_join(&dir, &merge_slices(&p.go_files, &p.cgo_files)),
        cgo_files: abs_join(&dir, &p.cgo_files),
        uses_swig: p.cgo_files.is_empty() && !(p.swig_files.is_empty() && p.swig_cxx_files.is_empty()),
        compiled_go_files: filter_compiled_go_files(abs_join(
            &dir,
            &p.compiled_go_files,
        )),
        other_files: abs_join(&dir, &other_files(p)),
        embed_files: abs_join(&dir, &p.embed_files),
        embed_patterns: abs_join(&dir, &p.embed_patterns),
        ignored_files: abs_join(
            &dir,
            &merge_slices(&p.ignored_go_files, &p.ignored_other_files),
        ),
        for_test: p.for_test.clone(),
        deps: p.deps.iter().map(|d| Arc::from(d.as_str())).collect(),
        module: p.module.as_ref().map(json_module_to_module),
        ..Package::default()
    };

    if p.export.is_empty() {
        pkg.export_file = PathBuf::new();
    } else if Path::new(&p.export).is_absolute() {
        pkg.export_file = PathBuf::from(&p.export);
    } else {
        pkg.export_file = dir.join(&p.export);
    }

    if let Some(space) = pkg.id.find(' ') {
        pkg.pkg_path = pkg.id[..space].to_string();
    } else {
        pkg.pkg_path = pkg.id.clone();
    }

    if pkg.pkg_path == "unsafe" {
        pkg.compiled_go_files.clear();
    } else if pkg.compiled_go_files.is_empty() {
        pkg.compiled_go_files = pkg.go_files.clone();
    }

    if let Some(err) = &p.error {
        pkg.errors.push(list_error(err));
    }

    pkg.imports = build_import_stubs(&p.imports, &p.import_map);

    let _ = cfg;
    Ok(pkg)
}

fn list_error(err: &JsonPackageError) -> Error {
    Error { pos: err.pos.clone(), msg: list_error_message(err), kind: ErrorKind::List }
}

/// The `Msg` x/tools gives a `go list` package error (`golist.go`, x/tools
/// v0.52): the text trimmed (golang.org/issue/32363), and for an import cycle
/// the import stack appended, with each entry's ` (test)` suffix removed
/// (golang/go#38826). v0.50 appended the stack only to the non-test form, so
/// `import cycle not allowed in test` went out bare under golangci-lint 2.12.
fn list_error_message(err: &JsonPackageError) -> String {
    let msg = err.err.trim();
    if (msg == "import cycle not allowed" || msg == "import cycle not allowed in test")
        && !err.import_stack.is_empty()
    {
        let stack: Vec<&str> = err
            .import_stack
            .iter()
            .map(|s| s.strip_suffix(" (test)").unwrap_or(s))
            .collect();
        // `fmt.Sprintf("%v", []string)` — elements joined by one space.
        return format!("{msg}: import stack: [{}]", stack.join(" "));
    }
    msg.to_string()
}

fn json_module_to_module(m: &JsonModule) -> Module {
    Module {
        path: m.path.clone(),
        version: m.version.clone().unwrap_or_default(),
        replace: m.replace.as_ref().map(|r| Box::new(json_module_to_module(r))),
        main: m.main,
        indirect: m.indirect,
        dir: PathBuf::from(m.dir.as_deref().unwrap_or_default()),
        go_mod: PathBuf::from(m.go_mod.as_deref().unwrap_or_default()),
        go_version: m.go_version.clone().unwrap_or_default(),
        error: m.error.as_ref().map(|e| ModuleError {
            err: e.err.clone(),
        }),
    }
}

fn build_import_stubs(
    imports: &[String],
    import_map: &HashMap<String, String>,
) -> std::collections::HashMap<String, Arc<Package>> {
    let mut ids: HashMap<String, bool> = imports.iter().map(|id| (id.clone(), true)).collect();
    let mut out = std::collections::HashMap::new();
    for (path, id) in import_map {
        out.insert(
            path.clone(),
            Arc::new(Package {
                id: id.clone(),
                ..Package::default()
            }),
        );
        ids.remove(id);
    }
    for id in ids.keys() {
        if id == "C" {
            continue;
        }
        out.insert(
            id.clone(),
            Arc::new(Package {
                id: id.clone(),
                ..Package::default()
            }),
        );
    }
    out
}

fn golist_args(cfg: &Config, patterns: &[String], go_version: u32) -> Vec<String> {
    let mode = cfg.effective_mode();
    const FIND_FLAGS: LoadMode = LoadMode(
        LoadMode::NEED_IMPORTS.0
            | LoadMode::NEED_TYPES.0
            | LoadMode::NEED_SYNTAX.0
            | LoadMode::NEED_TYPES_INFO.0,
    );

    let wants_compiled = mode.contains(LoadMode::NEED_COMPILED_GO_FILES)
        || mode.contains(LoadMode::NEED_SYNTAX)
        || mode.contains(LoadMode::NEED_TYPES)
        || mode.contains(LoadMode::NEED_TYPES_INFO)
        || mode.contains(LoadMode::NEED_TYPES_SIZES);

    // guff-lint spells `-tags` apart from its value only for a list cmd/go may
    // refuse. The comma in `a,b c` is refused by the builder, which `go list`
    // creates for `-compiled` and `-export` alone.
    let checks_tags = cfg.build_flags.iter().any(|f| f == "-tags");

    let mut args = vec![
        "list".to_string(),
        "-e".to_string(),
        json_flag(cfg, go_version),
        format!("-compiled={}", wants_compiled && (checks_tags || !defers_compiled(cfg))),
        format!("-test={}", cfg.tests),
        format!("-export={}", uses_export_data(cfg)),
        format!("-deps={}", mode.contains(LoadMode::NEED_IMPORTS)),
        format!(
            "-find={}",
            !cfg.tests && (mode & FIND_FLAGS) == LoadMode::empty() && !uses_export_data(cfg)
        ),
    ];

    if go_version >= 21 {
        args.push("-pgo=off".to_string());
    }

    args.extend(cfg.build_flags.clone());
    args.push("--".to_string());
    if patterns.is_empty() {
        args.push(".".to_string());
    } else {
        args.extend(patterns.iter().cloned());
    }
    args
}

/// Every JSON field [`JsonPackage`] decodes.
///
/// Kept in sync with that struct by `json_flag_requests_every_decoded_field`,
/// which fails the build's test run if a `#[serde(rename)]` is added there and
/// not here.
const DESERIALIZED_FIELDS: &[&str] = &[
    "ImportPath",
    "Dir",
    "Name",
    "Target",
    "Export",
    "GoFiles",
    "CompiledGoFiles",
    "IgnoredGoFiles",
    "IgnoredOtherFiles",
    "EmbedPatterns",
    "EmbedFiles",
    "CFiles",
    "CgoFiles",
    "CXXFiles",
    "MFiles",
    "HFiles",
    "FFiles",
    "SFiles",
    "SwigFiles",
    "SwigCXXFiles",
    "SysoFiles",
    "Imports",
    "ImportMap",
    "Deps",
    "Module",
    "ForTest",
    "DepOnly",
    "Standard",
    "Error",
];

fn json_flag(cfg: &Config, go_version: u32) -> String {
    if go_version < 19 {
        return "-json".to_string();
    }

    let mode = cfg.effective_mode();
    let mut fields = Vec::new();
    let mut added = HashMap::<String, bool>::default();
    let mut add = |list: &[&str]| {
        for f in list {
            if !added.contains_key(*f) {
                added.insert((*f).to_string(), true);
                fields.push((*f).to_string());
            }
        }
    };

    // Everything `JsonPackage` decodes, unconditionally.
    //
    // The mode-driven additions below mirror golangci-lint and decide what
    // `go list` should *compute*. They are not a safe answer to what guff
    // *reads*: `json_package_to_package` fills `for_test`, `target`, the embed
    // lists and the `other_files` group regardless of `LoadMode`, and
    // `guff-analysis`'s `Pass` reads `other_files` / `ignored_files`. Under a
    // bare `-json` that mismatch is invisible because every field is present;
    // under `-json=<fields>` an omission turns into a silently empty vector and
    // a findings change nobody can trace back to here.
    //
    // `EmbedFiles` is the exception, because asking for it is not free of
    // effect: it is what makes `go list` resolve the `//go:embed` patterns
    // outside test files, and so report one that matches nothing
    // (`SuppressEmbedFiles` in cmd/go's `list.go`). golangci-lint never asks
    // for it. It gets that error from `-export`, which guff does not pass, so
    // ask only when golangci-lint would have passed it.
    let resolves_embeds =
        cfg.upstream_export_data || mode.contains(LoadMode::NEED_EMBED_FILES);
    let decoded: Vec<&str> = DESERIALIZED_FIELDS
        .iter()
        .copied()
        .filter(|f| *f != "EmbedFiles" || resolves_embeds)
        .collect();
    add(&decoded);
    if cfg.dep_source {
        // Needed to classify stdlib (resolved via export data) vs third-party
        // (type-checked from source) in the hybrid source mode.
        add(&["Standard"]);
    }
    if mode.contains(LoadMode::NEED_FILES)
        || mode.contains(LoadMode::NEED_TYPES)
        || mode.contains(LoadMode::NEED_TYPES_INFO)
    {
        add(&[
            "Dir",
            "GoFiles",
            "IgnoredGoFiles",
            "IgnoredOtherFiles",
            "CFiles",
            "CgoFiles",
            "CXXFiles",
            "MFiles",
            "HFiles",
            "FFiles",
            "SFiles",
            "SwigFiles",
            "SwigCXXFiles",
            "SysoFiles",
        ]);
        if cfg.tests {
            add(&["TestGoFiles", "XTestGoFiles"]);
        }
    }
    if mode.contains(LoadMode::NEED_TYPES) || mode.contains(LoadMode::NEED_TYPES_INFO) {
        add(&["Dir", "CompiledGoFiles"]);
    }
    if mode.contains(LoadMode::NEED_COMPILED_GO_FILES) {
        add(&["Dir", "CompiledGoFiles", "Export"]);
    }
    if mode.contains(LoadMode::NEED_IMPORTS) {
        add(&["DepOnly", "Imports", "ImportMap"]);
        if cfg.tests {
            add(&["TestImports", "XTestImports"]);
        }
    }
    if mode.contains(LoadMode::NEED_DEPS) {
        add(&["DepOnly", "Deps"]);
    }
    if uses_export_data(cfg) {
        add(&["Dir", "Export"]);
    }
    if mode.contains(LoadMode::NEED_FOR_TEST) {
        add(&["ForTest"]);
    }
    if mode.contains(LoadMode::NEED_MODULE) {
        add(&["Module"]);
    }
    if mode.contains(LoadMode::NEED_EMBED_FILES) {
        add(&["EmbedFiles"]);
    }
    if mode.contains(LoadMode::NEED_EMBED_PATTERNS) {
        add(&["EmbedPatterns"]);
    }
    if mode.contains(LoadMode::NEED_TARGET) {
        add(&["Target"]);
    }

    format!("-json={}", fields.join(","))
}

/// Whether `CompiledGoFiles` is resolved by a second, cgo-restricted `go list`
/// instead of by `-compiled=true` on the main call (PERF_TASKS_V2 C-3a).
///
/// `-compiled=true` makes cmd/go build the action graph for **every** package
/// in the answer, which measured 0.39s of the main call's 0.90s on prometheus
/// `./...` — and it is not cgo work (`CGO_ENABLED=0` costs the same). What it
/// buys is almost nothing: `CompiledGoFiles == GoFiles` for 1527 of those 1530
/// packages. The three exceptions are `unsafe` (already special-cased in
/// [`json_package_to_package`]) and the two packages holding `CgoFiles`.
///
/// So run the main call with `-compiled=false`, let the existing
/// empty-`CompiledGoFiles` fallback fill in `GoFiles`, and ask a second
/// `go list -compiled=true` about the cgo/SWIG packages only — a set the
/// first call's own `CgoFiles`/`SwigFiles` output identifies.
///
/// Only for the hybrid source mode: the export path passes `-export=true`,
/// which builds the action graph regardless, so deferring would add a
/// subprocess and save nothing.
fn defers_compiled(cfg: &Config) -> bool {
    cfg.dep_source
}

/// Packages whose `CompiledGoFiles` cannot be derived from `GoFiles`.
///
/// Test-variant ids (`pkg [pkg.test]`) are excluded: they are not valid
/// `go list` arguments and would abort the whole batch.
///
/// A cgo dependency whose API does not depend on cgo is left out
/// ([`crate::cgo_api`]); a SWIG one never is, its Go files being generated.
fn needs_compiled_query(
    cfg: &Config,
    seen: &HashMap<String, JsonPackage>,
    roots: &[String],
    packages: &[Arc<Package>],
) -> Vec<String> {
    let has_swig = |p: &JsonPackage| !p.swig_files.is_empty() || !p.swig_cxx_files.is_empty();
    let (mut out, mut cgo): (Vec<String>, Vec<String>) = seen
        .values()
        .filter(|p| {
            (!p.cgo_files.is_empty() || has_swig(p))
                && p.error.is_none()
                && !p.import_path.contains(' ')
        })
        .map(|p| p.import_path.clone())
        .partition(|path| has_swig(&seen[path]));
    crate::cgo_api::drop_unneeded(cfg, &mut cgo, roots, packages);
    out.append(&mut cgo);
    out.sort();
    out
}

pub(crate) fn uses_export_data(cfg: &Config) -> bool {
    // Source mode resolves dependency types by type-checking source, so `go list`
    // must not build export data (`-export`) — that build is the cold-path cost
    // this mode exists to avoid.
    if cfg.dep_source {
        return false;
    }
    let mode = cfg.effective_mode();
    mode.contains(LoadMode::NEED_EXPORT_FILE)
        || (mode.contains(LoadMode::NEED_TYPES) && !mode.contains(LoadMode::NEED_DEPS))
}

/// Whether hybrid mode should still fetch stdlib `.a` paths via `go list -export`.
///
/// **Default: no** (C-3d). Stdlib is type-checked from GOROOT source and persisted
/// as seed overlays. Set `GUFF_STDLIB_SOURCE=0` / `false` / `off` / `export` to
/// restore the legacy export-data path (debugging / A/B).
pub fn stdlib_export_requested() -> bool {
    match std::env::var("GUFF_STDLIB_SOURCE") {
        Ok(v) => matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "off" | "no" | "export"
        ),
        // Unset → source (default ON for C-3d).
        Err(_) => false,
    }
}

/// True when stdlib is type-checked from source (the default after C-3d).
pub fn stdlib_from_source_env() -> bool {
    !stdlib_export_requested()
}

/// go/packages' `determineRootDirs`: absolute directories that can hold code,
/// with the import path prefix each maps to. In module mode (`GOMOD` set,
/// `/dev/null` included) these are the main modules and replaced modules of
/// `go list -m -json all` — or of `go list -m -json` when `all` fails (outside
/// a module, `-mod=vendor`) in a syntax-only load
/// ([`Config::upstream_export_data`]); in GOPATH mode, each `$GOPATH/src` with an empty
/// prefix. Only asked for when an absolute-path argument has no package, so
/// `./...` runs never pay for it.
///
/// Where upstream fails the whole load (`go env` or both `go list -m` calls
/// failing), guff keeps the absolute path: the main `go list` already
/// succeeded with the same environment, so neither happens in practice.
fn determine_root_dirs(cfg: &Config) -> Vec<(PathBuf, String)> {
    let Ok(env_json) = invoke_go(cfg, &["env".into(), "-json".into(), "GOMOD".into(), "GOPATH".into()])
    else {
        return Vec::new();
    };
    let Ok(env) = serde_json::from_str::<HashMap<String, String>>(&env_json) else {
        return Vec::new();
    };
    if env.get("GOMOD").is_some_and(|m| !m.is_empty()) {
        root_dirs_modules(cfg)
    } else {
        let gopath = env.get("GOPATH").map(String::as_str).unwrap_or("");
        root_dirs_gopath(gopath)
    }
}

fn root_dirs_modules(cfg: &Config) -> Vec<(PathBuf, String)> {
    let list_m = |all: bool| {
        let mut args = vec!["list".to_string()];
        args.extend(cfg.build_flags.iter().cloned());
        args.extend(["-m".to_string(), "-json".to_string()]);
        if all {
            args.push("all".to_string());
        }
        invoke_go(cfg, &args)
    };
    let out = match list_m(true) {
        Ok(out) => out,
        // go/packages' `invokeGo` returns a failed `go list`'s stdout as a
        // success when the load uses export data, so the fallback is only
        // taken by a syntax-only load (`-mod=vendor`: no rename upstream
        // unless every linter is syntax-only). guff drops that stdout, which
        // is empty in the `-mod=vendor` case.
        Err(_) if cfg.upstream_export_data => return Vec::new(),
        Err(_) => match list_m(false) {
            Ok(out) => out,
            Err(_) => return Vec::new(),
        },
    };
    let mut roots: Vec<(PathBuf, String)> = Vec::new();
    for item in serde_json::Deserializer::from_str(&out).into_iter::<JsonModule>() {
        let Ok(m) = item else {
            return Vec::new();
        };
        let Some(dir) = m.dir.filter(|d| !d.is_empty()) else {
            continue;
        };
        if m.path.is_empty() {
            continue;
        }
        if m.main || m.replace.as_ref().is_some_and(|r| !r.path.is_empty()) {
            let abs = path_from_maybe_relative(&dir, &cfg.dir);
            // A Go map keyed by directory: a later module with the same
            // directory replaces the earlier one.
            roots.retain(|(d, _)| *d != abs);
            roots.push((abs, m.path));
        }
    }
    roots
}

fn root_dirs_gopath(gopath: &str) -> Vec<(PathBuf, String)> {
    std::env::split_paths(gopath)
        .filter_map(|d| std::path::absolute(d).ok())
        .map(|d| (d.join("src"), String::new()))
        .collect()
}

/// go/packages' `getPkgPath`: the package path of the absolute directory
/// `dir` under the most specific root (longest directory, ties broken
/// lexically). Containment is lexical — `filepath.Rel` plus `IsLocal`, no
/// symlink resolution — so `/private/var/…` is not inside `/var/…`.
fn pkg_path_in_roots(roots: &[(PathBuf, String)], dir: &Path) -> Option<String> {
    let mut best: Option<(&Path, &str, PathBuf)> = None;
    for (rdir, rpath) in roots {
        let Ok(rel) = dir.strip_prefix(rdir) else {
            continue;
        };
        let better = match &best {
            None => true,
            Some((b, _, _)) => {
                let (rl, bl) = (rdir.as_os_str().len(), b.as_os_str().len());
                rl > bl || rl == bl && rdir.as_os_str() < b.as_os_str()
            }
        };
        if better {
            best = Some((rdir, rpath, rel.to_path_buf()));
        }
    }
    let (_, rpath, rel) = best?;
    let rel = rel.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/");
    // `path.Join(rpath, rel)`, where `filepath.Rel` says `.` for the root itself.
    Some(match (rpath.is_empty(), rel.is_empty()) {
        (true, true) => ".".to_string(),
        (false, true) => rpath.to_string(),
        (true, false) => rel,
        (false, false) => format!("{rpath}/{rel}"),
    })
}

fn invoke_go(cfg: &Config, args: &[String]) -> Result<String, GoListError> {
    let mut cmd = Command::new("go");
    if !cfg.dir.as_os_str().is_empty() {
        cmd.current_dir(&cfg.dir);
    }
    cmd.args(args);
    let mut env = parse_env(&cfg.resolved_env());
    ensure_gocache(&mut env);
    cmd.envs(env);
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());

    let output = cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            GoListError::GoNotFound(e.to_string())
        } else {
            GoListError::GoNotFound(e.to_string())
        }
    })?;

    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    if !output.status.success() {
        return Err(GoListError::CommandFailed {
            status: go_exit_error(&output.status),
            stderr,
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// `(*exec.ExitError).Error()`: `exit status 1`, or `signal: killed`.
fn go_exit_error(status: &std::process::ExitStatus) -> String {
    if let Some(code) = status.code() {
        return format!("exit status {code}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return format!("signal: {}", signal_name(sig));
        }
    }
    status.to_string()
}

/// The names `syscall.Signal.String()` prints for the signals that end a
/// `go list` in practice; others keep the number.
#[cfg(unix)]
fn signal_name(sig: i32) -> String {
    match sig {
        2 => "interrupt".into(),
        6 => "abort trap".into(),
        9 => "killed".into(),
        11 => "segmentation fault".into(),
        15 => "terminated".into(),
        n => format!("signal {n}"),
    }
}

/// Ensure `GOCACHE` is set for `go list` so export/cgo artifacts land in a
/// known directory (PL07). Prefer an existing env value; otherwise use the
/// same default Go would pick (`$XDG_CACHE_HOME/go-build` / platform cache).
fn ensure_gocache(env: &mut Vec<(String, String)>) {
    if env.iter().any(|(k, _)| k == "GOCACHE") {
        return;
    }
    if let Ok(v) = std::env::var("GOCACHE") {
        if !v.is_empty() {
            env.push(("GOCACHE".into(), v));
            return;
        }
    }
    if let Some(dir) = default_gocache_path() {
        env.push(("GOCACHE".into(), dir.to_string_lossy().into_owned()));
    }
}

fn default_gocache_path() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_CACHE_HOME") {
        if !xdg.is_empty() {
            return Some(PathBuf::from(xdg).join("go-build"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        return std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join("Library/Caches/go-build"));
    }
    #[cfg(target_os = "windows")]
    {
        return std::env::var_os("LOCALAPPDATA").map(|h| PathBuf::from(h).join("go-build"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache/go-build"));
    }
    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

fn parse_env(env: &[String]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for entry in env {
        if let Some((k, v)) = entry.split_once('=') {
            out.push((k.to_string(), v.to_string()));
        }
    }
    out
}

fn abs_join(dir: &Path, files: &[String]) -> Vec<PathBuf> {
    files
        .iter()
        .map(|f| {
            let p = Path::new(f);
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                dir.join(p)
            }
        })
        .collect()
}

fn path_from_maybe_relative(path: &str, dir: &Path) -> PathBuf {
    if path.is_empty() {
        return PathBuf::new();
    }
    let p = Path::new(path);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        dir.join(p)
    }
}

fn filter_compiled_go_files(files: Vec<PathBuf>) -> Vec<PathBuf> {
    files
        .into_iter()
        .filter(|f| {
            match f.extension().and_then(|s| s.to_str()) {
                Some("go") => true,
                None => true, // cgo-processed cache file
                Some(_) => false,
            }
        })
        .collect()
}

fn merge_slices(a: &[String], b: &[String]) -> Vec<String> {
    let mut out = a.to_vec();
    out.extend_from_slice(b);
    out
}

fn other_files(p: &JsonPackage) -> Vec<String> {
    let mut out = Vec::new();
    for slice in [
        &p.c_files,
        &p.cxx_files,
        &p.m_files,
        &p.h_files,
        &p.f_files,
        &p.s_files,
        &p.swig_files,
        &p.swig_cxx_files,
        &p.syso_files,
    ] {
        out.extend_from_slice(slice);
    }
    out
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
struct JsonPackage {
    // Absent on the one entry `go list -e` prints for an argument it rejects
    // before loading anything (`named files must be .go files: ./dir` for
    // `a.go ./dir`). go/packages turns that entry into its load error, which
    // `golist_driver` does too — but only if the entry decodes at all.
    #[serde(default, rename = "ImportPath")]
    import_path: String,
    #[serde(default, rename = "Dir")]
    dir: String,
    #[serde(default, rename = "Name")]
    name: String,
    #[serde(default, rename = "Target")]
    target: String,
    #[serde(default, rename = "Export")]
    export: String,
    #[serde(default, rename = "GoFiles")]
    go_files: Vec<String>,
    #[serde(default, rename = "CompiledGoFiles")]
    compiled_go_files: Vec<String>,
    #[serde(default, rename = "IgnoredGoFiles")]
    ignored_go_files: Vec<String>,
    #[serde(default, rename = "IgnoredOtherFiles")]
    ignored_other_files: Vec<String>,
    #[serde(default, rename = "EmbedPatterns")]
    embed_patterns: Vec<String>,
    #[serde(default, rename = "EmbedFiles")]
    embed_files: Vec<String>,
    #[serde(default, rename = "CFiles")]
    c_files: Vec<String>,
    #[serde(default, rename = "CgoFiles")]
    cgo_files: Vec<String>,
    #[serde(default, rename = "CXXFiles")]
    cxx_files: Vec<String>,
    #[serde(default, rename = "MFiles")]
    m_files: Vec<String>,
    #[serde(default, rename = "HFiles")]
    h_files: Vec<String>,
    #[serde(default, rename = "FFiles")]
    f_files: Vec<String>,
    #[serde(default, rename = "SFiles")]
    s_files: Vec<String>,
    #[serde(default, rename = "SwigFiles")]
    swig_files: Vec<String>,
    #[serde(default, rename = "SwigCXXFiles")]
    swig_cxx_files: Vec<String>,
    #[serde(default, rename = "SysoFiles")]
    syso_files: Vec<String>,
    #[serde(default, rename = "Imports")]
    imports: Vec<String>,
    #[serde(default, rename = "ImportMap")]
    import_map: HashMap<String, String>,
    #[serde(default, rename = "Deps")]
    deps: Vec<String>,
    #[serde(default, rename = "Module")]
    module: Option<JsonModule>,
    #[serde(default, rename = "ForTest")]
    for_test: String,
    #[serde(default, rename = "DepOnly")]
    dep_only: bool,
    #[serde(default, rename = "Standard")]
    standard: bool,
    #[serde(default, rename = "Error")]
    error: Option<JsonPackageError>,
}

/// Minimal shape for the second `go list -export` call used by hybrid source
/// mode ([`Config::dep_source`]) for stdlib and warm-GOCACHE third-party reuse.
#[derive(Debug, Clone, Deserialize)]
struct JsonExport {
    #[serde(rename = "ImportPath")]
    import_path: String,
    #[serde(default, rename = "Export")]
    export: String,
}

/// Minimal shape for the cgo/SWIG-restricted `go list -compiled=true` (C-3a).
#[derive(Debug, Clone, Deserialize)]
struct JsonCompiled {
    #[serde(rename = "ImportPath")]
    import_path: String,
    #[serde(default, rename = "Dir")]
    dir: String,
    #[serde(default, rename = "CompiledGoFiles")]
    compiled_go_files: Vec<String>,
    #[serde(default, rename = "Error")]
    error: Option<JsonPackageError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct JsonModule {
    #[serde(rename = "Path")]
    path: String,
    #[serde(default, rename = "Version")]
    version: Option<String>,
    #[serde(default, rename = "Replace")]
    replace: Option<Box<JsonModule>>,
    #[serde(default, rename = "Main")]
    main: bool,
    #[serde(default, rename = "Indirect")]
    indirect: bool,
    #[serde(default, rename = "Dir")]
    dir: Option<String>,
    #[serde(default, rename = "GoMod")]
    go_mod: Option<String>,
    #[serde(default, rename = "GoVersion")]
    go_version: Option<String>,
    #[serde(default, rename = "Error")]
    error: Option<JsonModuleError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct JsonModuleError {
    #[serde(rename = "Err")]
    err: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct JsonPackageError {
    #[serde(default, rename = "ImportStack")]
    import_stack: Vec<String>,
    #[serde(default, rename = "Pos")]
    pos: String,
    #[serde(rename = "Err")]
    err: String,
}

/// Returns true when a `go` binary is present on PATH.
///
/// A plain `stat` is enough: spawning `go version` costs ~0.07s and is not a
/// stronger signal than "the binary exists" for driver selection — a broken
/// toolchain still fails at the first real `go list`.
pub fn go_available() -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(guff_build::go_binary_name());
        if candidate.is_file() {
            return true;
        }
    }
    false
}

/// Canonicalize a local pattern the way golangci-lint does.
pub fn normalize_pattern(pattern: &str) -> String {
    let p = Path::new(pattern);
    if pattern.starts_with('.') || p.has_root() || starts_with_drive_letter(pattern) {
        pattern.to_string()
    } else {
        format!(".{}{pattern}", std::path::MAIN_SEPARATOR)
    }
}

fn starts_with_drive_letter(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_pattern_adds_dot_slash_for_bare_name() {
        assert_eq!(
            normalize_pattern("foo"),
            format!(".{}foo", std::path::MAIN_SEPARATOR)
        );
    }

    #[test]
    fn list_error_message_appends_the_import_stack_like_x_tools_v052() {
        let mk = |err: &str, stack: &[&str]| JsonPackageError {
            import_stack: stack.iter().map(|s| s.to_string()).collect(),
            pos: String::new(),
            err: err.into(),
        };
        // `go list` output for a <-> b, a self-import, and `b_test` importing
        // `a` which imports `b` (stack entries as cmd/go prints them).
        assert_eq!(
            list_error_message(&mk("import cycle not allowed", &["ex/a", "ex/b", "ex/a"])),
            "import cycle not allowed: import stack: [ex/a ex/b ex/a]"
        );
        assert_eq!(
            list_error_message(&mk("import cycle not allowed", &["ex/a", "ex/a"])),
            "import cycle not allowed: import stack: [ex/a ex/a]"
        );
        assert_eq!(
            list_error_message(&mk(
                "import cycle not allowed in test",
                &["ex/b (test)", "ex/a", "ex/b (test)"]
            )),
            "import cycle not allowed in test: import stack: [ex/b ex/a ex/b]"
        );
        // No stack: left alone. Other errors are only trimmed.
        assert_eq!(
            list_error_message(&mk("import cycle not allowed", &[])),
            "import cycle not allowed"
        );
        assert_eq!(
            list_error_message(&mk(" pattern x: no matching files found\n", &["ex/a"])),
            "pattern x: no matching files found"
        );
    }

    #[test]
    fn normalize_pattern_keeps_dot_relative() {
        assert_eq!(normalize_pattern("./foo"), "./foo");
    }

    /// A package with a test variant, as `go list -test` reports the pair.
    fn cgo_pair() -> (Vec<Arc<Package>>, HashMap<String, Vec<String>>) {
        let mk = |id: &str| {
            Arc::new(Package {
                id: id.to_string(),
                pkg_path: "example.com/p".to_string(),
                ..Package::default()
            })
        };
        let packages = vec![mk("example.com/p"), mk("example.com/p [example.com/p.test]")];
        let mut compiled: HashMap<String, Vec<String>> = HashMap::default();
        compiled.insert(
            "example.com/p".to_string(),
            vec!["/tmp/a.go".to_string(), "/tmp/_cgo_gotypes.go".to_string()],
        );
        compiled.insert(
            "example.com/p [example.com/p.test]".to_string(),
            vec![
                "/tmp/a.go".to_string(),
                "/tmp/a_test.go".to_string(),
                "/tmp/_cgo_gotypes.go".to_string(),
            ],
        );
        (packages, compiled)
    }

    /// The variant must take its own entry, not the production one. `pkg_path`
    /// is equal for both, so matching on it first would hand `p [p.test]` a
    /// file list with no `_test.go` in it — which is what silently dropped the
    /// in-package test half of every cgo package (beats, 2026-09-20).
    #[test]
    fn a_test_variant_takes_its_own_compiled_files() {
        let (mut packages, compiled) = cgo_pair();
        assert_eq!(attach_compiled_files(&mut packages, &compiled), 2);
        let variant = packages
            .iter()
            .find(|p| p.id.contains(".test]"))
            .expect("the variant");
        assert!(
            variant
                .compiled_go_files
                .iter()
                .any(|f| f.file_name().is_some_and(|n| n == "a_test.go")),
            "variant files: {:?}",
            variant.compiled_go_files
        );
        let production = packages
            .iter()
            .find(|p| !p.id.contains(".test]"))
            .expect("the production package");
        assert!(
            production
                .compiled_go_files
                .iter()
                .all(|f| f.file_name().is_some_and(|n| n != "a_test.go")),
            "production files: {:?}",
            production.compiled_go_files
        );
    }

    /// The `pkg_path` fallback stays for ids the query did not answer for —
    /// that is how a package whose id is not its import path gets anything at
    /// all — but it must only fire when the id is absent.
    #[test]
    fn the_pkg_path_fallback_only_fires_without_an_id_entry() {
        let (mut packages, mut compiled) = cgo_pair();
        compiled.remove("example.com/p [example.com/p.test]");
        assert_eq!(attach_compiled_files(&mut packages, &compiled), 2);
        let variant = packages
            .iter()
            .find(|p| p.id.contains(".test]"))
            .expect("the variant");
        assert_eq!(variant.compiled_go_files.len(), 2, "fell back to production");
    }

    /// The query that fills that map has to ask for the variant. Without
    /// `-test`, `go list` answers for `example.com/p` alone and the map above
    /// can never have the key the first test relies on.
    #[test]
    fn the_compiled_files_query_asks_for_test_variants() {
        let args = compiled_files_args(&["example.com/p".to_string()], &[]);
        assert!(args.contains(&"-test".to_string()), "args: {args:?}");
        assert!(args.contains(&"-compiled=true".to_string()), "args: {args:?}");
        assert!(args.contains(&"-e".to_string()), "args: {args:?}");
        // The paths come last, after `--`, so a path starting with `-` cannot
        // be read as a flag.
        assert_eq!(args[args.len() - 2], "--");
        assert_eq!(args[args.len() - 1], "example.com/p");
    }

    /// Extract the `#[serde(rename = "…")]` names of one struct in this file.
    fn serde_renames_of(struct_name: &str) -> Vec<String> {
        let src = include_str!("golist.rs");
        let start = src
            .find(&format!("struct {struct_name} {{"))
            .unwrap_or_else(|| panic!("{struct_name} not found"));
        let body = &src[start..];
        let end = body.find("\n}").expect("struct end");
        body[..end]
            .match_indices("rename = \"")
            .map(|(i, m)| {
                let rest = &body[i + m.len()..];
                rest[..rest.find('"').expect("closing quote")].to_string()
            })
            .collect()
    }

    /// `-json=<fields>` only asks for what we list, but `json_package_to_package`
    /// reads whatever `JsonPackage` can decode. A field added to the struct and
    /// not to `DESERIALIZED_FIELDS` would deserialize to its default forever,
    /// which no type error and no compiler warning would catch.
    #[test]
    fn json_flag_requests_every_decoded_field() {
        let decoded = serde_renames_of("JsonPackage");
        assert!(
            decoded.len() > 20,
            "extraction looks broken, got {decoded:?}"
        );
        let requested: HashSet<&str> =
            DESERIALIZED_FIELDS.iter().copied().collect();
        let missing: Vec<&String> = decoded
            .iter()
            .filter(|f| !requested.contains(f.as_str()))
            .collect();
        assert!(
            missing.is_empty(),
            "JsonPackage decodes {missing:?} but json_flag never asks go list \
             for them; add them to DESERIALIZED_FIELDS"
        );

        let decoded_set: HashSet<&str> =
            decoded.iter().map(String::as_str).collect();
        let stale: Vec<&&str> = DESERIALIZED_FIELDS
            .iter()
            .filter(|f| !decoded_set.contains(**f))
            .collect();
        assert!(
            stale.is_empty(),
            "DESERIALIZED_FIELDS lists {stale:?}, which JsonPackage no longer decodes"
        );
    }

    #[test]
    fn json_flag_selects_fields_from_go_119() {
        let cfg = Config {
            mode: LoadMode::LOAD_ALL_SYNTAX,
            ..Config::default()
        };
        // Pre-1.19 toolchains have no field selection; asking for one would
        // make `go list` treat it as a pattern.
        assert_eq!(json_flag(&cfg, 18), "-json");
        let flag = json_flag(&cfg, 26);
        assert!(flag.starts_with("-json="));
        for f in DESERIALIZED_FIELDS {
            assert!(flag.contains(f), "{flag} is missing {f}");
        }
    }

    /// Naming `EmbedFiles` makes `go list` report a production `//go:embed`
    /// that matches nothing, which golangci-lint only sees with `-export`.
    #[test]
    fn json_flag_leaves_embed_files_out_of_a_load_without_export_data() {
        let asks = |cfg: &Config| {
            json_flag(cfg, 26)
                .trim_start_matches("-json=")
                .split(',')
                .any(|f| f == "EmbedFiles")
        };
        let mut cfg = Config {
            mode: LoadMode::NEED_FILES,
            upstream_export_data: false,
            ..Config::default()
        };
        assert!(!asks(&cfg));
        cfg.upstream_export_data = true;
        assert!(asks(&cfg));
        cfg.upstream_export_data = false;
        cfg.mode = LoadMode::NEED_FILES | LoadMode::NEED_EMBED_FILES;
        assert!(asks(&cfg));
    }

    #[test]
    fn dep_source_defers_compiled_to_the_cgo_query() {
        let hybrid = Config {
            mode: LoadMode::NEED_COMPILED_GO_FILES,
            dep_source: true,
            ..Config::default()
        };
        assert!(golist_args(&hybrid, &[], 26).contains(&"-compiled=false".to_string()));

        // The export path builds the action graph anyway, so deferring there
        // would buy a subprocess and no time.
        let export = Config {
            dep_source: false,
            ..hybrid
        };
        assert!(golist_args(&export, &[], 26).contains(&"-compiled=true".to_string()));
    }

    #[test]
    fn needs_compiled_query_selects_only_cgo_and_swig() {
        let pkg = |path: &str, cgo: &[&str], swig: &[&str]| JsonPackage {
            import_path: path.to_string(),
            cgo_files: cgo.iter().map(|s| (*s).to_string()).collect(),
            swig_files: swig.iter().map(|s| (*s).to_string()).collect(),
            ..JsonPackage::default()
        };
        let mut seen = HashMap::default();
        for p in [
            pkg("plain", &[], &[]),
            pkg("withcgo", &["c.go"], &[]),
            pkg("withswig", &[], &["s.swig"]),
            // Test variants are not valid `go list` arguments.
            pkg("withcgo [withcgo.test]", &["c.go"], &[]),
        ] {
            seen.insert(p.import_path.clone(), p);
        }
        assert_eq!(
            needs_compiled_query(&Config::default(), &seen, &[], &[]),
            vec!["withcgo".to_string(), "withswig".to_string()]
        );
    }

    #[test]
    fn compiled_files_cache_roundtrips_and_rejects_unresolvable_paths() {
        let tmp = std::env::temp_dir().join(format!(
            "guff-compiled-files-{}-{:?}",
            std::process::id(),
            std::thread::current().id(),
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("mkdir");
        let path = tmp.join("compiled.json");

        let src = tmp.join("a.go");
        let generated = tmp.join("_cgo_gotypes.go");
        std::fs::write(&src, b"package a").expect("a.go");
        std::fs::write(&generated, b"package a").expect("generated");
        let mut map = HashMap::default();
        map.insert(
            "example.com/a".to_string(),
            vec![
                src.display().to_string(),
                generated.display().to_string(),
            ],
        );

        let entry = |files: &HashMap<String, Vec<String>>| CompiledFilesEntry {
            files: files.clone(),
            sources: Vec::new(),
        };

        store_compiled_files_cache(&path, &entry(&map));
        assert_eq!(load_compiled_files_cache(&path).as_ref(), Some(&map));

        // `go list -compiled` names a package's own sources relative to `Dir`.
        // Storing them that way makes the existence check depend on the
        // process's working directory, so the entry can never be validated —
        // which silently turns every warm run back into a subprocess.
        let mut relative = HashMap::default();
        relative.insert("example.com/a".to_string(), vec!["a.go".to_string()]);
        store_compiled_files_cache(&path, &entry(&relative));
        assert!(
            load_compiled_files_cache(&path).is_none(),
            "relative paths must not validate"
        );

        // Generated files live in GOCACHE, which is cleaned independently.
        store_compiled_files_cache(&path, &entry(&map));
        std::fs::remove_file(&generated).expect("rm generated");
        assert!(load_compiled_files_cache(&path).is_none());

        // Corrupt / empty content is a miss, never a panic.
        std::fs::write(&path, b"{\"a\": [\"/tmp/tr").expect("truncated");
        assert!(load_compiled_files_cache(&path).is_none());
        std::fs::write(&path, br#"{"files":{},"sources":[]}"#).expect("empty");
        assert!(load_compiled_files_cache(&path).is_none());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Every way the sources of a cgo package can move under a cached answer
    /// whose generated files are all still in GOCACHE.
    #[test]
    fn compiled_files_cache_misses_when_a_source_changes() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dir = tmp.path().join("a");
        std::fs::create_dir_all(dir.join("sub.go")).expect("mkdir");
        let write = |name: &str, body: &str| std::fs::write(dir.join(name), body).expect(name);
        write("a.go", "package a // 1");
        write("a.h", "int one;");
        write("README.md", "x");
        let path = tmp.path().join("compiled.json");
        let mut files = HashMap::default();
        files.insert("example.com/a".to_string(), vec![dir.join("a.go").display().to_string()]);
        let store = || {
            let sources = vec![SourceDir::snapshot(&dir).expect("snapshot")];
            store_compiled_files_cache(&path, &CompiledFilesEntry { files: files.clone(), sources });
        };
        let hit = || load_compiled_files_cache(&path).is_some();
        let set_mtime = |name: &str, secs: u64| {
            std::fs::File::options()
                .write(true)
                .open(dir.join(name))
                .and_then(|f| f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs)))
                .expect("set mtime");
        };

        set_mtime("a.go", 1_000);
        store();
        assert!(hit(), "nothing changed");
        write("README.md", "not a source");
        assert!(hit(), "a file cmd/go does not read");
        set_mtime("a.go", 2_000);
        assert!(hit(), "touched, same bytes");

        write("a.go", "package a // 2");
        set_mtime("a.go", 3_000);
        assert!(!hit(), "same size, other bytes");
        store();
        write("a.h", "int two, three;");
        assert!(!hit(), "header");
        store();
        write("a_test.go", "package a");
        assert!(!hit(), "file added");
        store();
        assert!(hit());
        std::fs::remove_file(dir.join("a_test.go")).expect("rm");
        assert!(!hit(), "file removed");
    }

    #[test]
    fn cgo_errors_go_to_the_package_and_its_variants() {
        let pkg = |id: &str, listed: Option<&str>| {
            Arc::new(Package {
                id: id.into(),
                cgo_files: vec!["x.go".into()],
                pkg_path: crate::dedup::import_path_of_id(id).into(),
                errors: listed
                    .map(|m| Error { pos: String::new(), msg: m.into(), kind: ErrorKind::List })
                    .into_iter()
                    .collect(),
                ..Package::default()
            })
        };
        let mut packages = [
            pkg("m/a", None),
            pkg("m/a [m/a.test]", None),
            pkg("m/a [m/b.test]", None),
            pkg("m/b", None),
            pkg("m/c", Some("listed")),
            pkg("m/d", None),
            pkg("command-line-arguments", None),
        ];
        let stdout = r##"{"ImportPath": "m/a", "Error": {"ImportStack": [], "Pos": "", "Err": "# m/a\nplain\n"}}
            {"ImportPath": "m/a [m/a.test]", "Error": {"Err": "# m/a\nvariant\n"}}
            {"ImportPath": "m/c", "Error": {"Err": "again"}}
            {"ImportPath": "m/d"}
            {"ImportPath": "command-line-arguments", "Error": {"Err": "# command-line-arguments\nx"}}"##;
        let mut answer = CompiledAnswer::default();
        for c in serde_json::Deserializer::from_str(stdout).into_iter::<JsonCompiled>() {
            let c = c.expect("json");
            answer.errors.extend(c.error.iter().map(|e| (c.import_path.clone(), list_error(e))));
            answer.unanswered.push(c.import_path);
        }
        attach_compiled_errors(&mut packages, &answer);
        let got: Vec<(Vec<&str>, bool)> = packages
            .iter()
            .map(|p| (p.errors.iter().map(|e| e.msg.as_str()).collect(), p.cgo_failed))
            .collect();
        assert_eq!(
            got,
            [
                (vec!["# m/a\nplain"], true),
                (vec!["# m/a\nvariant"], true),
                (vec!["# m/a\nplain"], true),
                (vec![], false),
                (vec!["listed"], false),
                // Never run, and an error golangci-lint does not show.
                (vec![], true),
                (vec![], true),
            ]
        );
        assert!(compiled_files_args(&[], &[]).iter().any(|a| a.starts_with("-json=") && a.ends_with(",Error")));
    }

    #[test]
    fn compiled_files_answer_with_a_failed_package_is_incomplete() {
        let pkg = |id: &str, dir: &str| {
            Arc::new(Package {
                id: id.into(),
                pkg_path: id.into(),
                dir: PathBuf::from(dir),
                ..Package::default()
            })
        };
        // A released GOROOT, so that `net` is a package nobody edits.
        let tmp = tempfile::tempdir().expect("tempdir");
        std::fs::write(tmp.path().join("VERSION"), "go1.27.5\n").expect("VERSION");
        let std_dir = |p: &str| tmp.path().join("src").join(p).display().to_string();
        let packages = [
            pkg("ex.com/a", "/x/a"),
            pkg("net", &std_dir("net")),
            pkg("runtime", &std_dir("runtime")),
        ];
        let query = CompiledQuery::new(vec!["ex.com/a".into(), "net".into()], &packages);
        assert_eq!(query.mutable_dirs, [PathBuf::from("/x/a")]);

        let mut map = HashMap::default();
        map.insert("ex.com/a".to_string(), vec!["/a.go".to_string()]);
        assert!(!query.is_answered_by(&map, &["net".into()]));
        map.insert("net".to_string(), vec!["/b.go".to_string()]);
        assert!(query.is_answered_by(&map, &["ex.com/a.test".into()]));
        assert!(!query.is_answered_by(&map, &["ex.com/a [ex.com/a.test]".into()]));
        assert!(!query.is_answered_by(&map, &["ex.com/a_test [ex.com/a.test]".into()]));
        assert!(query.is_answered_by(&map, &["net [net.test]".into()]));
    }

    #[test]
    fn compiled_files_key_follows_directory_and_cgo_settings() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let goenv = tmp.path().join("goenv");
        let key = |dir: &str, env: &[&str]| {
            let pkg = Arc::new(Package {
                id: "ex.com/a".into(),
                pkg_path: "ex.com/a".into(),
                dir: PathBuf::from(dir),
                ..Package::default()
            });
            let mut env: Vec<String> = env.iter().map(|e| e.to_string()).collect();
            env.push(format!("GOENV={}", goenv.display()));
            let cfg = Config {
                dir: tmp.path().to_path_buf(),
                env: Some(env),
                ..Config::default()
            };
            let query = CompiledQuery::new(vec!["ex.com/a".into()], &[pkg]);
            assert_eq!(query.mutable_dirs, [PathBuf::from(dir)]);
            compiled_files_cache_path(&cfg, &query)
        };
        let base = key("/x/a", &[]);
        assert_eq!(base, key("/x/a", &["EDITOR=vi"]));
        assert_ne!(base, key("/y/a", &[]), "same import path, other directory");
        for e in ["CC=clang", "CGO_CFLAGS=-DX", "PKG_CONFIG_PATH=/opt", "GOAMD64=v3"] {
            assert_ne!(base, key("/x/a", &[e]), "{e}");
        }
        std::fs::write(&goenv, "CGO_CFLAGS=-DX\n").expect("goenv");
        assert_ne!(base, key("/x/a", &[]), "go env -w");
    }

    #[test]
    fn go_minor_version_parses_goroot_version_file() {
        let tmp = std::env::temp_dir().join(format!(
            "guff-goroot-{}-{:?}",
            std::process::id(),
            std::thread::current().id(),
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("src")).expect("mkdir");
        std::fs::write(tmp.join("VERSION"), "go1.26.4\ntime 2026-05-29T15:26:39Z\n")
            .expect("VERSION");
        assert_eq!(parse_goroot_version(&tmp), Some(26));

        // Pre-release suffixes and a missing/garbled file must not panic.
        std::fs::write(tmp.join("VERSION"), "go1.21rc1\n").expect("VERSION");
        assert_eq!(parse_goroot_version(&tmp), Some(21));
        std::fs::write(tmp.join("VERSION"), "devel +abcdef\n").expect("VERSION");
        assert_eq!(parse_goroot_version(&tmp), None);
        std::fs::remove_file(tmp.join("VERSION")).expect("rm");
        assert_eq!(parse_goroot_version(&tmp), None);

        // An explicit GOROOT in the config wins over PATH discovery.
        std::fs::write(tmp.join("VERSION"), "go1.22.0\n").expect("VERSION");
        let cfg = Config {
            env: Some(vec![format!("GOROOT={}", tmp.display())]),
            ..Config::default()
        };
        assert_eq!(go_minor_version(&cfg), 22);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn detect_go_version_string_reads_goroot_version_without_subprocess() {
        // When GOVERSION is unset and PATH points at a fake GOROOT layout, the
        // VERSION file alone must answer — no `go env` involved.
        let tmp = std::env::temp_dir().join(format!(
            "guff-goversion-{}-{:?}",
            std::process::id(),
            std::thread::current().id(),
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        let bin = tmp.join("bin");
        let src = tmp.join("src");
        std::fs::create_dir_all(&bin).expect("bin");
        std::fs::create_dir_all(&src).expect("src");
        std::fs::write(tmp.join("VERSION"), "go1.26.4\n").expect("VERSION");
        // A placeholder "go" binary so go_root_from_path accepts the layout.
        let go_bin = bin.join(guff_build::go_binary_name());
        std::fs::write(&go_bin, b"#!/bin/sh\nexit 1\n").expect("go");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&go_bin).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&go_bin, perms).unwrap();
        }

        let line = read_goroot_version_line(&tmp);
        assert_eq!(line.as_deref(), Some("go1.26.4"));
        assert_eq!(parse_goroot_version(&tmp), Some(26));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn go_available_is_true_when_go_is_on_path() {
        // Real developers have `go` on PATH; this is a smoke check that the
        // stat-based probe agrees with that fact (no subprocess).
        assert!(go_available(), "expected a go binary on PATH in the test env");
    }

    #[test]
    fn json_flag_includes_imports_when_needed() {
        let cfg = Config {
            mode: LoadMode::NEED_IMPORTS,
            ..Config::default()
        };
        let flag = json_flag(&cfg, 22);
        assert!(flag.contains("Imports"));
        assert!(flag.contains("ImportMap"));
    }

    #[test]
    fn pkg_path_in_roots_picks_the_most_specific_root() {
        let roots = vec![
            (PathBuf::from("/w/m"), "example.com/m".to_string()),
            (PathBuf::from("/w/m/rep"), "example.com/rep".to_string()),
            (PathBuf::from("/gopath/src"), String::new()),
        ];
        let got = |d: &str| pkg_path_in_roots(&roots, Path::new(d));
        assert_eq!(got("/w/m/emptydir").as_deref(), Some("example.com/m/emptydir"));
        assert_eq!(got("/w/m/a/b").as_deref(), Some("example.com/m/a/b"));
        assert_eq!(got("/w/m").as_deref(), Some("example.com/m"));
        assert_eq!(got("/w/m/rep/e").as_deref(), Some("example.com/rep/e"));
        // Component-wise, not a string prefix.
        assert_eq!(got("/w/mm/e"), None);
        // Lexical: a symlinked spelling of the same directory is outside.
        assert_eq!(got("/private/w/m/e"), None);
        // GOPATH roots map to the bare relative path, `.` for the root itself.
        assert_eq!(got("/gopath/src/x/y").as_deref(), Some("x/y"));
        assert_eq!(got("/gopath/src").as_deref(), Some("."));
    }

    #[test]
    fn uses_export_data_for_types_without_deps() {
        let cfg = Config {
            mode: LoadMode::NEED_TYPES,
            dep_source: false,
            ..Config::default()
        };
        assert!(uses_export_data(&cfg));
    }

    #[test]
    fn dep_source_skips_export_data() {
        let cfg = Config {
            mode: LoadMode::NEED_TYPES | LoadMode::NEED_EXPORT_FILE,
            dep_source: true,
            ..Config::default()
        };
        assert!(!uses_export_data(&cfg));
    }

    #[test]
    fn golist_cache_key_stable_and_sensitive() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/testdata/golist");
        let cfg = Config {
            mode: LoadMode::LOAD_IMPORTS,
            dir: dir.clone(),
            disable_cache: false,
            ..Config::default()
        };
        let pats = vec![".".to_string()];
        let args = golist_args(&cfg, &pats, 0);
        let k1 = golist_cache_key(&cfg, &pats, &args, true);
        let k2 = golist_cache_key(&cfg, &pats, &args, true);
        assert_eq!(k1, k2);
        assert_eq!(k1.len(), 64);

        let cfg2 = Config {
            tests: true,
            ..cfg.clone()
        };
        let args2 = golist_args(&cfg2, &pats, 0);
        let k3 = golist_cache_key(&cfg2, &pats, &args2, true);
        assert_ne!(k1, k3);

        let cfg3 = Config {
            disable_cache: true,
            ..cfg
        };
        assert!(!golist_cache_enabled(&cfg3));
    }

    #[test]
    fn golist_cache_key_tracks_go_file_set_not_contents() {
        // X-1: package add/remove must change the key; editing an existing
        // file's contents must not (issue cache handles that).
        let tmp = std::env::temp_dir().join(format!(
            "guff-golist-key-x1-{}-{:?}",
            std::process::id(),
            std::thread::current().id(),
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("pkg")).expect("mkdir");
        std::fs::write(tmp.join("go.mod"), "module example.com/x1\n\ngo 1.22\n").expect("go.mod");
        std::fs::write(tmp.join("pkg/a.go"), "package pkg\n").expect("a.go");

        let cfg = Config {
            mode: LoadMode::LOAD_IMPORTS,
            dir: tmp.clone(),
            disable_cache: false,
            ..Config::default()
        };
        let pats = vec!["./...".to_string()];
        let args = golist_args(&cfg, &pats, 0);
        let before = golist_cache_key(&cfg, &pats, &args, true);

        // Content edit of an existing file → same key.
        std::fs::write(tmp.join("pkg/a.go"), "package pkg\n\nfunc A() {}\n").expect("edit");
        let after_edit = golist_cache_key(&cfg, &pats, &args, true);
        assert_eq!(before, after_edit, "content edit must not change golist key");

        // New package → different key.
        std::fs::create_dir_all(tmp.join("newpkg")).expect("mkdir new");
        std::fs::write(tmp.join("newpkg/x.go"), "package newpkg\n").expect("new");
        let after_add = golist_cache_key(&cfg, &pats, &args, true);
        assert_ne!(before, after_add, "new package must change golist key");

        // Delete the new package → back to the original key.
        std::fs::remove_dir_all(tmp.join("newpkg")).expect("rm new");
        let after_del = golist_cache_key(&cfg, &pats, &args, true);
        assert_eq!(before, after_del, "deleting the new package must restore key");

        // include_go_files=false must ignore the file set (stdlib/dep-export).
        std::fs::create_dir_all(tmp.join("other")).expect("mkdir other");
        std::fs::write(tmp.join("other/y.go"), "package other\n").expect("other");
        let without = golist_cache_key(&cfg, &pats, &args, false);
        let without2 = golist_cache_key(&cfg, &pats, &args, false);
        assert_eq!(without, without2);
        assert_ne!(
            golist_cache_key(&cfg, &pats, &args, true),
            without,
            "include_go_files must actually affect the key"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn collect_go_files_skips_vendor_testdata_and_dot_dirs() {
        let tmp = std::env::temp_dir().join(format!(
            "guff-golist-walk-{}-{:?}",
            std::process::id(),
            std::thread::current().id(),
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("keep")).expect("mkdir");
        std::fs::create_dir_all(tmp.join("vendor/x")).expect("vendor");
        std::fs::create_dir_all(tmp.join("testdata")).expect("testdata");
        std::fs::create_dir_all(tmp.join(".git")).expect(".git");
        std::fs::create_dir_all(tmp.join("_hidden")).expect("_hidden");
        std::fs::write(tmp.join("keep/a.go"), "package keep\n").unwrap();
        std::fs::write(tmp.join("vendor/x/v.go"), "package x\n").unwrap();
        std::fs::write(tmp.join("testdata/t.go"), "package testdata\n").unwrap();
        std::fs::write(tmp.join(".git/g.go"), "package g\n").unwrap();
        std::fs::write(tmp.join("_hidden/h.go"), "package h\n").unwrap();

        let mut files = Vec::new();
        collect_go_files_for_pattern(&tmp, None, "./...", None, &mut files);
        files.sort();
        assert_eq!(files, vec!["keep/a.go".to_string()]);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn stdlib_export_cache_roundtrips_and_rejects_bad_files() {
        let tmp = std::env::temp_dir().join(format!(
            "guff-stdlib-export-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id(),
        ));
        std::fs::create_dir_all(&tmp).expect("mkdir");
        let path = tmp.join("exports.json");

        // A real archive path must exist on disk for the load to be accepted,
        // so point at a file we create ourselves.
        let archive = tmp.join("fmt.a");
        std::fs::write(&archive, b"not really an archive").expect("write archive");
        let mut map = HashMap::default();
        map.insert("fmt".to_string(), archive.display().to_string());

        store_stdlib_export_cache(&path, &map);
        assert_eq!(load_stdlib_export_cache(&path).as_ref(), Some(&map));

        // Archive deleted out from under us (GOCACHE cleaned) → miss, not a
        // stale hit against a vanished path.
        std::fs::remove_file(&archive).expect("rm archive");
        assert!(load_stdlib_export_cache(&path).is_none());

        // Corrupt / truncated / empty content → miss, never a panic.
        std::fs::write(&path, b"{\"fmt\": \"/tmp/tr").expect("write truncated");
        assert!(load_stdlib_export_cache(&path).is_none());
        std::fs::write(&path, b"not json at all").expect("write garbage");
        assert!(load_stdlib_export_cache(&path).is_none());
        std::fs::write(&path, b"{}").expect("write empty map");
        assert!(load_stdlib_export_cache(&path).is_none());

        // Missing file → miss.
        std::fs::remove_file(&path).expect("rm cache");
        assert!(load_stdlib_export_cache(&path).is_none());

        // An empty map is not worth a file.
        store_stdlib_export_cache(&path, &HashMap::default());
        assert!(!path.exists());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn stdlib_export_cache_key_tracks_requested_set_and_toolchain() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/testdata/golist");
        let cfg = Config {
            mode: LoadMode::LOAD_IMPORTS,
            dir,
            disable_cache: false,
            ..Config::default()
        };
        let a = stdlib_export_cache_path(&cfg, &["fmt".into(), "io".into()]);
        let b = stdlib_export_cache_path(&cfg, &["io".into(), "fmt".into()]);
        let c = stdlib_export_cache_path(&cfg, &["fmt".into()]);
        // Order must not matter (the set is sorted into the key) …
        assert_eq!(a, b);
        // … but the membership must.
        assert_ne!(a, c);
        if let Some(p) = a {
            assert!(p.to_string_lossy().contains("stdlib_exports"));
        }

        // The fingerprint is stable within a run; either it found `go` on PATH
        // or it says so explicitly — never an empty string that would silently
        // key every toolchain the same.
        let fp = go_toolchain_fingerprint();
        assert_eq!(fp, go_toolchain_fingerprint());
        assert!(fp.starts_with("go="), "unexpected fingerprint: {fp}");
    }

    #[test]
    fn export_paths_exist_rejects_missing() {
        let stdout = r#"{"ImportPath":"x","Export":"/nonexistent/guff-export-missing.a"}"#;
        assert!(!export_paths_exist(stdout));
        let stdout_ok = r#"{"ImportPath":"x","Export":""}"#;
        assert!(export_paths_exist(stdout_ok));
    }
}
