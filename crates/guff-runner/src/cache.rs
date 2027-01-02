//! Persistent per-package issues + facts cache (golangci-lint `internal/cache`
//! + issues store + `runner_action_cache.go`).
//!
//! Cache key = package source/deps hash + salt (guff version, analyzers, settings,
//! build tags, Go version). Entries are JSON under `$GUFF_CACHE` /
//! `$GOLANGCI_LINT_CACHE` / `{UserCacheDir}/guff`.
//!
//! GOCACHE (Go build cache) is resolved separately via [`default_go_cache_dir`]
//! and injected into `go list` subprocesses (PL07). Diagnostics whose paths
//! fall under GOCACHE (cgo preprocessed files) are filtered by the lint
//! pipeline.
//!
//! Facts are stored under `facts/` ([`crate::facts_store`]). Sub-package incremental
//! typecheck / export-data sharing / `go list` metadata cache remain DEFERRED
//! (R24 items 2–4).

use crate::hash::{HashMap, HashSet};
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::facts_store::FactsStore;
use guff::position::FileSet;
use guff_analysis::{Diagnostic, WireFact};
use guff_packages::immutable::{immutable_dir, released_goroot, ReleasedGoroot};
use guff_packages::{ErrorKind, Package};
use serde::{Deserialize, Serialize};
use blake3::Hasher as Blake3;
use sha2::{Digest, Sha256};

/// Environment variables consulted by [`default_cache_dir`] (first wins).
pub const ENV_GUFF_CACHE: &str = "GUFF_CACHE";
pub const ENV_GOLANGCI_LINT_CACHE: &str = "GOLANGCI_LINT_CACHE";
/// Go build cache (`go env GOCACHE`); used by `go list -export` and cgo.
pub const ENV_GOCACHE: &str = "GOCACHE";

/// How deeply import hashes fold into a package action id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashMode {
    /// Only this package's files.
    NeedOnlySelf,
    /// Self + direct imports' self-hashes.
    NeedDirectDeps,
    /// Self + transitive dependency hashes (golangci default for issues).
    NeedAllDeps,
}

#[derive(Debug)]
pub enum CacheError {
    Disabled(String),
    Io(io::Error),
    Message(String),
}

impl std::fmt::Display for CacheError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Disabled(msg) => write!(f, "{msg}"),
            Self::Io(err) => write!(f, "{err}"),
            Self::Message(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for CacheError {}

impl From<io::Error> for CacheError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

/// Resolve the on-disk cache directory.
///
/// Precedence: `GUFF_CACHE` → `GOLANGCI_LINT_CACHE` → `{UserCacheDir}/guff`.
/// The value `"off"` disables the cache. A relative path and an unknown
/// UserCacheDir are errors worded like `internal/go/cache.DefaultDir`.
pub fn default_cache_dir() -> Result<PathBuf, CacheError> {
    for key in [ENV_GUFF_CACHE, ENV_GOLANGCI_LINT_CACHE] {
        if let Ok(v) = env::var(key) {
            if v.is_empty() {
                continue;
            }
            if v == "off" {
                return Err(CacheError::Disabled(format!("{key}=off")));
            }
            let p = PathBuf::from(&v);
            if !p.is_absolute() {
                return Err(CacheError::Message(format!("{key} is not an absolute path")));
            }
            return Ok(p);
        }
    }
    let base = user_cache_dir().map_err(|err| {
        CacheError::Message(format!("{ENV_GOLANGCI_LINT_CACHE} is not defined and {err}"))
    })?;
    Ok(base.join("guff"))
}

/// Whether [`default_cache_dir`]'s error is guff's own `GUFF_CACHE=off`,
/// the one way to run without a cache directory.
pub fn is_guff_cache_off(err: &CacheError) -> bool {
    matches!(err, CacheError::Disabled(what) if *what == format!("{ENV_GUFF_CACHE}=off"))
}

/// `internal/go/cache.initDefaultCache`: `run` needs a cache directory and
/// stops when there is none. `GUFF_CACHE=off` is guff's extension and passes;
/// `GOLANGCI_LINT_CACHE=off` fails as it does upstream.
pub fn require_cache_dir() -> Result<(), String> {
    match default_cache_dir() {
        Ok(_) => Ok(()),
        Err(err) if is_guff_cache_off(&err) => Ok(()),
        Err(CacheError::Disabled(_)) => Err(format!(
            "build cache is disabled by {ENV_GOLANGCI_LINT_CACHE}=off, but required as of Go 1.12"
        )),
        Err(err) => Err(format!(
            "build cache is required, but could not be located: {err}"
        )),
    }
}

/// `os.UserCacheDir`, plus guff's absolute `XDG_CACHE_HOME` on every platform.
fn user_cache_dir() -> Result<PathBuf, &'static str> {
    if let Ok(xdg) = env::var("XDG_CACHE_HOME") {
        if !xdg.is_empty() {
            if PathBuf::from(&xdg).is_absolute() {
                return Ok(PathBuf::from(xdg));
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                return Err("path in $XDG_CACHE_HOME is relative");
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        return env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(|h| PathBuf::from(h).join("Library/Caches"))
            .ok_or("$HOME is not defined");
    }
    #[cfg(target_os = "windows")]
    {
        return env::var_os("LocalAppData")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
            .ok_or("%LocalAppData% is not defined");
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(|h| PathBuf::from(h).join(".cache"))
            .ok_or("neither $XDG_CACHE_HOME nor $HOME are defined");
    }
    #[cfg(not(any(unix, windows)))]
    {
        Err("unsupported platform")
    }
}

/// Resolve the Go build cache directory (`GOCACHE`).
///
/// Precedence: `GOCACHE` env → platform default (`~/Library/Caches/go-build` on
/// macOS, …) → `go env GOCACHE` as a last resort. The middle step used to be a
/// 0.07s `go env` subprocess on every cold start (docs/PERF_TASKS_V2.md §C-3b).
/// Returns an error when the value is `"off"` (Go disables the build cache).
pub fn default_go_cache_dir() -> Result<PathBuf, CacheError> {
    if let Ok(v) = env::var(ENV_GOCACHE) {
        if v == "off" {
            return Err(CacheError::Disabled("GOCACHE=off".into()));
        }
        if !v.is_empty() {
            let p = PathBuf::from(&v);
            if !p.is_absolute() {
                return Err(CacheError::Message(format!(
                    "GOCACHE must be an absolute path, got {v:?}"
                )));
            }
            return Ok(p);
        }
    }
    if let Some(p) = default_gocache_path() {
        return Ok(p);
    }
    if let Some(from_go) = detect_go_cache_from_go_env() {
        return Ok(from_go);
    }
    Err(CacheError::Message(
        "could not locate a user cache directory; set GOCACHE".into(),
    ))
}

fn default_gocache_path() -> Option<PathBuf> {
    if let Ok(xdg) = env::var("XDG_CACHE_HOME") {
        if !xdg.is_empty() {
            return Some(PathBuf::from(xdg).join("go-build"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        return env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Caches/go-build"));
    }
    #[cfg(target_os = "windows")]
    {
        return env::var_os("LOCALAPPDATA").map(|h| PathBuf::from(h).join("go-build"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache/go-build"));
    }
    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

fn detect_go_cache_from_go_env() -> Option<PathBuf> {
    let output = std::process::Command::new("go")
        .args(["env", "GOCACHE"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if s.is_empty() || s == "off" {
        return None;
    }
    let p = PathBuf::from(s);
    p.is_absolute().then_some(p)
}

/// Ensure `GOCACHE` is present in a `KEY=value` environment list for `go list`.
///
/// When missing, inserts the resolved [`default_go_cache_dir`] so export-data
/// and cgo artifacts land in a known location (PL07).
pub fn ensure_go_cache_env(env_vars: &mut Vec<String>) {
    let has = env_vars.iter().any(|e| e.starts_with("GOCACHE="));
    if has {
        return;
    }
    if let Ok(dir) = default_go_cache_dir() {
        env_vars.push(format!("GOCACHE={}", dir.display()));
    }
}

/// Reports whether `path` is under the Go build cache (cgo / preprocessed files).
///
/// Equivalent to golangci-lint's `Cgo` processor path check.
pub fn is_under_go_cache(path: &Path, go_cache: Option<&Path>) -> bool {
    let Some(cache) = go_cache else {
        return false;
    };
    if cache.as_os_str().is_empty() {
        return false;
    }
    let path_str = path.to_string_lossy();
    let cache_str = cache.to_string_lossy();
    if path_str.starts_with(cache_str.as_ref()) {
        return true;
    }
    // Also reject the well-known cgo types file by basename.
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == "_cgo_gotypes.go")
}

/// Remove the entire cache directory (best-effort recreate of parents is caller's job).
pub fn clean_cache(dir: &Path) -> Result<(), CacheError> {
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    Ok(())
}

/// Total size in bytes of files under `dir` (0 if missing).
pub fn cache_dir_size(dir: &Path) -> u64 {
    if !dir.exists() {
        return 0;
    }
    let mut total = 0u64;
    let Ok(walker) = walkdir(dir) else {
        return 0;
    };
    for path in walker {
        if let Ok(meta) = fs::metadata(&path) {
            if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

fn walkdir(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        for entry in fs::read_dir(&cur)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push(path);
            }
        }
    }
    Ok(out)
}

/// Bumped whenever [`CachedDiagnostic`] starts recording something it used to
/// drop. The version string alone does not separate two dev builds of one
/// release, and an entry written before the field existed deserializes to an
/// empty one — a silently wrong answer rather than a miss.
///
/// 2: suggested fixes and related information.
/// 3: the line range (`result.Issue.LineRange`).
/// 4: the primary position with a `//line` directive's filename mapped back
///    ([`crate::unadjusted_position`]), and the physical file to remap from.
/// 5: messages that name a file (goconst, gochecksumtype) have its full path.
const ISSUE_ENTRY_SCHEMA: u32 = 5;

/// Stable fingerprint for cache salt (analyzers + config + tool/Go versions +
/// target platform).
///
/// `go_env` is [`GoEnvProbe::finish`]'s text (golangci-lint 2.16.0's
/// `computeGoEnvSalt`): without it a package whose file set does not change
/// with `GOARCH` (no `_386.go` files) hands back the previous platform's
/// results — fieldalignment's sizes, a `GOOS`-gated `//go:build` in a
/// dependency's facts.
pub fn build_salt(
    guff_version: &str,
    analyzer_names: &[&str],
    build_tags: &[String],
    settings_fingerprint: &str,
    go_version: &str,
    go_env: &str,
) -> String {
    let mut names: Vec<&str> = analyzer_names.to_vec();
    names.sort_unstable();
    let mut tags = build_tags.to_vec();
    tags.sort();
    format!(
        "guff={guff_version}\nentry={ISSUE_ENTRY_SCHEMA}\ngo={go_version}\nanalyzers={}\ntags={}\nsettings={settings_fingerprint}\n{go_env}",
        names.join(","),
        tags.join(",")
    )
}

/// The `go env` keys golangci-lint 2.16.0's `computeGoEnvSalt` mixes into the
/// cache salt, in its order.
pub const GO_ENV_SALT_KEYS: [&str; 3] = ["GOOS", "GOARCH", "CGO_ENABLED"];

/// `go env -json GOOS GOARCH CGO_ENABLED`, started early so it runs alongside
/// `go list` (`goenv.Get` in upstream's `computeGoEnvSalt`).
///
/// The values come from `go env`, not the process environment: an unset
/// `GOARCH` is the toolchain's default, and `go env -w` / `$GOROOT/go.env` /
/// `CGO_ENABLED`'s C-compiler probe all count.
///
/// The child is spawned and awaited on a helper thread: `posix_spawn` alone
/// costs the caller about 1ms, which on a warm cached run (~60ms) sits on the
/// critical path while `go env` itself (~4.5ms) finishes inside `load_graph`.
pub struct GoEnvProbe(std::thread::JoinHandle<String>);

impl GoEnvProbe {
    /// Spawn the probe with `env` (`KEY=value`, the loader's resolved
    /// environment). A missing `go` yields an empty salt, as upstream only
    /// warns when `goenv.Get` fails.
    pub fn start(env: Vec<String>) -> Self {
        Self(std::thread::spawn(move || run_go_env_probe(&env)))
    }

    /// Wait for the probe; `KEY="value"` lines (upstream's `%s=%q`), or empty
    /// when `go env` failed.
    pub fn finish(self) -> String {
        self.0.join().unwrap_or_default()
    }
}

fn run_go_env_probe(env: &[String]) -> String {
    let mut cmd = std::process::Command::new("go");
    cmd.arg("env").arg("-json").args(GO_ENV_SALT_KEYS);
    cmd.env_clear();
    for entry in env {
        if let Some((k, v)) = entry.split_once('=') {
            cmd.env(k, v);
        }
    }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    let Ok(out) = cmd.output() else {
        return String::new();
    };
    if !out.status.success() {
        return String::new();
    }
    go_env_salt_text(&String::from_utf8_lossy(&out.stdout))
}

/// [`GoEnvProbe::finish`]'s formatting of `go env -json` output.
pub fn go_env_salt_text(json: &str) -> String {
    let Ok(values) = serde_json::from_str::<std::collections::BTreeMap<String, String>>(json)
    else {
        return String::new();
    };
    let mut out = String::new();
    for key in GO_ENV_SALT_KEYS {
        let value = values.get(key).map(String::as_str).unwrap_or("");
        out.push_str(&format!("{key}={value:?}\n"));
    }
    out
}

/// Best-effort Go toolchain version (empty when unavailable).
///
/// Prefers `$GOROOT/VERSION` over `go env GOVERSION` — see
/// [`guff_packages::detect_go_version_string`].
pub fn detect_go_version() -> String {
    guff_packages::detect_go_version_string()
}

/// One diagnostic stored relative to a filename (not FileSet-absolute Pos).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CachedDiagnostic {
    pub analyzer: String,
    /// The file the issue is reported in: golangci's `FilenameUnadjuster`
    /// has already run ([`crate::unadjusted_position`]), so a `//line` to a
    /// template is back on the `.go` file, as a cold run reports it.
    pub filename: String,
    /// The file `offset` is a byte offset into, when it is not
    /// [`Self::filename`] (a `//line` directive that stays adjusted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physical_filename: Option<String>,
    pub offset: i64,
    pub end_offset: i64,
    pub line: i64,
    pub column: i64,
    pub category: String,
    pub message: String,
    pub url: String,
    #[serde(default)]
    pub severity: String,
    /// Set when the analyzer reported a column its offset cannot express (see
    /// [`Diagnostic::column`]). `column` above already holds the final value;
    /// this is kept so rehydrating a `Diagnostic` reproduces the override
    /// rather than letting the offset win a second time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column_override: Option<u32>,
    /// The diagnostic's suggested fixes, resolved to byte offsets in a file
    /// ([`resolve_fixes`]). golangci's issue cache keeps `SuggestedFixes`, so a
    /// warm `--fix` applies them and the json printer shows them; guff's used
    /// to drop them, and `--fix` on a warm cache fixed nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixes: Vec<ResolvedFix>,
    /// `analysis.Diagnostic.Related`. Each entry becomes an extra
    /// `(related information)` issue; upstream caches those issues, so a warm
    /// run has to be able to rebuild them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<CachedRelated>,
    /// [`Diagnostic::line_range`] as `(From, To)`. golangci's cache keeps
    /// `LineRange`; without it a warm run prints one source line where the
    /// cold one printed the range, and json loses `LineRange`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_range: Option<(i64, i64)>,
}

/// One `analysis.RelatedInformation`, stored like [`CachedDiagnostic`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CachedRelated {
    /// `fset.Position` — adjusted, like the cold run's related issue.
    pub filename: String,
    /// As [`CachedDiagnostic::physical_filename`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physical_filename: Option<String>,
    pub offset: i64,
    pub end_offset: i64,
    pub line: i64,
    pub column: i64,
    pub message: String,
}

/// An `analysis.SuggestedFix` whose edits are byte offsets into a file rather
/// than `FileSet` positions — golangci's `buildIssues` rewrites every edit to
/// `token.Pos(diag.File.Offset(edit.Pos))` before the issue leaves the
/// analysis runner, and that is the form the fixer, the issue cache and the
/// json printer (`SuggestedFixes`) all see.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ResolvedFix {
    pub message: String,
    /// `None` when every edit was dropped (json `"TextEdits":null`).
    #[serde(default)]
    pub edits: Option<Vec<ResolvedEdit>>,
}

/// One text edit of a [`ResolvedFix`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ResolvedEdit {
    /// The file the bytes belong to: the diagnostic's own file, by its real
    /// name (no `//line` adjustment — an edit rewrites bytes on disk).
    pub filename: String,
    pub start: i64,
    pub end: i64,
    pub new_text: String,
    /// [`guff_analysis::TextEdit::empty_non_nil`]: json `"NewText":""` rather
    /// than `null` when `new_text` is empty. Never set in a cache entry: see
    /// [`gob_round_trip`].
    #[serde(default)]
    pub empty_non_nil: bool,
}

impl ResolvedFix {
    /// The fix's edits (empty when it has none).
    pub fn edits(&self) -> &[ResolvedEdit] {
        self.edits.as_deref().unwrap_or(&[])
    }
}

/// What golangci-lint 2.16.0's issue cache does to `SuggestedFixes`: it gob
/// encodes them (`runners_cache.go`), and gob does not send an empty `[]byte`
/// struct field (`encUint8Array`: `len(b) > 0 || state.sendZero`), so a
/// non-nil empty `NewText` comes back nil. Upstream's json shows `""` on a
/// cold run and `null` on a warm one for the same edit (measured: testifylint
/// 58 edits, wsl v5 66); guff's warm run shows the same `null`.
fn gob_round_trip(mut fixes: Vec<ResolvedFix>) -> Vec<ResolvedFix> {
    for e in fixes.iter_mut().flat_map(|f| f.edits.iter_mut().flatten()) {
        e.empty_non_nil = false;
    }
    fixes
}

/// Port of the `SuggestedFixes` half of golangci-lint 2.16.0
/// `goanalysis.buildIssues`:
///
/// * no fixes at all when the diagnostic's file does not end in `.go` (cgo);
/// * an edit is dropped when its `Pos`, or its `End` if valid, lies outside the
///   diagnostic's file (`isOutsideFile`) — so an edit can never land in another
///   file, whatever `FileSet` its position was built against;
/// * an invalid `End` means `End = Pos`;
/// * a fix whose every edit was dropped is kept, with no edits.
pub fn resolve_fixes(fset: &FileSet, diag: &Diagnostic) -> Vec<ResolvedFix> {
    if diag.suggested_fixes.is_empty() || diag.pos == 0 {
        return Vec::new();
    }
    let Some(file) = fset.file(guff::Pos(i64::from(diag.pos))) else {
        return Vec::new();
    };
    if !file.name().ends_with(".go") {
        return Vec::new();
    }
    let (base, size) = (file.base(), file.size());
    let outside = |p: i64| p < base || p > base + size;
    diag.suggested_fixes
        .iter()
        .map(|sf| {
            let mut edits: Vec<ResolvedEdit> = Vec::new();
            for edit in &sf.text_edits {
                let pos = i64::from(edit.pos);
                // `token.NoPos` is outside every file.
                if pos == 0 || outside(pos) {
                    continue;
                }
                let end = i64::from(edit.end);
                if end != 0 && outside(end) {
                    continue;
                }
                let end = if end == 0 { pos } else { end };
                edits.push(ResolvedEdit {
                    filename: file.name().to_string(),
                    start: pos - base,
                    end: end - base,
                    new_text: edit.new_text.clone(),
                    empty_non_nil: edit.empty_non_nil,
                });
            }
            ResolvedFix {
                message: sf.message.clone(),
                edits: (!edits.is_empty()).then_some(edits),
            }
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct CachedEntry {
    diagnostics: Vec<CachedDiagnostic>,
    /// The package's `ill_typed` when it was analyzed; absent in entries
    /// written before it was recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ill_typed: Option<bool>,
    /// One of its files could not be read or parsed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unparsed: Option<bool>,
}

/// What [`IssueCache::get_cached`] restores for a package.
#[derive(Debug, Clone, Default)]
pub struct CachedResult {
    pub diagnostics: Vec<CachedDiagnostic>,
    /// Whether the package was ill-typed when it was analyzed — which it is
    /// whenever one of its files does not parse. `None` for an entry that
    /// does not say.
    pub ill_typed: Option<bool>,
    /// Whether one of the package's files did not parse. Those errors are
    /// `typecheck` issues, and not among `diagnostics`.
    pub unparsed: Option<bool>,
}

/// Hit/miss counters for one runner invocation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub hits: usize,
    pub misses: usize,
    pub hit_packages: Vec<String>,
    pub miss_packages: Vec<String>,
}

/// [`IssueCache::get_compile_check`]'s entry.
#[derive(serde::Serialize, serde::Deserialize)]
struct CachedCompileCheck {
    error: Option<String>,
    /// The working directory `error` was written in: its paths are relative to
    /// that, as `go list` prints them. Empty when there is no error.
    #[serde(default)]
    dir: PathBuf,
}

/// File-backed issues cache keyed by package content hash + salt.
pub struct IssueCache {
    dir: PathBuf,
    salt: String,
    /// Content digest of every file hashed so far, and whether those bytes
    /// held the literal `nolint` ([`Self::read_without_nolint`]).
    file_hashes: Mutex<HashMap<PathBuf, ([u8; 32], bool)>>,
    pkg_hashes: Mutex<HashMap<String, HashMap<u8, String>>>,
    /// `import path`/`id` → self-hash for every loaded package (roots + deps).
    ///
    /// Populated once via [`Self::set_dep_hashes`] so transitive dependency
    /// hashing (`NeedAllDeps`) can resolve each entry in the flat, complete,
    /// deterministic `Package::deps` list — instead of walking the in-memory
    /// import graph, whose depth is nondeterministic (import stubs are cloned
    /// at inconsistent resolution depth during loading, which flipped every
    /// package between cache hit and miss run to run).
    dep_self_hashes: HashMap<String, String>,
    /// Every root's entry for this salt and working directory in one file,
    /// read on the first [`Self::get_cached`] (PERF V9-87).
    pack: std::sync::OnceLock<IssuePack>,
    /// Entries this run served or wrote, by action id: `None` when the pack
    /// had it, the entry's bytes otherwise.
    pack_used: Mutex<HashMap<String, Option<Vec<u8>>>>,
    /// Whether this run needed an entry the pack lacked.
    pack_missed: std::sync::atomic::AtomicBool,
    facts: FactsStore,
}

/// The issue cache's entries for one salt and one working directory, in a
/// single file (PERF V9-87).
///
/// A warm run reads one entry per root package, and `open` is what the warm
/// run is made of on macOS (V9-86): on cluster-api (174 roots), doing those
/// reads twice cost +2% wall. The pack is an index over the per-entry files,
/// not a replacement: an entry it lacks is read from its file as before, every
/// entry is still written to its file, and [`IssueCache::finish_pack`]
/// rewrites the pack with what the run used. Entries are kept as the stored
/// JSON bytes, so a hit restores exactly what the file would have.
#[derive(Debug, Default)]
struct IssuePack {
    path: PathBuf,
    bytes: Vec<u8>,
    /// Action id → byte range of its entry in `bytes`.
    index: HashMap<String, (usize, usize)>,
}

impl IssuePack {
    fn entry(&self, key: &str) -> Option<&[u8]> {
        let &(start, end) = self.index.get(key)?;
        self.bytes.get(start..end)
    }
}

/// `IPACK 1`, then per entry a line with its action id and byte length and
/// the entry's bytes followed by a newline, then `END`.
fn encode_issue_pack<'a>(entries: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Vec<u8> {
    let mut out = b"IPACK 1\n".to_vec();
    for (key, bytes) in entries {
        out.extend_from_slice(key.as_bytes());
        out.push(b' ');
        out.extend_from_slice(bytes.len().to_string().as_bytes());
        out.push(b'\n');
        out.extend_from_slice(bytes);
        out.push(b'\n');
    }
    out.extend_from_slice(b"END\n");
    out
}

/// The index of an [`encode_issue_pack`] file; `None` when it is torn or not
/// a pack.
fn parse_issue_pack(bytes: &[u8]) -> Option<HashMap<String, (usize, usize)>> {
    let mut rest = bytes.strip_prefix(b"IPACK 1\n")?;
    let mut index = HashMap::default();
    loop {
        if rest == b"END\n" {
            return Some(index);
        }
        let nl = rest.iter().position(|&b| b == b'\n')?;
        let head = std::str::from_utf8(&rest[..nl]).ok()?;
        let (key, len) = head.split_once(' ')?;
        let len: usize = len.parse().ok()?;
        let start = bytes.len() - rest.len() + nl + 1;
        let end = start.checked_add(len)?;
        if bytes.get(end) != Some(&b'\n') {
            return None;
        }
        index.insert(key.to_string(), (start, end));
        rest = &bytes[end + 1..];
    }
}

impl IssueCache {
    pub fn open(dir: PathBuf, salt: impl Into<String>) -> Result<Self, CacheError> {
        fs::create_dir_all(&dir)?;
        let readme = dir.join("README");
        if !readme.exists() {
            let _ = fs::write(
                &readme,
                "This directory holds cached analysis results from guff.\n",
            );
        }
        Ok(Self {
            dir,
            salt: salt.into(),
            file_hashes: Mutex::new(HashMap::default()),
            pkg_hashes: Mutex::new(HashMap::default()),
            dep_self_hashes: HashMap::default(),
            pack: std::sync::OnceLock::new(),
            pack_used: Mutex::new(HashMap::default()),
            pack_missed: std::sync::atomic::AtomicBool::new(false),
            facts: FactsStore::new(),
        })
    }

    /// This salt's pack for the current working directory, read once.
    /// Keyed by the directory too, so repos sharing one `GUFF_CACHE` and one
    /// config do not prune each other's entries on every rewrite. A missing,
    /// torn or unreadable pack is empty.
    fn pack(&self) -> &IssuePack {
        self.pack.get_or_init(|| {
            let path = self
                .dir
                .join("issues")
                .join("pack")
                .join(self.salt_and_cwd_hash(b"issue pack\n"));
            let bytes = fs::read(&path).unwrap_or_default();
            match parse_issue_pack(&bytes) {
                Some(index) => IssuePack { path, bytes, index },
                None => IssuePack {
                    path,
                    ..IssuePack::default()
                },
            }
        })
    }

    fn salt_and_cwd_hash(&self, what: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(what);
        sha_line(&mut h, &[b"salt ", self.salt.as_bytes()]);
        if let Ok(cwd) = env::current_dir() {
            sha_line(&mut h, &[b"cwd ", cwd.as_os_str().as_encoded_bytes()]);
        }
        hex_encode(&h.finalize())
    }

    fn note_pack_entry(&self, key: &str, bytes: Option<Vec<u8>>) {
        if bytes.is_some() {
            self.pack_missed
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.pack_used
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.to_string(), bytes);
    }

    /// Rewrite the pack when this run needed an entry it lacked (a root read
    /// from its own file, or analyzed and stored). Entries this run did not
    /// use are kept while they are not the bulk of the pack — another run in
    /// the same directory may lint a different subset — and dropped
    /// otherwise. Best-effort, like every write of this cache; the rename
    /// keeps a concurrent reader from seeing half a pack.
    pub fn finish_pack(&self) {
        // Cleared either way: `--watch` calls this once per pass on one cache.
        let used = std::mem::take(&mut *self.pack_used.lock().unwrap_or_else(|e| e.into_inner()));
        if !self
            .pack_missed
            .swap(false, std::sync::atomic::Ordering::Relaxed)
        {
            return;
        }
        let pack = self.pack();
        let mut entries: std::collections::BTreeMap<&str, &[u8]> = std::collections::BTreeMap::new();
        for (key, bytes) in &used {
            let bytes = match bytes {
                Some(b) => b.as_slice(),
                None => match pack.entry(key) {
                    Some(b) => b,
                    None => continue,
                },
            };
            entries.insert(key.as_str(), bytes);
        }
        if pack.index.len() <= 2 * entries.len() + 64 {
            for key in pack.index.keys() {
                if let Some(b) = pack.entry(key) {
                    entries.entry(key.as_str()).or_insert(b);
                }
            }
        }
        let Some(dir) = pack.path.parent() else {
            return;
        };
        let _ = fs::create_dir_all(dir);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let tmp = pack
            .path
            .with_extension(format!("tmp.{}.{nanos}", std::process::id()));
        // A failed write (a full disk) or rename leaves no temp file behind:
        // nothing else cleans up this directory.
        if fs::write(&tmp, encode_issue_pack(entries)).is_err()
            || fs::rename(&tmp, &pack.path).is_err()
        {
            let _ = fs::remove_file(&tmp);
        }
    }

    /// Register the self-hash of every loaded package (roots and transitive
    /// dependencies) so `NeedAllDeps`/`NeedDirectDeps` hashing is deterministic
    /// and complete. Keyed by both `pkg_path` and `id` because `Package::deps`
    /// and `imports` reference packages by import path while `id` may carry a
    /// test suffix. Call once, before the cache is shared for reads/writes.
    ///
    /// When the dependency graph fingerprint (`graph_key`) matches a previous
    /// run, the registry is loaded from disk instead of re-hashing every
    /// package's sources (the dominant cost of warm `cache setup+partition`).
    pub fn set_dep_hashes(&mut self, packages: &[Arc<Package>]) -> Result<(), CacheError> {
        let t0 = std::time::Instant::now();
        let graph_key = graph_key_for_packages(packages)?;
        let path = self.dep_hash_registry_path(&graph_key);
        if let Some(map) = load_dep_hash_registry(&path) {
            self.dep_self_hashes = map;
            if std::env::var_os("GUFF_DEBUG_CACHE").is_some() {
                eprintln!(
                    "guff:   dep-hash registry hit ({:.2}s, {} entries, key={})",
                    t0.elapsed().as_secs_f64(),
                    self.dep_self_hashes.len(),
                    &graph_key[..graph_key.len().min(12)],
                );
            }
            return Ok(());
        }

        let t_hash = std::time::Instant::now();
        // A registry miss — the first run after any edit, since the graph key
        // folds in every file's mtime — hashes every file of every package in
        // the graph (1,639 packages on prometheus, 0.30s on one thread). The
        // packages are independent and `self_hash` only shares the
        // mutex-guarded `file_hashes`, so they hash in parallel. The inserts
        // stay sequential and in `packages` order: a package and its test
        // variant share `pkg_path`, and the later one must keep winning.
        let hashes: Vec<String> = {
            use rayon::prelude::*;
            let this = &*self;
            packages
                .par_iter()
                .map(|pkg| this.self_hash(pkg))
                .collect::<Result<_, _>>()?
        };
        for (pkg, h) in packages.iter().zip(hashes) {
            if !pkg.pkg_path.is_empty() {
                self.dep_self_hashes.insert(pkg.pkg_path.clone(), h.clone());
            }
            if !pkg.id.is_empty() {
                self.dep_self_hashes.insert(pkg.id.clone(), h);
            }
        }
        let hash_secs = t_hash.elapsed().as_secs_f64();
        // Best-effort persist; a failed write just means the next run recomputes.
        let _ = save_dep_hash_registry(&path, &self.dep_self_hashes);
        if std::env::var_os("GUFF_DEBUG_CACHE").is_some() {
            eprintln!(
                "guff:   dep-hash registry miss+store ({:.2}s hash, {:.2}s total, {} entries, key={})",
                hash_secs,
                t0.elapsed().as_secs_f64(),
                self.dep_self_hashes.len(),
                &graph_key[..graph_key.len().min(12)],
            );
        }
        Ok(())
    }

    fn dep_hash_registry_path(&self, graph_key: &str) -> PathBuf {
        self.dir.join(format!(
            "dep_hash_registry.v{DEP_HASH_REGISTRY_SCHEMA}.{graph_key}.bin"
        ))
    }

    /// Drop in-memory content hashes for `paths` and refresh `dep_self_hashes`
    /// for every package that compiles one of those files.
    ///
    /// Used by `guff run --watch` after a content-only edit so the next
    /// [`Self::get_cached`] recomputes `NeedAllDeps` keys (dirty package + every
    /// root that lists it in `deps`) without re-hashing the whole module.
    /// Prefer over-invalidating: unknown owners still clear file/pkg hash maps.
    pub fn invalidate_paths(
        &mut self,
        paths: &[PathBuf],
        packages: &[Arc<Package>],
    ) -> Result<(), CacheError> {
        if paths.is_empty() {
            return Ok(());
        }
        let mut dirty: HashSet<PathBuf> = HashSet::default();
        for p in paths {
            dirty.insert(p.clone());
            if let Ok(c) = fs::canonicalize(p) {
                dirty.insert(c);
            }
        }

        {
            let mut guard = self.file_hashes.lock().unwrap();
            guard.retain(|p, _| {
                if dirty.contains(p) {
                    return false;
                }
                if let Ok(c) = fs::canonicalize(p) {
                    if dirty.contains(&c) {
                        return false;
                    }
                }
                true
            });
        }
        // Mode hashes fold dep self-hashes; safest to drop all and recompute
        // on demand after registry entries below are refreshed.
        self.pkg_hashes.lock().unwrap().clear();

        for pkg in packages {
            let touches = pkg.compiled_go_files.iter().any(|f| {
                dirty.contains(f)
                    || fs::canonicalize(f)
                        .map(|c| dirty.contains(&c))
                        .unwrap_or(false)
            });
            if !touches {
                continue;
            }
            let h = self.self_hash(pkg)?;
            if !pkg.pkg_path.is_empty() {
                self.dep_self_hashes.insert(pkg.pkg_path.clone(), h.clone());
            }
            if !pkg.id.is_empty() {
                self.dep_self_hashes.insert(pkg.id.clone(), h);
            }
        }
        Ok(())
    }

    /// Self-only content hash of a package (its own compiled files).
    ///
    /// Ignored/build-tag-excluded files are intentionally omitted (R24.2 I1):
    /// they do not affect typecheck of `compiled_go_files`, and build-tag
    /// changes already invalidate via the cache salt. Full per-file
    /// incremental typecheck remains DEFERRED (Checker is whole-package).
    pub fn self_hash(&self, pkg: &Package) -> Result<String, CacheError> {
        let mut files: Vec<&PathBuf> = pkg.compiled_go_files.iter().collect();
        sort_paths(&mut files);

        // Fed piecewise: the same bytes as `format!("pkgpath {}\n", ..)` and
        // `format!("file {} {}\n", ..)` without a String per line (V9-68).
        let mut h = Blake3::new();
        h.update(b"package hash\n");
        h.update(b"pkgpath ");
        h.update(pkg.pkg_path.as_bytes());
        h.update(b"\n");
        for f in files {
            let fh = self.file_hash(f)?;
            h.update(b"file ");
            h.update(f.to_string_lossy().as_bytes());
            h.update(b" ");
            h.update(hex_encode(&fh).as_bytes());
            h.update(b"\n");
        }
        Ok(hex_encode(h.finalize().as_bytes()))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn salt(&self) -> &str {
        &self.salt
    }

    /// Load raw cached diagnostics for `pkg` (filename/line/column preserved as
    /// stored), without needing a `FileSet`. Used by the lazy path to skip
    /// parsing/type-checking entirely for packages that hit the cache — the
    /// stored positions are already resolved, so no `FileSet` remap is needed.
    pub fn get_cached(
        &self,
        pkg: &Package,
        mode: HashMode,
    ) -> Result<CachedResult, CacheError> {
        let key = self.action_id(pkg, mode)?;
        // An entry the pack holds but cannot parse is read from its file, so
        // the rewrite replaces it instead of keeping it for good.
        let packed = self
            .pack()
            .entry(&key)
            .and_then(|bytes| serde_json::from_slice::<CachedEntry>(bytes).ok());
        let entry: CachedEntry = if let Some(entry) = packed {
            self.note_pack_entry(&key, None);
            entry
        } else {
            let path = self.entry_path(&key);
            let bytes = match fs::read(&path) {
                Ok(b) => b,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    return Err(CacheError::Message("missing".into()));
                }
                Err(e) => return Err(e.into()),
            };
            let entry =
                serde_json::from_slice(&bytes).map_err(|e| CacheError::Message(e.to_string()))?;
            self.note_pack_entry(&key, Some(bytes));
            entry
        };
        Ok(CachedResult {
            diagnostics: entry.diagnostics,
            ill_typed: entry.ill_typed,
            unparsed: entry.unparsed,
        })
    }

    /// Load cached diagnostics for `pkg`, rematerializing positions into `fset`.
    pub fn get(
        &self,
        pkg: &Package,
        fset: &FileSet,
        mode: HashMode,
    ) -> Result<Vec<(String, Diagnostic)>, CacheError> {
        let key = self.action_id(pkg, mode)?;
        let path = self.entry_path(&key);
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(CacheError::Message("missing".into()));
            }
            Err(e) => return Err(e.into()),
        };
        let entry: CachedEntry =
            serde_json::from_slice(&bytes).map_err(|e| CacheError::Message(e.to_string()))?;
        let mut out = Vec::with_capacity(entry.diagnostics.len());
        for cd in entry.diagnostics {
            let file = cd.physical_filename.as_deref().unwrap_or(&cd.filename);
            let pos = remap_pos(fset, file, cd.offset).unwrap_or(0);
            let end = if cd.end_offset > 0 {
                remap_pos(fset, file, cd.end_offset).unwrap_or(0)
            } else {
                0
            };
            let action_id = format!("{}@{}", cd.analyzer, pkg.pkg_path);
            out.push((
                action_id,
                Diagnostic {
                    pos,
                    end,
                    category: cd.category,
                    message: cd.message,
                    severity: cd.severity,
                    url: cd.url,
                    suggested_fixes: cd
                        .fixes
                        .iter()
                        .map(|f| guff_analysis::SuggestedFix {
                            message: f.message.clone(),
                            text_edits: f
                                .edits()
                                .iter()
                                .filter_map(|e| {
                                    Some(guff_analysis::TextEdit {
                                        pos: remap_pos(fset, &e.filename, e.start)?,
                                        end: remap_pos(fset, &e.filename, e.end)?,
                                        new_text: e.new_text.clone(),
                                        empty_non_nil: e.empty_non_nil,
                                    })
                                })
                                .collect(),
                        })
                        .collect(),
                    related: cd
                        .related
                        .iter()
                        .map(|r| guff_analysis::RelatedInformation {
                            pos: remap_pos(fset, r.physical_filename.as_deref().unwrap_or(&r.filename), r.offset).unwrap_or(0),
                            end: if r.end_offset > 0 {
                                remap_pos(fset, r.physical_filename.as_deref().unwrap_or(&r.filename), r.end_offset).unwrap_or(0)
                            } else {
                                0
                            },
                            message: r.message.clone(),
                        })
                        .collect(),
                    column: cd.column_override,
                    line_range: cd
                        .line_range
                        .map(|(from, to)| guff_analysis::LineRange { from, to }),
                },
            ));
        }
        Ok(out)
    }

    /// Store diagnostics for `pkg` using positions from `fset`.
    pub fn put(
        &self,
        pkg: &Package,
        fset: &FileSet,
        mode: HashMode,
        diagnostics: &[(String, Diagnostic)],
    ) -> Result<(), CacheError> {
        let key = self.action_id(pkg, mode)?;
        let mut cached = Vec::with_capacity(diagnostics.len());
        let mut package_clause_names = std::collections::HashMap::new();
        for (action_id, diag) in diagnostics {
            let analyzer = action_id
                .split('@')
                .next()
                .unwrap_or(action_id)
                .to_string();
            // The position `collect_issues` reports, not `fset.position`: a
            // warm run builds its issues from this entry directly (golangci
            // runs `FilenameUnadjuster` on cached issues as well), and an entry
            // on a `//line` template name (`gram.y:3`) slipped past
            // `exclusions.paths` and the generated-file filter.
            let (filename, physical_filename, offset, line, column) = if diag.pos != 0 {
                let pos = guff::Pos(diag.pos as i64);
                let shown = crate::unadjusted_position(fset, pos, &mut package_clause_names);
                let raw = fset.position_for(pos, false);
                let physical = (raw.filename != shown.filename).then_some(raw.filename);
                (shown.filename, physical, raw.offset, shown.line, shown.column)
            } else {
                (String::new(), None, 0, 0, 0)
            };
            let column = diag.column.map_or(column, i64::from);
            let end_offset = if diag.end != 0 {
                fset.position(guff::Pos(diag.end as i64)).offset
            } else {
                0
            };
            cached.push(CachedDiagnostic {
                analyzer,
                filename,
                physical_filename,
                offset,
                end_offset,
                line,
                column,
                category: diag.category.clone(),
                message: diag.message.clone(),
                url: diag.url.clone(),
                severity: diag.severity.clone(),
                column_override: diag.column,
                fixes: gob_round_trip(resolve_fixes(fset, diag)),
                related: diag
                    .related
                    .iter()
                    .map(|info| {
                        let (filename, physical_filename, offset, line, column) = if info.pos != 0 {
                            let p = guff::Pos(i64::from(info.pos));
                            let pos = fset.position(p);
                            let raw = fset.position_for(p, false);
                            let physical = (raw.filename != pos.filename).then_some(raw.filename);
                            (pos.filename, physical, pos.offset, pos.line, pos.column)
                        } else {
                            (String::new(), None, 0, 0, 0)
                        };
                        let end_offset = if info.end != 0 {
                            fset.position(guff::Pos(i64::from(info.end))).offset
                        } else {
                            0
                        };
                        CachedRelated {
                            filename,
                            physical_filename,
                            offset,
                            end_offset,
                            line,
                            column,
                            message: info.message.clone(),
                        }
                    })
                    .collect(),
                line_range: diag.line_range.map(|r| (r.from, r.to)),
            });
        }
        let entry = CachedEntry {
            diagnostics: cached,
            ill_typed: Some(pkg.ill_typed),
            unparsed: Some(pkg.errors.iter().any(|e| e.kind == ErrorKind::Parse)),
        };
        let bytes =
            serde_json::to_vec(&entry).map_err(|e| CacheError::Message(e.to_string()))?;
        let path = self.entry_path(&key);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, &bytes)?;
        fs::rename(&tmp, &path)?;
        self.note_pack_entry(&key, Some(bytes));
        Ok(())
    }

    /// Whether a dependency that is not linted compiles (issue #351), as
    /// [`Self::put_compile_check`] stored it: `Ok(None)` compiles,
    /// `Ok(Some(report))` does not. Keyed like the issues of a root
    /// ([`HashMode::NeedAllDeps`]), so an edit to the package or anything it
    /// imports misses.
    ///
    /// A report made in another directory than `dir` misses as well. That a
    /// package compiles is true in all of them.
    pub fn get_compile_check(&self, pkg: &Package, dir: &Path) -> Result<Option<String>, CacheError> {
        let key = self.action_id(pkg, HashMode::NeedAllDeps)?;
        let bytes = match fs::read(self.compile_check_path(&key)) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(CacheError::Message("missing".into()));
            }
            Err(e) => return Err(e.into()),
        };
        let entry: CachedCompileCheck =
            serde_json::from_slice(&bytes).map_err(|e| CacheError::Message(e.to_string()))?;
        if entry.error.is_some() && entry.dir != dir {
            return Err(CacheError::Message("made in another directory".into()));
        }
        Ok(entry.error)
    }

    /// Store the result [`Self::get_compile_check`] reads.
    pub fn put_compile_check(
        &self,
        pkg: &Package,
        dir: &Path,
        error: Option<&str>,
    ) -> Result<(), CacheError> {
        let key = self.action_id(pkg, HashMode::NeedAllDeps)?;
        let entry = CachedCompileCheck {
            error: error.map(str::to_string),
            dir: error.map(|_| dir.to_path_buf()).unwrap_or_default(),
        };
        let bytes =
            serde_json::to_vec(&entry).map_err(|e| CacheError::Message(e.to_string()))?;
        let path = self.compile_check_path(&key);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let tmp = path.with_extension(format!("tmp.{}.{nanos}", std::process::id()));
        if let Err(e) = fs::write(&tmp, bytes).and_then(|()| fs::rename(&tmp, &path)) {
            let _ = fs::remove_file(&tmp);
            return Err(e.into());
        }
        Ok(())
    }

    fn compile_check_path(&self, action_id_hex: &str) -> PathBuf {
        let prefix = action_id_hex.get(..2).unwrap_or("00");
        self.dir
            .join("compile")
            .join(prefix)
            .join(format!("{action_id_hex}.json"))
    }

    /// Load persisted analyzer facts for `pkg` (golangci `loadPersistedFacts`).
    pub fn get_facts(
        &self,
        pkg: &Package,
        mode: HashMode,
        analyzer: &str,
    ) -> Result<Arc<Vec<Arc<WireFact>>>, CacheError> {
        let key = self.action_id(pkg, mode)?;
        self.facts
            .get(&self.facts_dir(), &key, analyzer)
            .ok_or_else(|| CacheError::Message("missing".into()))
    }

    /// Persist analyzer facts for `pkg` (golangci `persistFactsToCache`), once
    /// [`Self::flush_facts`] is called.
    pub fn put_facts(
        &self,
        pkg: &Package,
        mode: HashMode,
        analyzer: &str,
        facts: Arc<Vec<Arc<WireFact>>>,
    ) -> Result<(), CacheError> {
        let key = self.action_id(pkg, mode)?;
        self.facts.put(&key, &pkg.id, analyzer, facts);
        Ok(())
    }

    /// Write the facts of every [`Self::put_facts`] since the last call.
    pub fn flush_facts(&self) -> Result<(), CacheError> {
        Ok(self.facts.flush(&self.facts_dir())?)
    }

    /// Per working directory like [`Self::pack`], and for the same reason.
    fn facts_dir(&self) -> PathBuf {
        self.dir
            .join("facts")
            .join("segments")
            .join(self.salt_and_cwd_hash(b"facts\n"))
    }

    fn entry_path(&self, action_id_hex: &str) -> PathBuf {
        let prefix = action_id_hex.get(..2).unwrap_or("00");
        self.dir
            .join("issues")
            .join(prefix)
            .join(format!("{action_id_hex}.json"))
    }

    fn action_id(&self, pkg: &Package, mode: HashMode) -> Result<String, CacheError> {
        let pkg_hash = self.package_hash(pkg, mode)?;
        let mut h = Sha256::new();
        h.update(b"action ID\n");
        sha_line(&mut h, &[b"pkgpath ", pkg.pkg_path.as_bytes()]);
        sha_line(&mut h, &[b"pkghash ", pkg_hash.as_bytes()]);
        // The language version the package is checked as: an edit to its
        // module's `go` line changes no source file.
        let go_version = pkg.module.as_ref().map_or("", |m| m.go_version.as_str());
        sha_line(&mut h, &[b"goversion ", go_version.as_bytes()]);
        sha_line(&mut h, &[b"salt ", self.salt.as_bytes()]);
        Ok(hex_encode(&h.finalize()))
    }

    fn package_hash(&self, pkg: &Package, mode: HashMode) -> Result<String, CacheError> {
        {
            let guard = self.pkg_hashes.lock().unwrap();
            if let Some(modes) = guard.get(&pkg.id) {
                if let Some(h) = modes.get(&(mode as u8)) {
                    return Ok(h.clone());
                }
            }
        }
        let computed = self.compute_pkg_hashes(pkg)?;
        let result = computed
            .get(&(mode as u8))
            .cloned()
            .ok_or_else(|| CacheError::Message("hash mode missing".into()))?;
        let mut guard = self.pkg_hashes.lock().unwrap();
        guard.insert(pkg.id.clone(), computed);
        Ok(result)
    }

    fn compute_pkg_hashes(&self, pkg: &Package) -> Result<HashMap<u8, String>, CacheError> {
        let self_hash = self.self_hash(pkg)?;

        // Direct imports: hash each direct dependency's self-hash. Resolve
        // through the registry by import path (stable and complete); fall back
        // to hashing the in-memory import stub only when the dependency was not
        // registered (e.g. `unsafe`, or a synthetic package).
        let mut direct: Vec<(String, String)> = Vec::new();
        for (path, dep) in &pkg.imports {
            if path == "unsafe" || dep.pkg_path == "unsafe" {
                continue;
            }
            let dep_hash = match self.lookup_dep_hash(path, dep) {
                Some(h) => h,
                None => self.self_hash(dep)?,
            };
            direct.push((path.clone(), dep_hash));
        }
        direct.sort();
        let mut h_direct = Sha256::new();
        sha_line(&mut h_direct, &[b"self ", self_hash.as_bytes()]);
        for (path, dep_hash) in &direct {
            sha_line(
                &mut h_direct,
                &[b"import ", path.as_bytes(), b" ", dep_hash.as_bytes()],
            );
        }
        let direct_hash = hex_encode(&h_direct.finalize());

        // All deps: fold in every transitive dependency's self-hash using the
        // flat, sorted, complete `deps` list from `go list`. This is fully
        // deterministic — unlike walking `imports`, whose graph depth varies
        // run to run. Dependencies missing from the registry contribute their
        // path only (still deterministic).
        let mut deps: Vec<&str> = pkg.deps.iter().map(|d| &**d).collect();
        deps.sort();
        deps.dedup();
        let mut h_all = Sha256::new();
        sha_line(&mut h_all, &[b"self ", self_hash.as_bytes()]);
        for dep_path in deps {
            if dep_path == "unsafe" {
                continue;
            }
            let dep_hash = self
                .dep_self_hashes
                .get(dep_path)
                .map_or("", |s| s.as_str());
            sha_line(
                &mut h_all,
                &[b"dep ", dep_path.as_bytes(), b" ", dep_hash.as_bytes()],
            );
        }
        let all_hash = hex_encode(&h_all.finalize());

        let mut out = HashMap::default();
        out.insert(HashMode::NeedOnlySelf as u8, self_hash);
        out.insert(HashMode::NeedDirectDeps as u8, direct_hash);
        out.insert(HashMode::NeedAllDeps as u8, all_hash);
        Ok(out)
    }

    /// Resolve a direct dependency's self-hash from the registry (by import
    /// path, then by id), falling back to `None` when unregistered.
    fn lookup_dep_hash(&self, path: &str, dep: &Package) -> Option<String> {
        self.dep_self_hashes
            .get(path)
            .or_else(|| self.dep_self_hashes.get(&dep.pkg_path))
            .or_else(|| self.dep_self_hashes.get(&dep.id))
            .cloned()
    }

    fn file_hash(&self, path: &Path) -> Result<[u8; 32], CacheError> {
        {
            let guard = self.file_hashes.lock().unwrap();
            if let Some((h, _)) = guard.get(path) {
                return Ok(*h);
            }
        }
        // Hash the bytes the type checker will see (see
        // `source_stash::peek_for_key`): the listing's or the format checks'
        // read when either is stashed (PERF V9-83). While they are in hand,
        // note whether they could hold a `//nolint`: the nolint index would
        // otherwise read the file again only to find out (PERF V9-80).
        let digest = |b: &[u8]| (*blake3::hash(b).as_bytes(), nolint_finder().find(b).is_some());
        let entry = match guff_packages::source_stash::peek_for_key(path, digest) {
            Some(entry) => entry,
            None => digest(&fs::read(path)?),
        };
        self.file_hashes
            .lock()
            .unwrap()
            .insert(path.to_path_buf(), entry);
        Ok(entry.0)
    }

    /// True when this cache hashed `path` and its bytes do not contain the
    /// literal `nolint` — so neither does any `//nolint` directive in it, and
    /// the nolint index has nothing to read there. False when the file was
    /// never hashed (or was invalidated since), or does contain it.
    ///
    /// The bytes are the ones the cache key was computed from: a file edited
    /// after that is as stale here as the key itself is.
    pub fn read_without_nolint(&self, path: &Path) -> bool {
        self.file_hashes
            .lock()
            .unwrap()
            .get(path)
            .is_some_and(|&(_, has_nolint)| !has_nolint)
    }
}

/// The needle [`IssueCache::read_without_nolint`] records — the same literal
/// the nolint index's `scan_file` rejects a file on.
fn nolint_finder() -> &'static memchr::memmem::Finder<'static> {
    static F: std::sync::OnceLock<memchr::memmem::Finder<'static>> = std::sync::OnceLock::new();
    F.get_or_init(|| memchr::memmem::Finder::new(b"nolint"))
}

/// Schema version for the on-disk dep-hash registry. Bump when the fingerprint
/// inputs or the serialized map format change.
///
/// v3: the graph key folds per-package digests instead of one stream.
// v4: files of module-cache modules and of a released GOROOT are keyed by
// path (plus the GOROOT's VERSION) instead of size+mtime (PERF V9-91).
const DEP_HASH_REGISTRY_SCHEMA: u32 = 4;

/// Deterministic fingerprint of the loaded package graph + source file identity.
///
/// Includes package id/path/deps (from `go list`) and each compiled file's
/// path/len/mtime so a content edit invalidates the cached registry even when
/// the import graph is unchanged. Uses metadata rather than content hashes so
/// building the key stays cheap relative to `self_hash`.
///
/// This runs on every cached run, before anything else can start, and stats
/// every compiled file of every package in the graph (all of the standard
/// library and the module's dependencies too). Done as one SHA-256 stream on
/// one thread it was 0.05s of a 0.16s fully cached prometheus run, so each
/// package is digested on its own in parallel and the key hashes the digests
/// in sorted package order.
///
/// Files that cannot change under a fixed path are not stat'ed at all
/// ([`ImmutableRoots`]): on a mid-size repo 12.6k of the graph's 13.7k files
/// sit in the module cache or GOROOT, and their stat pass was the main serial
/// segment left in a warm run (issue #323, decided by the owner: option 2).
fn graph_key_for_packages(packages: &[Arc<Package>]) -> Result<String, CacheError> {
    use rayon::prelude::*;
    let mut pkgs: Vec<&Package> = packages.iter().map(|p| p.as_ref()).collect();
    pkgs.sort_by(|a, b| a.id.cmp(&b.id).then_with(|| a.pkg_path.cmp(&b.pkg_path)));
    let goroot = released_goroot(pkgs.iter().copied());

    let digests: Vec<[u8; 32]> = pkgs
        .par_iter()
        .map(|pkg| package_graph_digest(pkg, goroot.as_ref()))
        .collect::<Result<_, CacheError>>()?;
    let mut h = Sha256::new();
    h.update(format!("dep-hash-registry v{DEP_HASH_REGISTRY_SCHEMA}\n").as_bytes());
    if let Some(g) = &goroot {
        // The toolchain identity stands in for the stat of every GOROOT file.
        sha_line(
            &mut h,
            &[b"goroot ", g.src.to_string_lossy().as_bytes(), b" ", g.identity.as_bytes()],
        );
    }
    for d in &digests {
        h.update(d);
    }
    Ok(hex_encode(&h.finalize()))
}

/// One package's share of [`graph_key_for_packages`]: its id/path, sorted
/// deduplicated deps, and each compiled file's path/len/mtime — or, for a
/// file under [`immutable_dir`], its path alone.
fn package_graph_digest(
    pkg: &Package,
    goroot: Option<&ReleasedGoroot>,
) -> Result<[u8; 32], CacheError> {
    let mut h = Sha256::new();
    // Every line is fed piecewise: the same bytes the `format!` lines used to
    // produce (the key must not change), without a String per dep and per
    // file — this runs for every package of the graph on every cached run
    // (V9-68).
    sha_line(&mut h, &[b"pkg ", pkg.id.as_bytes(), b" ", pkg.pkg_path.as_bytes()]);
    let mut deps: Vec<&str> = pkg.deps.iter().map(|d| &**d).collect();
    deps.sort();
    deps.dedup();
    for dep in deps {
        sha_line(&mut h, &[b"dep ", dep.as_bytes()]);
    }
    let immutable = immutable_dir(pkg, goroot);
    let mut files: Vec<&PathBuf> = pkg.compiled_go_files.iter().collect();
    sort_paths(&mut files);
    for f in files {
        if immutable.is_some_and(|dir| f.starts_with(dir)) {
            sha_line(&mut h, &[b"immutable ", f.to_string_lossy().as_bytes()]);
            continue;
        }
        let meta = fs::metadata(f)?;
        let mtime_nanos = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut len_buf = [0u8; DEC_BUF];
        let mut mtime_buf = [0u8; DEC_BUF];
        sha_line(
            &mut h,
            &[
                b"file ",
                f.to_string_lossy().as_bytes(),
                b" ",
                decimal(&mut len_buf, u128::from(meta.len())),
                b" ",
                decimal(&mut mtime_buf, mtime_nanos),
            ],
        );
    }
    Ok(h.finalize().into())
}

/// Sort `files` into `Path` order (what `files.sort()` gives), comparing
/// bytes when every path is `<same dir>/<plain name>`.
///
/// `Path`'s `Ord` compares parsed components, which is several times the cost
/// of a `memcmp`, and both cache keys sort every package's files on every
/// cached run (the graph key does it for all ~1,600 packages of prometheus,
/// stdlib included: 2.4% of a warm run's CPU, V9-69). A package's files are
/// almost always one directory's: when all paths share the same bytes up to
/// their last `/`, their component lists agree up to the last component, so
/// the order is that of the final names — byte order, as `OsStr` compares —
/// unless a final name is not a plain component (`.`, `..`, or empty after a
/// trailing `/`), which falls back to the component sort. Different
/// directories (cgo output in the build cache) fall back too.
fn sort_paths(files: &mut [&PathBuf]) {
    if cfg!(unix) && same_dir_plain_names(files) {
        files.sort_unstable_by(|a, b| {
            a.as_os_str()
                .as_encoded_bytes()
                .cmp(b.as_os_str().as_encoded_bytes())
        });
    } else {
        files.sort();
    }
}

/// Whether every path is `<dir>/<name>` with the same `<dir>` bytes and a
/// plain `<name>` (not empty, `.` or `..`). Unix separators only: callers use
/// it under `cfg!(unix)`.
fn same_dir_plain_names(files: &[&PathBuf]) -> bool {
    // (length of the directory part including its `/`, whether the name is plain)
    fn split(b: &[u8]) -> (usize, bool) {
        let cut = b.iter().rposition(|&c| c == b'/').map_or(0, |i| i + 1);
        let name = &b[cut..];
        (cut, !name.is_empty() && name != b"." && name != b"..")
    }
    let Some(first) = files.first() else {
        return true;
    };
    let first = first.as_os_str().as_encoded_bytes();
    let (dir_len, plain) = split(first);
    if !plain {
        return false;
    }
    let dir = &first[..dir_len];
    files[1..].iter().all(|p| {
        let b = p.as_os_str().as_encoded_bytes();
        let (len, plain) = split(b);
        plain && len == dir_len && &b[..len] == dir
    })
}

/// Feed `parts` and a trailing `\n` to `h`: the bytes of
/// `format!("{}{}...\n", parts...)` without building the String.
fn sha_line(h: &mut Sha256, parts: &[&[u8]]) {
    for p in parts {
        h.update(p);
    }
    h.update(b"\n");
}

/// Enough digits for `u128::MAX` (39).
const DEC_BUF: usize = 40;

/// `n` in decimal, as `format!("{n}")` would write it, in `buf`.
fn decimal(buf: &mut [u8; DEC_BUF], mut n: u128) -> &[u8] {
    let mut i = DEC_BUF;
    if let Ok(mut small) = u64::try_from(n) {
        // Every real length and mtime: skip the 128-bit division libcall.
        loop {
            i -= 1;
            buf[i] = b'0' + (small % 10) as u8;
            small /= 10;
            if small == 0 {
                return &buf[i..];
            }
        }
    }
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    &buf[i..]
}

#[derive(Debug, Serialize, Deserialize)]
struct DepHashRegistryFile {
    schema: u32,
    /// Sorted for stable on-disk representation (load order does not matter).
    entries: Vec<(String, String)>,
}

fn load_dep_hash_registry(path: &Path) -> Option<HashMap<String, String>> {
    let bytes = fs::read(path).ok()?;
    let parsed: DepHashRegistryFile = serde_json::from_slice(&bytes).ok()?;
    if parsed.schema != DEP_HASH_REGISTRY_SCHEMA {
        return None;
    }
    Some(parsed.entries.into_iter().collect())
}

fn save_dep_hash_registry(
    path: &Path,
    map: &HashMap<String, String>,
) -> Result<(), CacheError> {
    let mut entries: Vec<(String, String)> = map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let file = DepHashRegistryFile {
        schema: DEP_HASH_REGISTRY_SCHEMA,
        entries,
    };
    let bytes =
        serde_json::to_vec(&file).map_err(|e| CacheError::Message(e.to_string()))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    // Atomic-ish: write temp then rename so a crash mid-write cannot leave a
    // half-parsed registry that we'd treat as authoritative.
    let tmp = path.with_extension("bin.tmp");
    fs::write(&tmp, &bytes)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn remap_pos(fset: &FileSet, filename: &str, offset: i64) -> Option<u32> {
    if filename.is_empty() {
        return None;
    }
    for file in fset.files() {
        if file.name() == filename {
            return Some(file.pos(offset).0 as u32);
        }
    }
    // Basename fallback when absolute paths differ across machines.
    let base = Path::new(filename)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(filename);
    for file in fset.files() {
        let name = file.name();
        if Path::new(name).file_name().and_then(|s| s.to_str()) == Some(base) {
            return Some(file.pos(offset).0 as u32);
        }
    }
    None
}

fn hex_encode(bytes: impl AsRef<[u8]>) -> String {
    // Lower-case, zero-padded hex via a lookup table — same output as
    // `format!("{b:02x}")` but without a per-byte String alloc + format machinery.
    // This is on the cache-key path (once per file/package hash), so it runs
    // thousands of times per invocation. Mirrors guff-fmt's fmt_cache::hex_encode.
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = bytes.as_ref();
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0xf) as usize] as char);
    }
    s
}

/// Partition packages into cache hits and misses; load hit diagnostics.
pub fn load_from_cache(
    cache: &IssueCache,
    packages: &[Arc<Package>],
) -> (Vec<(String, Diagnostic)>, Vec<Arc<Package>>, CacheStats) {
    let mut cached = Vec::new();
    let mut to_analyze = Vec::new();
    let mut stats = CacheStats::default();
    for pkg in packages {
        let fset = match pkg.fset.as_ref() {
            Some(f) => f,
            None => {
                stats.misses += 1;
                stats.miss_packages.push(pkg.pkg_path.clone());
                to_analyze.push(Arc::clone(pkg));
                continue;
            }
        };
        match cache.get(pkg, fset, HashMode::NeedAllDeps) {
            Ok(diags) => {
                stats.hits += 1;
                stats.hit_packages.push(pkg.pkg_path.clone());
                cached.extend(diags);
            }
            Err(_) => {
                stats.misses += 1;
                stats.miss_packages.push(pkg.pkg_path.clone());
                to_analyze.push(Arc::clone(pkg));
            }
        }
    }
    (cached, to_analyze, stats)
}

/// Persist diagnostics for packages that were freshly analyzed.
pub fn save_to_cache(
    cache: &IssueCache,
    packages: &[Arc<Package>],
    diagnostics: &[(String, Diagnostic)],
) {
    let mut per_pkg: HashMap<String, Vec<(String, Diagnostic)>> = HashMap::default();
    for (action_id, diag) in diagnostics {
        let pkg_path = action_id.split('@').nth(1).unwrap_or("");
        per_pkg
            .entry(pkg_path.to_string())
            .or_default()
            .push((action_id.clone(), diag.clone()));
    }
    for pkg in packages {
        let Some(fset) = pkg.fset.as_ref() else {
            continue;
        };
        let diags = per_pkg.remove(&pkg.pkg_path).unwrap_or_default();
        let _ = cache.put(pkg, fset, HashMode::NeedAllDeps, &diags);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use guff::position::FileSet;
    use std::sync::Arc;
    use tempfile::TempDir;

    #[test]
    fn salt_changes_with_each_go_env_value() {
        // golangci-lint 2.16.0's `computeGoEnvSalt`: GOOS, GOARCH and
        // CGO_ENABLED each split the cache; the same values share it.
        let env = |os: &str, arch: &str, cgo: &str| {
            go_env_salt_text(&format!(
                r#"{{"CGO_ENABLED": "{cgo}", "GOARCH": "{arch}", "GOOS": "{os}"}}"#
            ))
        };
        let salt = |go_env: &str| build_salt("v", &["govet"], &[], "s", "go1.27.1", go_env);
        let base = env("linux", "amd64", "1");
        assert_eq!(base, "GOOS=\"linux\"\nGOARCH=\"amd64\"\nCGO_ENABLED=\"1\"\n");
        assert_eq!(salt(&base), salt(&env("linux", "amd64", "1")));
        assert_ne!(salt(&base), salt(&env("linux", "386", "1")));
        assert_ne!(salt(&base), salt(&env("darwin", "amd64", "1")));
        assert_ne!(salt(&base), salt(&env("linux", "amd64", "0")));
        // A failed `go env` (upstream only warns) leaves the rest of the salt.
        assert_eq!(go_env_salt_text("not json"), "");
        assert_ne!(salt(&base), salt(""));
    }

    // Unix only: on Windows, std's program lookup falls back to the parent's
    // PATH and the system directories when the child's PATH has no `go`, so
    // an empty child PATH still finds the CI toolchain.
    #[cfg(unix)]
    #[test]
    fn go_env_probe_without_go_yields_an_empty_salt() {
        // The probe runs on a helper thread; a `go` that cannot be spawned
        // still comes back as the empty salt rather than a panic or a hang.
        let dir = TempDir::new().unwrap();
        let env = vec![format!("PATH={}", dir.path().display())];
        assert_eq!(GoEnvProbe::start(env).finish(), "");
    }

    #[test]
    fn hex_encode_matches_format() {
        // The lookup-table encoder must be byte-for-byte identical to the old
        // `format!("{b:02x}")`: cache keys are built from its output, so any
        // divergence would silently invalidate every cached package.
        for bytes in [
            vec![],
            vec![0x00],
            vec![0x0f],
            vec![0xff],
            vec![0x00, 0x0f, 0xff, 0xa5, 0x5a],
            (0u8..=255).collect::<Vec<_>>(),
        ] {
            let want: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(hex_encode(&bytes), want, "mismatch for {bytes:?}");
        }
    }

    #[test]
    fn sha256_keys_are_standard_sha256() {
        // Every on-disk cache key is a SHA-256 hex digest. sha2 picks its
        // compression backend at runtime (the ARMv8 / SHA-NI instructions when
        // the CPU has them, software otherwise; 0.10 had no hardware path on
        // aarch64 without the C `asm` feature — PERF V9-65), so pin the FIPS
        // 180-2 vectors: a backend or crate bump that changed a digest would
        // silently miss every existing cache entry. The 1,000,000-byte input
        // runs many blocks through one `compress` call, the multi-block path.
        let digest = |data: &[u8]| {
            let mut h = Sha256::new();
            h.update(data);
            hex_encode(h.finalize())
        };
        assert_eq!(
            digest(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            digest(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(
            digest(&vec![b'a'; 1_000_000]),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    fn pkg_with_file(dir: &Path, name: &str, body: &str) -> Arc<Package> {
        let path = dir.join(name);
        fs::write(&path, body).unwrap();
        let fset = FileSet::new();
        let _file = fset.add_file(path.to_str().unwrap(), -1, body.len() as i64);
        Arc::new(Package {
            id: "example.com/p".into(),
            pkg_path: "example.com/p".into(),
            dir: dir.to_path_buf(),
            compiled_go_files: vec![path],
            fset: Some(fset),
            ..Package::default()
        })
    }

    #[test]
    fn facts_put_get_roundtrip() {
        use guff_analysis::{ensure_builtin_fact_decoders, StringFact};
        ensure_builtin_fact_decoders();
        let tmp = TempDir::new().unwrap();
        let cache = IssueCache::open(tmp.path().to_path_buf(), "salt-v1").unwrap();
        let pkg_dir = tmp.path().join("src");
        fs::create_dir_all(&pkg_dir).unwrap();
        let pkg = pkg_with_file(&pkg_dir, "a.go", "package p\n");
        let facts = Arc::new(vec![Arc::new(WireFact {
            pkg_path: "example.com/p".into(),
            object_path: "V".into(),
            fact: Box::new(StringFact("hi".into())),
        })]);
        cache
            .put_facts(&pkg, HashMode::NeedAllDeps, "deprecated", facts)
            .unwrap();
        cache.flush_facts().unwrap();
        let next_run = IssueCache::open(tmp.path().to_path_buf(), "salt-v1").unwrap();
        let loaded = next_run
            .get_facts(&pkg, HashMode::NeedAllDeps, "deprecated")
            .unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(
            loaded[0].to_json().unwrap(),
            br#"["example.com/p","V","StringFact",{"s":"hi"}]"#
        );
        let other_salt = IssueCache::open(tmp.path().to_path_buf(), "salt-v2").unwrap();
        assert!(other_salt
            .get_facts(&pkg, HashMode::NeedAllDeps, "deprecated")
            .is_err());
        assert!(next_run
            .get_facts(&pkg, HashMode::NeedAllDeps, "other")
            .is_err());
    }

    #[test]
    fn put_get_roundtrip() {
        let tmp = TempDir::new().unwrap();
        let cache = IssueCache::open(tmp.path().to_path_buf(), "salt-v1").unwrap();
        let pkg_dir = tmp.path().join("src");
        fs::create_dir_all(&pkg_dir).unwrap();
        let pkg = pkg_with_file(&pkg_dir, "a.go", "package p\n");
        let fset = pkg.fset.as_ref().unwrap();
        let file = &fset.files()[0];
        let pos = file.pos(0).0 as u32;
        let diags = vec![(
            "errcheck@example.com/p".into(),
            Diagnostic {
                pos,
                message: "unchecked error".into(),
                ..Diagnostic::default()
            },
        )];
        cache
            .put(&pkg, fset, HashMode::NeedAllDeps, &diags)
            .unwrap();
        let loaded = cache.get(&pkg, fset, HashMode::NeedAllDeps).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].1.message, "unchecked error");
        assert_eq!(loaded[0].0, "errcheck@example.com/p");
    }

    /// A warm run must see the same fixes and related information a cold one
    /// does: golangci caches both (they are on its issues). guff's entries
    /// used to drop them, so a warm `--fix` changed nothing and ST1019's
    /// `(related information)` issue vanished.
    #[test]
    fn fixes_and_related_survive_the_cache() {
        use guff_analysis::{RelatedInformation, SuggestedFix, TextEdit};
        let tmp = TempDir::new().unwrap();
        let cache = IssueCache::open(tmp.path().to_path_buf(), "salt-v1").unwrap();
        let pkg_dir = tmp.path().join("src");
        fs::create_dir_all(&pkg_dir).unwrap();
        let body = "package p\n\n// recieved\n";
        let pkg = pkg_with_file(&pkg_dir, "a.go", body);
        let fset = pkg.fset.as_ref().unwrap();
        let file = &fset.files()[0];
        let at = |off: i64| file.pos(off).0 as u32;
        let diags = vec![(
            "misspell@example.com/p".into(),
            Diagnostic {
                pos: at(14),
                end: at(22),
                message: "m".into(),
                suggested_fixes: vec![
                    SuggestedFix {
                        message: String::new(),
                        text_edits: vec![
                            TextEdit { pos: at(14), end: at(22), new_text: "received".into(), empty_non_nil: false },
                            // Ends past the file: dropped, as `isOutsideFile` does.
                            TextEdit { pos: at(14), end: at(0) + body.len() as u32 + 1, new_text: "x".into(), empty_non_nil: false },
                            // No end: `End = Pos`.
                            TextEdit { pos: at(11), end: 0, new_text: "y".into(), empty_non_nil: false },
                            // `[]byte("")`: json `""` cold, but gob drops the
                            // empty slice, so upstream's warm run says `null`.
                            TextEdit::bytes(at(22), at(23), ""),
                        ],
                    },
                    SuggestedFix { message: "message only".into(), text_edits: Vec::new() },
                ],
                related: vec![RelatedInformation { pos: at(0), end: 0, message: "rel".into() }],
                ..Diagnostic::default()
            },
        )];
        cache.put(&pkg, fset, HashMode::NeedAllDeps, &diags).unwrap();

        let name = file.name().to_string();
        let hit = cache.get_cached(&pkg, HashMode::NeedAllDeps).unwrap();
        let d = &hit.diagnostics[0];
        assert_eq!(
            d.fixes,
            vec![
                ResolvedFix {
                    message: String::new(),
                    edits: Some(vec![
                        ResolvedEdit { filename: name.clone(), start: 14, end: 22, new_text: "received".into(), empty_non_nil: false },
                        ResolvedEdit { filename: name.clone(), start: 11, end: 11, new_text: "y".into(), empty_non_nil: false },
                        ResolvedEdit { filename: name.clone(), start: 22, end: 23, new_text: String::new(), empty_non_nil: false },
                    ]),
                },
                ResolvedFix { message: "message only".into(), edits: None },
            ]
        );
        assert_eq!(d.related.len(), 1);
        assert_eq!((d.related[0].line, d.related[0].column), (1, 1));
        assert_eq!(d.related[0].message, "rel");

        // The `FileSet` path rebuilds the same diagnostic.
        let loaded = cache.get(&pkg, fset, HashMode::NeedAllDeps).unwrap();
        let fixes = &loaded[0].1.suggested_fixes;
        assert_eq!(fixes.len(), 2);
        assert_eq!(fixes[0].text_edits[0].pos, at(14));
        assert_eq!(fixes[0].text_edits[0].end, at(22));
        assert!(!fixes[0].text_edits[0].empty_non_nil);
        assert!(!fixes[0].text_edits[2].empty_non_nil);
        assert_eq!(loaded[0].1.related[0].pos, at(0));
    }

    /// The entry remembers whether the package was ill-typed: a cache hit is
    /// never type checked, and the nolint index needs to know whether its
    /// files parse. An entry written before that was recorded says nothing.
    #[test]
    fn get_cached_returns_ill_typed() {
        let tmp = TempDir::new().unwrap();
        let cache = IssueCache::open(tmp.path().to_path_buf(), "salt-v1").unwrap();
        let pkg_dir = tmp.path().join("src");
        fs::create_dir_all(&pkg_dir).unwrap();
        let healthy = pkg_with_file(&pkg_dir, "a.go", "package p\n");
        let fset = healthy.fset.as_ref().unwrap();
        cache.put(&healthy, fset, HashMode::NeedAllDeps, &[]).unwrap();
        assert_eq!(cache.get_cached(&healthy, HashMode::NeedAllDeps).unwrap().ill_typed, Some(false));

        let broken = Package {
            id: healthy.id.clone(),
            pkg_path: healthy.pkg_path.clone(),
            dir: healthy.dir.clone(),
            compiled_go_files: healthy.compiled_go_files.clone(),
            fset: healthy.fset.clone(),
            ill_typed: true,
            ..Package::default()
        };
        cache.put(&broken, fset, HashMode::NeedAllDeps, &[]).unwrap();
        assert_eq!(cache.get_cached(&broken, HashMode::NeedAllDeps).unwrap().ill_typed, Some(true));

        // A type error is not a file that does not parse.
        let unparsed = |p: &Package| cache.get_cached(p, HashMode::NeedAllDeps).unwrap().unparsed;
        assert_eq!(unparsed(&broken), Some(false));
        let mut errors = vec![guff_packages::Error {
            pos: String::new(),
            msg: String::new(),
            kind: ErrorKind::Parse,
        }];
        errors.extend(broken.errors.iter().cloned());
        let broken = Package { errors, ..broken };
        cache.put(&broken, fset, HashMode::NeedAllDeps, &[]).unwrap();
        assert_eq!(unparsed(&broken), Some(true));

        let key = cache.action_id(&broken, HashMode::NeedAllDeps).unwrap();
        fs::write(cache.entry_path(&key), br#"{"diagnostics":[]}"#).unwrap();
        assert_eq!(cache.get_cached(&broken, HashMode::NeedAllDeps).unwrap().ill_typed, None);
    }

    /// PERF V9-87: the run's entries land in one pack file; the next run
    /// answers from it alone, rewrites it only when it needed an entry the
    /// pack lacked, keeps what it restores (`ill_typed` included) byte for
    /// byte, prunes unused entries once they are the bulk, and reads a torn
    /// pack as empty.
    #[test]
    fn issue_pack_answers_rewrites_and_prunes() {
        let tmp = TempDir::new().unwrap();
        let src = tmp.path().join("src");
        let pkg = |i: usize| {
            let dir = src.join(format!("p{i}"));
            fs::create_dir_all(&dir).unwrap();
            let p = format!("example.com/p{i}");
            let pkg = pkg_with_files(&dir, &p, &p, &[("a.go", &format!("package p{i}\n"))]);
            if i % 2 == 0 {
                return pkg;
            }
            Arc::new(Package {
                ill_typed: true,
                ..(*pkg).clone()
            })
        };
        let open = || IssueCache::open(tmp.path().join("cache"), "salt-v1").unwrap();
        let fset = FileSet::new();
        let put = |c: &IssueCache, i: usize| c.put(&pkg(i), &fset, HashMode::NeedAllDeps, &[]).unwrap();
        let get = |c: &IssueCache, i: usize| c.get_cached(&pkg(i), HashMode::NeedAllDeps).map(|r| r.ill_typed);
        let entry_files = || -> Vec<PathBuf> {
            let mut out = Vec::new();
            for d in fs::read_dir(tmp.path().join("cache/issues")).unwrap() {
                let d = d.unwrap().path();
                if d.file_name().unwrap() == "pack" {
                    continue;
                }
                for f in fs::read_dir(&d).unwrap() {
                    out.push(f.unwrap().path());
                }
            }
            out
        };

        // A cold run stores entries and writes the pack.
        let c = open();
        assert!(get(&c, 0).is_err());
        put(&c, 0);
        put(&c, 1);
        c.finish_pack();
        let pack_path = c.pack().path.clone();
        assert!(pack_path.exists());

        // The pack alone answers the next run, `ill_typed` included.
        for f in entry_files() {
            fs::remove_file(f).unwrap();
        }
        let c = open();
        assert_eq!(get(&c, 0).unwrap(), Some(false));
        assert_eq!(get(&c, 1).unwrap(), Some(true));
        // A run the pack fully answered does not rewrite it.
        fs::write(&pack_path, fs::read(&pack_path).unwrap()).unwrap();
        let before = fs::metadata(&pack_path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        c.finish_pack();
        assert_eq!(fs::metadata(&pack_path).unwrap().modified().unwrap(), before);

        // An entry the pack lacks is read from its file, and the rewrite
        // keeps the unused old entries while they are few.
        let c = open();
        put(&c, 2);
        let c = open();
        assert_eq!(get(&c, 2).unwrap(), Some(false));
        c.finish_pack();
        for f in entry_files() {
            fs::remove_file(f).unwrap();
        }
        let c = open();
        for i in 0..3 {
            assert!(get(&c, i).is_ok(), "p{i}");
        }

        // Unused entries go once they are the bulk of the pack.
        let c = open();
        for i in 10..80 {
            put(&c, i);
        }
        c.finish_pack();
        let c = open();
        put(&c, 3);
        c.finish_pack();
        for f in entry_files() {
            fs::remove_file(f).unwrap();
        }
        let c = open();
        assert!(get(&c, 3).is_ok());
        assert!(get(&c, 0).is_err());
        assert!(get(&c, 10).is_err());

        // An entry the pack cannot parse is read from its file and replaced.
        let c = open();
        put(&c, 4);
        let key4 = c.action_id(&pkg(4), HashMode::NeedAllDeps).unwrap();
        c.finish_pack();
        let bytes = fs::read(&pack_path).unwrap();
        let entry4 = fs::read(c.entry_path(&key4)).unwrap();
        let mut bad = entry4.clone();
        bad[0] = b'x';
        let at = bytes.windows(entry4.len()).position(|w| w == entry4.as_slice()).unwrap();
        let mut torn = bytes.clone();
        torn[at..at + bad.len()].copy_from_slice(&bad);
        fs::write(&pack_path, &torn).unwrap();
        let c = open();
        assert_eq!(get(&c, 4).unwrap(), Some(false));
        c.finish_pack();
        assert_eq!(fs::read(&pack_path).unwrap(), bytes);

        // Another salt has its own pack; a torn pack reads as empty.
        let other = IssueCache::open(tmp.path().join("cache"), "salt-v2").unwrap();
        assert_ne!(other.pack().path, pack_path);
        let bytes = fs::read(&pack_path).unwrap();
        fs::write(&pack_path, &bytes[..bytes.len() - 2]).unwrap();
        assert!(open().pack().index.is_empty());
        fs::write(&pack_path, b"IPACK 1\nkey 99\n{}\nEND\n").unwrap();
        assert!(open().pack().index.is_empty());
        fs::write(&pack_path, b"IPACK 1\nkey 2\n{}\nEND\nmore").unwrap();
        assert!(open().pack().index.is_empty());
        fs::write(&pack_path, b"IPACK 1\nkey 2\n{}\nEND\n").unwrap();
        assert_eq!(open().pack().index.len(), 1);
    }

    #[test]
    fn content_change_misses() {
        let tmp = TempDir::new().unwrap();
        let cache = IssueCache::open(tmp.path().to_path_buf(), "salt-v1").unwrap();
        let pkg_dir = tmp.path().join("src");
        fs::create_dir_all(&pkg_dir).unwrap();
        let pkg = pkg_with_file(&pkg_dir, "a.go", "package p\n");
        let fset = pkg.fset.as_ref().unwrap();
        cache
            .put(&pkg, fset, HashMode::NeedAllDeps, &[])
            .unwrap();
        assert!(cache.get(&pkg, fset, HashMode::NeedAllDeps).is_ok());

        // New IssueCache instance (clears in-memory file hash) + mutated file.
        let cache2 = IssueCache::open(tmp.path().to_path_buf(), "salt-v1").unwrap();
        fs::write(pkg.compiled_go_files[0].as_path(), "package p\n// changed\n").unwrap();
        assert!(cache2.get(&pkg, fset, HashMode::NeedAllDeps).is_err());
    }

    #[test]
    fn salt_change_misses() {
        let tmp = TempDir::new().unwrap();
        let pkg_dir = tmp.path().join("src");
        fs::create_dir_all(&pkg_dir).unwrap();
        let pkg = pkg_with_file(&pkg_dir, "a.go", "package p\n");
        let fset = pkg.fset.as_ref().unwrap();
        let c1 = IssueCache::open(tmp.path().to_path_buf(), "salt-a").unwrap();
        c1.put(&pkg, fset, HashMode::NeedAllDeps, &[]).unwrap();
        let c2 = IssueCache::open(tmp.path().to_path_buf(), "salt-b").unwrap();
        assert!(c2.get(&pkg, fset, HashMode::NeedAllDeps).is_err());
    }

    #[test]
    fn invalidate_paths_forces_miss_without_new_cache() {
        let tmp = TempDir::new().unwrap();
        let mut cache = IssueCache::open(tmp.path().to_path_buf(), "salt-v1").unwrap();
        let pkg_dir = tmp.path().join("src");
        fs::create_dir_all(&pkg_dir).unwrap();
        let pkg = pkg_with_file(&pkg_dir, "a.go", "package p\n");
        let fset = pkg.fset.as_ref().unwrap();
        cache
            .set_dep_hashes(std::slice::from_ref(&pkg))
            .unwrap();
        cache
            .put(&pkg, fset, HashMode::NeedAllDeps, &[])
            .unwrap();
        assert!(cache.get(&pkg, fset, HashMode::NeedAllDeps).is_ok());

        fs::write(pkg.compiled_go_files[0].as_path(), "package p\n// changed\n").unwrap();
        cache
            .invalidate_paths(&pkg.compiled_go_files, std::slice::from_ref(&pkg))
            .unwrap();
        assert!(
            cache.get(&pkg, fset, HashMode::NeedAllDeps).is_err(),
            "content edit + invalidate_paths must miss"
        );
    }

    /// What `file_hash` saw decides `read_without_nolint`: hashed and free of
    /// the literal, yes; holding it (even outside a comment), never hashed, or
    /// invalidated since, no — the nolint index then reads the file itself.
    #[test]
    fn read_without_nolint_reports_only_hashed_bytes_without_the_literal() {
        let tmp = TempDir::new().unwrap();
        let mut cache = IssueCache::open(tmp.path().to_path_buf(), "salt-v1").unwrap();
        let dir = tmp.path().join("src");
        fs::create_dir_all(&dir).unwrap();
        let plain = dir.join("plain.go");
        let directive = dir.join("directive.go");
        let literal = dir.join("literal.go");
        let unhashed = dir.join("unhashed.go");
        fs::write(&plain, "package p\n\nfunc f() {}\n").unwrap();
        fs::write(&directive, "package p\n\nfunc g() {} //nolint:unused\n").unwrap();
        fs::write(&literal, "package p\n\nconst s = \"nolint\"\n").unwrap();
        fs::write(&unhashed, "package p\n").unwrap();
        for f in [&plain, &directive, &literal] {
            cache.file_hash(f).unwrap();
        }
        assert!(cache.read_without_nolint(&plain));
        assert!(!cache.read_without_nolint(&directive));
        assert!(!cache.read_without_nolint(&literal));
        assert!(!cache.read_without_nolint(&unhashed));

        // `--watch` drops an edited file's entry; until it is hashed again
        // nothing is known about it.
        fs::write(&plain, "package p\n\nfunc f() {} //nolint\n").unwrap();
        cache.invalidate_paths(std::slice::from_ref(&plain), &[]).unwrap();
        assert!(!cache.read_without_nolint(&plain));
        cache.file_hash(&plain).unwrap();
        assert!(!cache.read_without_nolint(&plain));
    }

    #[test]
    fn clean_removes_dir() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("guff-cache");
        fs::create_dir_all(dir.join("issues")).unwrap();
        fs::write(dir.join("issues/x"), b"1").unwrap();
        clean_cache(&dir).unwrap();
        assert!(!dir.exists());
    }

    #[test]
    fn is_under_go_cache_prefix_and_cgo_basename() {
        let cache = PathBuf::from("/tmp/gocache");
        assert!(is_under_go_cache(
            Path::new("/tmp/gocache/abc/_cgo_gotypes.go"),
            Some(&cache)
        ));
        assert!(is_under_go_cache(
            Path::new("/elsewhere/_cgo_gotypes.go"),
            Some(&cache)
        ));
        assert!(!is_under_go_cache(
            Path::new("/tmp/src/main.go"),
            Some(&cache)
        ));
        assert!(!is_under_go_cache(Path::new("/tmp/gocache/x.go"), None));
    }

    #[test]
    fn ensure_go_cache_env_injects_when_missing() {
        let mut env = vec!["PATH=/bin".into()];
        ensure_go_cache_env(&mut env);
        assert!(
            env.iter().any(|e| e.starts_with("GOCACHE=")),
            "expected GOCACHE injection, got {env:?}"
        );
        let before = env.clone();
        ensure_go_cache_env(&mut env);
        assert_eq!(env, before, "second call must be idempotent");
    }

    fn pkg_with_files(dir: &Path, id: &str, pkg_path: &str, files: &[(&str, &str)]) -> Arc<Package> {
        let mut paths = Vec::new();
        for (name, body) in files {
            let path = dir.join(name);
            fs::write(&path, body).unwrap();
            paths.push(path);
        }
        Arc::new(Package {
            id: id.into(),
            pkg_path: pkg_path.into(),
            dir: dir.to_path_buf(),
            compiled_go_files: paths,
            ..Package::default()
        })
    }

    /// The `format!` implementations the keys were built with before V9-68,
    /// kept verbatim: every cache key on disk (dep-hash registry name, action
    /// ids) was derived from these bytes, so the piecewise versions must
    /// reproduce them exactly or every user's cache silently goes cold.
    mod format_reference {
        use super::super::*;

        pub fn package_graph_digest(pkg: &Package) -> [u8; 32] {
            let mut h = Sha256::new();
            h.update(format!("pkg {} {}\n", pkg.id, pkg.pkg_path).as_bytes());
            let mut deps: Vec<&str> = pkg.deps.iter().map(|d| &**d).collect();
            deps.sort();
            deps.dedup();
            for dep in deps {
                h.update(format!("dep {dep}\n").as_bytes());
            }
            let mut files: Vec<&PathBuf> = pkg.compiled_go_files.iter().collect();
            files.sort();
            for f in files {
                let meta = fs::metadata(f).unwrap();
                let mtime_nanos = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                h.update(
                    format!("file {} {} {}\n", f.to_string_lossy(), meta.len(), mtime_nanos)
                        .as_bytes(),
                );
            }
            h.finalize().into()
        }

        pub fn self_hash(cache: &IssueCache, pkg: &Package) -> String {
            let mut files: Vec<PathBuf> = pkg.compiled_go_files.clone();
            files.sort();
            let mut h = Blake3::new();
            h.update(b"package hash\n");
            h.update(format!("pkgpath {}\n", pkg.pkg_path).as_bytes());
            for f in &files {
                let fh = cache.file_hash(f).unwrap();
                let display = f.to_string_lossy();
                h.update(format!("file {display} {}\n", hex_encode(&fh)).as_bytes());
            }
            hex_encode(h.finalize().as_bytes())
        }

        pub fn action_id(cache: &IssueCache, pkg: &Package, pkg_hash: &str) -> String {
            let mut h = Sha256::new();
            h.update(b"action ID\n");
            h.update(format!("pkgpath {}\n", pkg.pkg_path).as_bytes());
            h.update(format!("pkghash {pkg_hash}\n").as_bytes());
            let go_version = pkg.module.as_ref().map_or("", |m| m.go_version.as_str());
            h.update(format!("goversion {go_version}\n").as_bytes());
            h.update(format!("salt {}\n", cache.salt).as_bytes());
            hex_encode(&h.finalize())
        }

        /// (direct, all) of the old `compute_pkg_hashes`, given its
        /// already-resolved `direct` pairs (resolution itself is unchanged).
        pub fn dep_hashes(
            cache: &IssueCache,
            pkg: &Package,
            self_hash: &str,
            direct: &[(String, String)],
        ) -> (String, String) {
            let mut h_direct = Sha256::new();
            h_direct.update(format!("self {self_hash}\n").as_bytes());
            for (path, dep_hash) in direct {
                h_direct.update(format!("import {path} {dep_hash}\n").as_bytes());
            }
            let mut deps = pkg.deps.clone();
            deps.sort();
            deps.dedup();
            let mut h_all = Sha256::new();
            h_all.update(format!("self {self_hash}\n").as_bytes());
            for dep_path in &deps {
                if &**dep_path == "unsafe" {
                    continue;
                }
                let dep_hash = cache.dep_self_hashes.get(&**dep_path).cloned().unwrap_or_default();
                h_all.update(format!("dep {dep_path} {dep_hash}\n").as_bytes());
            }
            (hex_encode(&h_direct.finalize()), hex_encode(&h_all.finalize()))
        }
    }

    #[test]
    fn sort_paths_matches_path_order() {
        // Byte order and component order disagree once the directory differs
        // (`a/b` vs `a.b`: `/` sorts after `.` as a byte, but `a` < `a.b` as a
        // component), and on `.`/`..`/trailing-`/` names; those must take the
        // component sort. Same-directory plain names must give the same order.
        let sets: &[&[&str]] = &[
            &[],
            &["/m/p/b.go"],
            &["/m/p/z.go", "/m/p/a.go", "/m/p/a_test.go", "/m/p/A.go", "/m/p/a.go"],
            &["/m/p/x.go", "/m/p.q/a.go", "/m/p/a.go"],
            &["/m/a/b.go", "/m/a.b/c.go"],
            &["/m/p/b.go", "/m/p/.", "/m/p/a.go"],
            &["/m/p/b.go", "/m/p/..", "/m/p/a.go"],
            &["/m/p/b.go", "/m/p/", "/m/p/a.go"],
            &["/m/p/./b.go", "/m/p/a.go"],
            &["/m//p/b.go", "/m/p/a.go", "/m//p/a.go"],
            &["/m//p/b.go", "/m//p/a.go"],
            &["b.go", "a.go", "c.go"],
            &["b.go", "./a.go"],
            &["/cache/x/_cgo_gotypes.go", "/m/p/a.go", "/cache/x/a.cgo1.go"],
            &["/m/p/b\u{e9}.go", "/m/p/b.go", "/m/p/bz.go", "/m/p/b-.go"],
        ];
        for set in sets {
            let owned: Vec<PathBuf> = set.iter().map(PathBuf::from).collect();
            let mut want: Vec<&PathBuf> = owned.iter().collect();
            want.sort();
            let mut got: Vec<&PathBuf> = owned.iter().collect();
            sort_paths(&mut got);
            assert_eq!(got, want, "{set:?}");
        }
        assert!(same_dir_plain_names(&[&PathBuf::from("/m/p/a.go"), &PathBuf::from("/m/p/b.go")]));
        assert!(!same_dir_plain_names(&[&PathBuf::from("/m/p/a.go"), &PathBuf::from("/m/q/b.go")]));
        assert!(!same_dir_plain_names(&[&PathBuf::from("/m/p/a.go"), &PathBuf::from("/m/p/.")]));
    }

    #[test]
    fn decimal_matches_format() {
        let cases: [u128; 9] = [
            0,
            7,
            10,
            1_234_567,
            u64::MAX as u128 - 1,
            u64::MAX as u128,
            u64::MAX as u128 + 1,
            1_765_000_000_123_456_789,
            u128::MAX,
        ];
        for n in cases {
            let mut buf = [0u8; DEC_BUF];
            assert_eq!(decimal(&mut buf, n), n.to_string().as_bytes(), "{n}");
        }
    }

    #[test]
    fn piecewise_keys_match_the_format_built_keys() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("p");
        fs::create_dir_all(&dir).unwrap();
        // Several files (sorted out of order), an empty one, and a large one.
        let mut pkg = (*pkg_with_files(
            &dir,
            "example.com/p [example.com/p.test]",
            "example.com/p",
            &[("z.go", "package p\n"), ("a.go", ""), ("m.go", &"// x\n".repeat(5000))],
        ))
        .clone();
        // Duplicate, unsorted, `unsafe`, registered and unregistered deps.
        pkg.deps = vec![
            "fmt".into(),
            "unsafe".into(),
            "example.com/q".into(),
            "fmt".into(),
            "errors".into(),
        ];
        #[cfg(unix)]
        {
            // A non-UTF-8 file name: `to_string_lossy` substitutes U+FFFD.
            use std::os::unix::ffi::OsStrExt;
            let odd = dir.join(std::ffi::OsStr::from_bytes(b"b\xff.go"));
            if fs::write(&odd, "package p\n").is_ok() {
                pkg.compiled_go_files.push(odd);
            }
        }
        let empty = Package { id: "e".into(), pkg_path: "e".into(), ..Package::default() };

        for p in [&pkg, &empty] {
            assert_eq!(package_graph_digest(p, None).unwrap(), format_reference::package_graph_digest(p));
        }

        let mut cache = IssueCache::open(tmp.path().join("cache"), "salt-v1").unwrap();
        cache.dep_self_hashes.insert("fmt".into(), "f00d".into());
        cache.dep_self_hashes.insert("errors".into(), "e44".into());
        for p in [&pkg, &empty] {
            let self_hash = cache.self_hash(p).unwrap();
            assert_eq!(self_hash, format_reference::self_hash(&cache, p));
            let direct = vec![
                ("errors".to_string(), "e44".to_string()),
                ("fmt".to_string(), "f00d".to_string()),
            ];
            let (want_direct, want_all) =
                format_reference::dep_hashes(&cache, p, &self_hash, &direct);
            let mut with_imports = p.clone();
            for (path, _) in &direct {
                with_imports.imports.insert(
                    path.clone(),
                    Arc::new(Package { id: path.clone(), pkg_path: path.clone(), ..Package::default() }),
                );
            }
            let got = cache.compute_pkg_hashes(&with_imports).unwrap();
            assert_eq!(got[&(HashMode::NeedOnlySelf as u8)], self_hash);
            assert_eq!(got[&(HashMode::NeedDirectDeps as u8)], want_direct);
            assert_eq!(got[&(HashMode::NeedAllDeps as u8)], want_all);
            for mode in [HashMode::NeedOnlySelf, HashMode::NeedDirectDeps, HashMode::NeedAllDeps] {
                let pkg_hash = got[&(mode as u8)].clone();
                assert_eq!(
                    cache.action_id(&with_imports, mode).unwrap(),
                    format_reference::action_id(&cache, &with_imports, &pkg_hash),
                );
            }
        }
    }

    #[test]
    fn graph_key_ignores_package_order_and_tracks_file_identity() {
        let tmp = TempDir::new().unwrap();
        let a_dir = tmp.path().join("a");
        let b_dir = tmp.path().join("b");
        fs::create_dir_all(&a_dir).unwrap();
        fs::create_dir_all(&b_dir).unwrap();
        let a = pkg_with_files(&a_dir, "example.com/a", "example.com/a", &[("x.go", "package a\n"), ("y.go", "package a\n")]);
        let b = pkg_with_files(&b_dir, "example.com/b", "example.com/b", &[("z.go", "package b\n")]);
        let key = graph_key_for_packages(&[a.clone(), b.clone()]).unwrap();
        assert_eq!(key, graph_key_for_packages(&[b.clone(), a.clone()]).unwrap());

        // Same files under a different package boundary is a different graph.
        let mut moved = (*b).clone();
        moved.id = "example.com/c".into();
        assert_ne!(key, graph_key_for_packages(&[a.clone(), Arc::new(moved)]).unwrap());

        // A dependency edge changes the key.
        let mut with_dep = (*b).clone();
        with_dep.deps = vec!["example.com/a".into()];
        assert_ne!(key, graph_key_for_packages(&[a.clone(), Arc::new(with_dep)]).unwrap());

        // A size change in any one file changes the key.
        fs::write(b_dir.join("z.go"), "package b\n// longer\n").unwrap();
        assert_ne!(key, graph_key_for_packages(&[a.clone(), b.clone()]).unwrap());

        // A missing file is an error, not a silently different key.
        let mut gone = (*a).clone();
        gone.compiled_go_files.push(a_dir.join("missing.go"));
        assert!(graph_key_for_packages(&[Arc::new(gone), b]).is_err());
    }

    #[test]
    fn graph_key_does_not_stat_module_cache_or_released_goroot_files() {
        use guff_packages::Module;
        let tmp = TempDir::new().unwrap();
        let modcache = tmp.path().join("gomodcache");
        let mod_dir = modcache.join("example.com/!foo/bar@v1.2.3");
        fs::create_dir_all(&mod_dir).unwrap();
        let goroot = tmp.path().join("goroot");
        let rt_dir = goroot.join("src").join("runtime");
        fs::create_dir_all(&rt_dir).unwrap();
        fs::write(goroot.join("VERSION"), "go1.27.5\ntime 2026-12-01\n").unwrap();
        let main_dir = tmp.path().join("main");
        fs::create_dir_all(&main_dir).unwrap();

        let module = |path: &str, version: &str, dir: &Path, main: bool| Module {
            path: path.into(),
            version: version.into(),
            dir: dir.to_path_buf(),
            main,
            ..Module::default()
        };
        let with_module = |pkg: Arc<Package>, m: Module| {
            let mut p = (*pkg).clone();
            p.module = Some(m);
            Arc::new(p)
        };
        let dep = with_module(
            pkg_with_files(&mod_dir, "example.com/Foo/bar", "example.com/Foo/bar", &[("bar.go", "package bar\n")]),
            module("example.com/Foo/bar", "v1.2.3", &mod_dir, false),
        );
        let runtime = pkg_with_files(&rt_dir, "runtime", "runtime", &[("rt.go", "package runtime\n")]);
        let root = with_module(
            pkg_with_files(&main_dir, "example.com/main", "example.com/main", &[("m.go", "package main\n")]),
            module("example.com/main", "", &main_dir, true),
        );
        // Go extracts modules read-only; a writable directory is `-modcacherw`.
        let set_readonly = |dir: &Path, ro: bool| {
            let mut perm = fs::metadata(dir).unwrap().permissions();
            perm.set_readonly(ro);
            fs::set_permissions(dir, perm).unwrap();
        };
        set_readonly(&mod_dir, true);
        let graph = || vec![dep.clone(), runtime.clone(), root.clone()];
        let key = graph_key_for_packages(&graph()).unwrap();

        // Module-cache and GOROOT files are keyed by path: a size change (an
        // edit no Go tool makes) leaves the key alone, and so does a missing
        // file.
        fs::write(mod_dir.join("bar.go"), "package bar\n// edited\n").unwrap();
        fs::write(rt_dir.join("rt.go"), "package runtime\n// edited\n").unwrap();
        assert_eq!(key, graph_key_for_packages(&graph()).unwrap());
        set_readonly(&mod_dir, false);
        fs::remove_file(mod_dir.join("bar.go")).unwrap();
        set_readonly(&mod_dir, true);
        assert_eq!(key, graph_key_for_packages(&graph()).unwrap());

        // A toolchain update in place changes VERSION, and the key.
        fs::write(goroot.join("VERSION"), "go1.27.6\ntime 2027-01-01\n").unwrap();
        let key2 = graph_key_for_packages(&graph()).unwrap();
        assert_ne!(key, key2);
        // So does a reinstall that keeps VERSION's text (a distro backport):
        // `bin/go` is rewritten.
        fs::create_dir_all(goroot.join("bin")).unwrap();
        fs::write(goroot.join("bin").join(if cfg!(windows) { "go.exe" } else { "go" }), "go").unwrap();
        let key2b = graph_key_for_packages(&graph()).unwrap();
        assert_ne!(key2, key2b);
        let key2 = key2b;

        // The main module is still stat'ed.
        fs::write(main_dir.join("m.go"), "package main\n// edited\n").unwrap();
        assert_ne!(key2, graph_key_for_packages(&graph()).unwrap());

        // A GOROOT without VERSION (a source build) is stat'ed.
        fs::remove_file(goroot.join("VERSION")).unwrap();
        let key3 = graph_key_for_packages(&graph()).unwrap();
        fs::write(rt_dir.join("rt.go"), "package runtime\n// edited again\n").unwrap();
        assert_ne!(key3, graph_key_for_packages(&graph()).unwrap());
        // ...and so is `std` when it is the main module (linting GOROOT/src).
        fs::write(goroot.join("VERSION"), "go1.27.6\n").unwrap();
        let std_main = with_module(runtime.clone(), module("std", "", &goroot.join("src"), true));
        let key4 = graph_key_for_packages(&[std_main.clone()]).unwrap();
        fs::write(rt_dir.join("rt.go"), "package runtime\n// and again\n").unwrap();
        assert_ne!(key4, graph_key_for_packages(&[std_main]).unwrap());

        // A module replaced by a local directory, and one whose directory is
        // not `<escaped path>@<version>`, are stat'ed.
        let local = tmp.path().join("local");
        fs::create_dir_all(&local).unwrap();
        let mut replaced_mod = module("example.com/r", "v0.1.0", &local, false);
        replaced_mod.replace = Some(Box::new(module("../local", "", &local, false)));
        let replaced = with_module(
            pkg_with_files(&local, "example.com/r", "example.com/r", &[("r.go", "package r\n")]),
            replaced_mod,
        );
        let unescaped_dir = modcache.join("example.com/Foo/bar@v1.2.3");
        fs::create_dir_all(&unescaped_dir).unwrap();
        let unescaped = with_module(
            pkg_with_files(&unescaped_dir, "example.com/Foo/bar", "example.com/Foo/bar", &[("bar.go", "package bar\n")]),
            module("example.com/Foo/bar", "v1.2.3", &unescaped_dir, false),
        );
        // The native lister's shapes: a local replace has no `replace` but an
        // empty version; a vendored module has an empty `Dir`.
        let native_local = with_module(
            pkg_with_files(&local, "example.com/n", "example.com/n", &[("n.go", "package n\n")]),
            module("example.com/n", "", &local, false),
        );
        let vendor_dir = main_dir.join("vendor").join("example.com").join("v");
        fs::create_dir_all(&vendor_dir).unwrap();
        let vendored = with_module(
            pkg_with_files(&vendor_dir, "example.com/v", "example.com/v", &[("v.go", "package v\n")]),
            module("example.com/v", "v1.0.0", Path::new(""), false),
        );
        // A module-cache cgo package's generated files live outside its
        // directory (in the build cache).
        let gen_dir = tmp.path().join("gocache");
        fs::create_dir_all(&gen_dir).unwrap();
        fs::write(gen_dir.join("_cgo_gotypes.go"), "package bar\n").unwrap();
        let mut cgo = (*dep).clone();
        cgo.compiled_go_files = vec![gen_dir.join("_cgo_gotypes.go")];
        let cgo = Arc::new(cgo);
        // An upper-case version is escaped in the directory name too.
        let rc_dir = modcache.join("example.com/rc@v1.0.0-!r!c1");
        fs::create_dir_all(&rc_dir).unwrap();
        let rc = with_module(
            pkg_with_files(&rc_dir, "example.com/rc", "example.com/rc", &[("rc.go", "package rc\n")]),
            module("example.com/rc", "v1.0.0-RC1", &rc_dir, false),
        );
        set_readonly(&rc_dir, true);
        let rc_key = graph_key_for_packages(&[rc.clone()]).unwrap();
        fs::write(rc_dir.join("rc.go"), "package rc\n// edited\n").unwrap();
        assert_eq!(rc_key, graph_key_for_packages(&[rc]).unwrap());
        // A module-cache directory left writable (`-modcacherw`, a user
        // debugging a dependency in place) keeps the stat.
        let rw_dir = modcache.join("example.com/rw@v1.0.0");
        fs::create_dir_all(&rw_dir).unwrap();
        let rw = with_module(
            pkg_with_files(&rw_dir, "example.com/rw", "example.com/rw", &[("rw.go", "package rw\n")]),
            module("example.com/rw", "v1.0.0", &rw_dir, false),
        );

        for (pkg, file) in [
            (replaced, local.join("r.go")),
            (unescaped, unescaped_dir.join("bar.go")),
            (native_local, local.join("n.go")),
            (vendored, vendor_dir.join("v.go")),
            (cgo, gen_dir.join("_cgo_gotypes.go")),
            (rw, rw_dir.join("rw.go")),
        ] {
            let before = graph_key_for_packages(&[pkg.clone()]).unwrap();
            fs::write(&file, "package x\n// edited\n").unwrap();
            assert_ne!(before, graph_key_for_packages(&[pkg]).unwrap());
        }
        // Let TempDir remove them.
        set_readonly(&mod_dir, false);
        set_readonly(&rc_dir, false);
    }

    #[test]
    fn dep_hash_registry_keeps_the_last_package_for_a_shared_pkg_path() {
        // A package and its test variant share `pkg_path`; the registry has
        // always kept the later one in `packages` order. The hashing runs in
        // parallel, so pin the order of the inserts.
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("p");
        fs::create_dir_all(&dir).unwrap();
        let p = pkg_with_files(&dir, "example.com/p", "example.com/p", &[("a.go", "package p\n")]);
        let pt = pkg_with_files(
            &dir,
            "example.com/p [example.com/p.test]",
            "example.com/p",
            &[("a.go", "package p\n"), ("a_test.go", "package p\n")],
        );
        for order in [[p.clone(), pt.clone()], [pt.clone(), p.clone()]] {
            let ctmp = TempDir::new().unwrap();
            let mut cache = IssueCache::open(ctmp.path().to_path_buf(), "salt-v1").unwrap();
            cache.set_dep_hashes(&order).unwrap();
            // `p.id` is the same string as the shared `pkg_path`, so that key
            // also ends up holding the later package's hash.
            let last = cache.self_hash(&order[1]).unwrap();
            assert_ne!(last, cache.self_hash(&order[0]).unwrap());
            assert_eq!(cache.dep_self_hashes.get("example.com/p"), Some(&last));
            assert_eq!(cache.dep_self_hashes.get(&pt.id), Some(&cache.self_hash(&pt).unwrap()));

            // The second run reads the registry it just stored back.
            let mut again = IssueCache::open(ctmp.path().to_path_buf(), "salt-v1").unwrap();
            again.set_dep_hashes(&order).unwrap();
            assert_eq!(again.dep_self_hashes, cache.dep_self_hashes);
        }
    }
}
