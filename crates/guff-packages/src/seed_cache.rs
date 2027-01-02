//! On-disk persistence for per-package source-seed overlays (PERF Task 4).
//!
//! Each source dependency's [`WorkerOverlays`] is stored under
//! `${GUFF_CACHE}/seed/`, keyed by the package's content `self_hash` **and** a
//! fingerprint of the seed prefix it was type-checked against (`base_fp`).
//! Matching both is required: overlay ids that point into the shared base are
//! absolute, and [`guff_types::ExportSeed::merge_wave`]'s remapper only shifts
//! overlay-local ids.
//!
//! Schema / corrupt mismatches are treated as cache misses (silent rebuild).

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use blake3::Hasher as Blake3;
use guff_types::{WorkerOverlays, SEED_OVERLAY_SCHEMA};

use crate::package::Package;
use crate::source_hints::SourceHints;

/// Env var: set to `0`/`false`/`off` to disable seed persistence. Unset or any
/// other value leaves it **enabled** (default ON).
///
/// Persistence hashes sources on the worker (blake3) and encodes overlays in
/// parallel; disk writes run on a background thread. An empty cache still pays
/// hashing + encode on the miss path (see PERF_TASKS_V2 A-5 blake3 follow-up).
pub const ENV_GUFF_SEED_PERSIST: &str = "GUFF_SEED_PERSIST";

/// Whether per-package seed overlay persistence is enabled (default ON).
pub fn seed_persist_enabled() -> bool {
    match env::var(ENV_GUFF_SEED_PERSIST) {
        Ok(v) => {
            let v = v.trim();
            // Explicit opt-out only; every other value (including unrecognized
            // ones) keeps the default-on behavior.
            !(v == "0" || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("off"))
        }
        // Unset → enabled (default ON).
        Err(_) => true,
    }
}

/// Resolve `${GUFF_CACHE}/seed` (same precedence as the issue cache dir).
///
/// Returns `None` when the cache is explicitly disabled (`GUFF_CACHE=off`) or
/// no directory can be resolved.
pub fn seed_cache_dir() -> Option<PathBuf> {
    for key in ["GUFF_CACHE", "GOLANGCI_LINT_CACHE"] {
        if let Ok(v) = env::var(key) {
            if v.is_empty() {
                continue;
            }
            if v == "off" {
                return None;
            }
            let p = PathBuf::from(&v);
            if !p.is_absolute() {
                return None;
            }
            return Some(p.join("seed"));
        }
    }
    user_cache_dir().map(|base| base.join("guff").join("seed"))
}

fn user_cache_dir() -> Option<PathBuf> {
    if let Ok(xdg) = env::var("XDG_CACHE_HOME") {
        if !xdg.is_empty() {
            return Some(PathBuf::from(xdg));
        }
    }
    #[cfg(target_os = "macos")]
    {
        return env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Caches"));
    }
    #[cfg(target_os = "windows")]
    {
        return env::var_os("LOCALAPPDATA").map(PathBuf::from);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache"));
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        None
    }
}

/// Content hash of a package's own `compiled_go_files` (sorted), matching
/// `IssueCache::self_hash` in guff-runner so keys stay aligned with dep-hash.
///
/// Returns `None` if any file cannot be read. Prefer
/// [`pkg_self_hash_from_sources`] on the seed path, where the source bytes have
/// already been read for parsing — that avoids reading every dependency's
/// source a second time just to key the cache.
pub fn pkg_self_hash(pkg: &Package) -> Option<String> {
    let mut sources = Vec::with_capacity(pkg.compiled_go_files.len());
    for f in &pkg.compiled_go_files {
        sources.push((f.clone(), fs::read(f).ok()?));
    }
    Some(pkg_self_hash_from_sources(&pkg.pkg_path, &sources))
}

/// Content hash from source bytes already read (see [`pkg_self_hash`]).
///
/// Byte-identical to [`pkg_self_hash`] for the same package: files are hashed
/// in sorted-path order regardless of the order in `sources`, so the caller may
/// pass them in `compiled_go_files` (parse) order.
pub fn pkg_self_hash_from_sources(pkg_path: &str, sources: &[(PathBuf, Vec<u8>)]) -> String {
    let mut files: Vec<&(PathBuf, Vec<u8>)> = sources.iter().collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut h = Blake3::new();
    h.update(b"package hash\n");
    h.update(format!("pkgpath {pkg_path}\n").as_bytes());
    for (f, bytes) in &files {
        let dig = hex_encode(blake3::hash(bytes).as_bytes());
        let display = f.to_string_lossy();
        h.update(format!("file {display} {dig}\n").as_bytes());
    }
    hex_encode(h.finalize().as_bytes())
}

/// The seed key of `pkg` compiled from `files` when every file sits under its
/// [`immutable_dir`](crate::immutable::immutable_dir): the
/// [`pkg_immutable_self_hash`] of the paths, with the GOROOT identity for a
/// standard-library package. `None` means the package is keyed by content
/// ([`pkg_self_hash_from_sources`]).
pub fn immutable_seed_hash(
    pkg: &Package,
    files: &[PathBuf],
    goroot: Option<&crate::immutable::ReleasedGoroot>,
) -> Option<String> {
    let dir = crate::immutable::immutable_dir(pkg, goroot)?;
    // cgo's generated files sit in the build cache, outside `dir`.
    if !files.iter().all(|f| f.starts_with(dir)) {
        return None;
    }
    let goroot_identity = pkg
        .module
        .is_none()
        .then(|| goroot.map(|g| g.identity.as_str()))
        .flatten();
    Some(pkg_immutable_self_hash(&pkg.pkg_path, files, goroot_identity))
}

/// Self hash of a package whose files sit under an
/// [`immutable_dir`](crate::immutable::immutable_dir), built from the paths
/// alone so a seed hit does not read the sources (PERF V9-98).
///
/// The directory is `<escaped module path>@<version>` in the module cache, so a
/// path names one version's bytes; for a standard-library package
/// `goroot_identity` (the [`ReleasedGoroot`](crate::immutable::ReleasedGoroot)
/// identity) stands in for the toolchain the path does not name. The file list
/// is part of the key because build constraints, and whether the package's
/// `_test.go` files are compiled into the seed, choose it.
///
/// The leading line keeps these keys apart from [`pkg_self_hash`]'s.
pub fn pkg_immutable_self_hash(
    pkg_path: &str,
    files: &[PathBuf],
    goroot_identity: Option<&str>,
) -> String {
    let mut files: Vec<&PathBuf> = files.iter().collect();
    files.sort();
    let mut h = Blake3::new();
    h.update(b"immutable package hash\n");
    h.update(format!("pkgpath {pkg_path}\n").as_bytes());
    if let Some(id) = goroot_identity {
        h.update(format!("goroot {}\n", id.len()).as_bytes());
        h.update(id.as_bytes());
        h.update(b"\n");
    }
    for f in files {
        h.update(format!("file {}\n", f.to_string_lossy()).as_bytes());
    }
    hex_encode(h.finalize().as_bytes())
}

/// [`SourceHints`] of `sources`, one byte per file in sorted-path order: the
/// trailer an overlay file carries so a seed hit that never read the sources
/// can still answer the consumers' probes ([`record_hints`]).
pub fn hint_bytes(sources: &[(PathBuf, Vec<u8>)]) -> Vec<u8> {
    let mut files: Vec<&(PathBuf, Vec<u8>)> = sources.iter().collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files.iter().map(|(_, src)| SourceHints::of(src).bits()).collect()
}

/// Record the hints an overlay file carried for `files` (the package's seed
/// files, any order). Nothing is recorded when the count differs from the
/// file list (a file was unreadable when the overlay was written): the
/// consumers then read the files themselves, as for any unrecorded path.
pub fn record_hints(files: &[PathBuf], hints: &[u8]) {
    if files.len() != hints.len() {
        return;
    }
    let mut files: Vec<&PathBuf> = files.iter().collect();
    files.sort();
    crate::source_hints::record_bits(
        files
            .into_iter()
            .zip(hints)
            .map(|(f, &b)| (f.as_path(), SourceHints::from_bits(b))),
    );
}

/// Inputs that identify the seed prefix a worker overlay was built against.
#[derive(Debug, Clone)]
pub struct BaseFingerprintInput<'a> {
    pub go_version: &'a str,
    pub arch: &'a str,
    /// `(types, objects, scopes, packages)` lengths of the frozen seed at
    /// Phase A (export S0) — held constant for the whole build; source merges
    /// grow the live seed but S0 lens stay in the fingerprint via this field
    /// plus the ordered `merged` list.
    pub s0_lens: (usize, usize, usize, usize),
    /// Sorted import-cache keys immediately after Phase A.
    pub s0_import_paths: &'a [String],
    /// Source packages already merged, in merge order (wave order × path sort).
    pub merged: &'a [(String, String)], // (path, self_hash)
}

/// Deterministic fingerprint of the seed prefix at a wave boundary.
///
/// Prefer [`base_fingerprint_extend`] across waves so each step is O(1) in the
/// number of previously merged packages rather than O(n) SHA over the full list.
pub fn base_fingerprint(input: &BaseFingerprintInput<'_>) -> String {
    let mut h = Blake3::new();
    h.update(format!("seed-base v{SEED_OVERLAY_SCHEMA}\n").as_bytes());
    h.update(b"fp-chain v2\n");
    h.update(format!("go_version {}\n", input.go_version).as_bytes());
    h.update(format!("arch {}\n", input.arch).as_bytes());
    let (ty, ob, sc, pk) = input.s0_lens;
    h.update(format!("s0_lens {ty} {ob} {sc} {pk}\n").as_bytes());
    for path in input.s0_import_paths {
        h.update(format!("s0_import {path}\n").as_bytes());
    }
    for (path, self_hash) in input.merged {
        h.update(format!("merged {path} {self_hash}\n").as_bytes());
    }
    hex_encode(h.finalize().as_bytes())
}

/// O(1) extension of a prior [`base_fingerprint`] after one more merged package.
pub fn base_fingerprint_extend(prev: &str, path: &str, self_hash: &str) -> String {
    let mut h = Blake3::new();
    h.update(prev.as_bytes());
    h.update(b"\n");
    h.update(format!("merged {path} {self_hash}\n").as_bytes());
    hex_encode(h.finalize().as_bytes())
}

/// On-disk path for one overlay blob.
///
/// The import `path` is part of the key: multiple `go list` package ids can
/// share the same `pkg_path` + file set (identical `self_hash`) and the same
/// wave `base_fp`; without `path` they would clobber one file and cache hits
/// would load the wrong overlay (silent findings loss).
///
/// The `.sealed` infix names the file format of [`write_sealed`]
/// (payload + [`seal_footer`]). Files from a binary that wrote the unsealed
/// form under `….v{N}.bin` are never opened, rather than opened and deleted as
/// corrupt. The `.h{N}` infix names the payload layout of [`with_hints`] (the
/// overlay followed by its hint trailer) and the meaning of its bits
/// ([`crate::source_hints::BITS_VERSION`]); files written before it, or with
/// other bits, are never opened either.
pub fn overlay_path(seed_dir: &Path, path: &str, self_hash: &str, base_fp: &str) -> PathBuf {
    let path_key = hex_encode(blake3::hash(path.as_bytes()).as_bytes());
    seed_dir.join(format!(
        "{path_key}.{self_hash}.{base_fp}.v{SEED_OVERLAY_SCHEMA}.h{}.sealed.bin",
        crate::source_hints::BITS_VERSION
    ))
}

/// Last 8 bytes of every overlay file; the 8 before them are the payload
/// length (u64 LE).
const SEAL_MAGIC: &[u8; 8] = b"guffseal";
const SEAL_LEN: usize = 16;

/// Footer written after an overlay payload of `len` bytes.
fn seal_footer(len: usize) -> [u8; SEAL_LEN] {
    let mut f = [0u8; SEAL_LEN];
    f[..8].copy_from_slice(&(len as u64).to_le_bytes());
    f[8..].copy_from_slice(SEAL_MAGIC);
    f
}

/// The payload of a complete overlay file, or `None` for one that is still
/// being written by another process or was cut short by a crash (including a
/// file whose length survived a crash but whose last page reads back as
/// zeros). Overlay files are written in place (no temp file + rename), so this
/// footer is what tells a finished file from an unfinished one.
///
/// Like the temp file + rename it replaces, nothing here `fsync`s, so a page
/// lost *inside* a file whose footer did reach the disk is not detected; the
/// overlay cache has never claimed to survive power loss.
fn unseal(bytes: &[u8]) -> Option<&[u8]> {
    let n = bytes.len().checked_sub(SEAL_LEN)?;
    let (payload, footer) = bytes.split_at(n);
    (footer == seal_footer(n)).then_some(payload)
}

/// How long an overlay may go unused before [`trim`] removes it (the Go build
/// cache's limit).
const TRIM_AGE: Duration = Duration::from_secs(5 * 24 * 60 * 60);
/// Total size [`trim`] brings the directory down to, least recently used first.
/// A large repository's dependencies take about 250 MB.
const TRIM_BYTES: u64 = 10 * 1024 * 1024 * 1024;
/// How often a cache directory is trimmed, and how stale an overlay's mtime may
/// get before a hit refreshes it.
const TRIM_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// Its mtime is the time of the last trim.
const TRIM_MARKER: &str = "trim.txt";

/// `fs::read`, plus the mtime refresh that lets [`trim`] tell used overlays from
/// abandoned ones. At most one extra write per file and day; failing to
/// refresh only makes the file look older than it is.
fn read_and_mark_used(file: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut f = fs::File::open(file)?;
    let meta = f.metadata()?;
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    f.read_to_end(&mut bytes)?;
    let now = SystemTime::now();
    if meta.modified().is_ok_and(|m| older_than(m, now, TRIM_INTERVAL)) {
        let _ = f.set_modified(now);
    }
    Ok(bytes)
}

fn older_than(t: SystemTime, now: SystemTime, age: Duration) -> bool {
    now.duration_since(t).is_ok_and(|d| d > age)
}

/// Longest a run spends trimming. Deleting is slow (about 5,000 files a second
/// on APFS), so a cache that has piled up is brought down over several runs
/// instead of stalling one: the first full trim of 900k files took two minutes.
const TRIM_BUDGET: Duration = Duration::from_secs(2);
/// How soon a trim that ran out of [`TRIM_BUDGET`] is continued.
const TRIM_RETRY: Duration = Duration::from_secs(10 * 60);

/// Trim `seed_dir` if that has not happened for [`TRIM_INTERVAL`].
///
/// Every edit to a package gives it and everything merged after it new keys, so
/// without this the directory only ever grows (29 GB in 900k files after a few
/// weeks of daily use).
pub fn trim_if_due(seed_dir: &Path) {
    trim_if_due_within(seed_dir, TRIM_BUDGET);
}

fn trim_if_due_within(seed_dir: &Path, budget: Duration) {
    let marker = seed_dir.join(TRIM_MARKER);
    let now = SystemTime::now();
    match fs::metadata(&marker).and_then(|m| m.modified()) {
        Ok(last) if !older_than(last, now, TRIM_INTERVAL) => return,
        Ok(_) => {}
        // No marker: nothing to trim yet if the directory is missing too.
        Err(_) if !seed_dir.is_dir() => return,
        Err(_) => {}
    }
    // Claimed before the work, so concurrent runs do not all scan.
    let Ok(claim) = fs::File::create(&marker) else {
        return;
    };
    // `create` leaves the mtime of an already empty file alone.
    let _ = claim.set_modified(now);
    if !trim(seed_dir, now, TRIM_AGE, TRIM_BYTES, budget) {
        let _ = claim.set_modified(now - TRIM_INTERVAL + TRIM_RETRY);
    }
}

/// Remove overlays unused for `max_age`, then the least recently used ones until
/// at most `max_bytes` remain. A concurrent run that loses a file this way sees
/// a miss and rebuilds it.
///
/// Returns `false` if `budget` ran out first. Half of it may go to looking at
/// files; what was seen by then is held to its share of `max_bytes`. The scan
/// starts at a different file each time, so repeated calls cover them all.
fn trim(
    seed_dir: &Path,
    now: SystemTime,
    max_age: Duration,
    max_bytes: u64,
    budget: Duration,
) -> bool {
    let start = std::time::Instant::now();
    let Ok(entries) = fs::read_dir(seed_dir) else {
        return true;
    };
    // Overlays of every schema end in `.bin`; leave anything else alone.
    let mut names: Vec<std::ffi::OsString> = entries
        .flatten()
        .map(|e| e.file_name())
        .filter(|n| n.to_string_lossy().ends_with(".bin"))
        .collect();
    if names.is_empty() {
        return true;
    }
    let count = names.len();
    let nanos = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    names.rotate_left((nanos % count as u128) as usize);

    let mut seen: Vec<(SystemTime, u64, std::ffi::OsString)> = Vec::new();
    let mut looked_at = 0usize;
    let mut total = 0u64;
    for name in names {
        if start.elapsed() > budget / 2 {
            break;
        }
        looked_at += 1;
        let Ok(meta) = fs::metadata(seed_dir.join(&name)) else { continue };
        let Ok(mtime) = meta.modified() else { continue };
        total += meta.len();
        seen.push((mtime, meta.len(), name));
    }
    let share = (max_bytes as u128 * looked_at as u128 / count as u128) as u64;
    seen.sort_unstable();
    for (mtime, len, name) in seen {
        if total <= share && !older_than(mtime, now, max_age) {
            break;
        }
        if start.elapsed() > budget {
            return false;
        }
        if fs::remove_file(seed_dir.join(name)).is_ok() {
            total -= len;
        }
    }
    looked_at == count
}

/// Load a persisted overlay. Returns `None` on miss, schema mismatch, or
/// corruption (caller rebuilds from source).
///
/// A file that exists but is not a complete overlay is removed, so the
/// rebuild's write (which never replaces an existing file) can land. If the
/// file was in fact still being written by a concurrent run, that run's entry
/// is lost — the cache is best-effort and the next run writes it again.
///
/// Returns the overlay and the hint trailer it was written with
/// ([`with_hints`]).
pub fn load_overlay(
    seed_dir: &Path,
    path: &str,
    self_hash: &str,
    base_fp: &str,
) -> Option<(WorkerOverlays, Vec<u8>)> {
    let file = overlay_path(seed_dir, path, self_hash, base_fp);
    let bytes = match read_and_mark_used(&file) {
        Ok(b) => b,
        Err(e) => {
            // A file that exists but cannot be read would otherwise block the
            // rebuild's `create_new` on every run.
            if e.kind() != std::io::ErrorKind::NotFound {
                let _ = fs::remove_file(&file);
            }
            return None;
        }
    };
    let decoded = unseal(&bytes)
        .and_then(split_hints)
        .map(|(overlay, hints)| (WorkerOverlays::decode(overlay), hints));
    match decoded {
        Some((Ok(o), hints)) => Some((o, hints.to_vec())),
        _ => {
            let _ = fs::remove_file(&file);
            None
        }
    }
}

/// Persist an overlay synchronously (caller must have already cleared
/// FileSet-absolute positions via [`WorkerOverlays::clear_source_positions`]).
/// Failures are silent — the cache is best-effort. On the hot seed path prefer
/// encoding on the worker and handing the bytes to an [`OverlayWriter`] so the
/// disk syscalls stay off the critical path.
pub fn save_overlay(
    seed_dir: &Path,
    path: &str,
    self_hash: &str,
    base_fp: &str,
    overlay: &WorkerOverlays,
    hints: &[u8],
) {
    let Ok(bytes) = overlay.encode() else {
        return;
    };
    write_sealed(
        &overlay_path(seed_dir, path, self_hash, base_fp),
        &seal(with_hints(bytes, hints)),
    );
}

/// The payload of an overlay file: the encoded overlay, then `hints`
/// ([`hint_bytes`]), then the hint count as a u32 LE.
pub fn with_hints(mut overlay: Vec<u8>, hints: &[u8]) -> Vec<u8> {
    let n = u32::try_from(hints.len()).unwrap_or(0);
    overlay.extend_from_slice(&hints[..n as usize]);
    overlay.extend_from_slice(&n.to_le_bytes());
    overlay
}

/// Split a [`with_hints`] payload into (encoded overlay, hints).
fn split_hints(payload: &[u8]) -> Option<(&[u8], &[u8])> {
    let body = payload.len().checked_sub(4)?;
    let n = u32::from_le_bytes(payload[body..].try_into().ok()?) as usize;
    let cut = body.checked_sub(n)?;
    Some((&payload[..cut], &payload[cut..body]))
}

/// Append [`seal_footer`] to an encoded overlay payload, producing the exact
/// bytes [`write_sealed`] puts on disk. Done on the encoding worker so the
/// writer thread issues one `write` per file instead of two (payload, then
/// footer).
pub fn seal(mut payload: Vec<u8>) -> Vec<u8> {
    let footer = seal_footer(payload.len());
    payload.extend_from_slice(&footer);
    payload
}

/// Write pre-encoded overlay bytes to `file`, followed by [`seal_footer`].
/// Best-effort: see [`write_sealed`].
pub fn write_overlay_bytes(file: &Path, bytes: &[u8]) {
    write_sealed(file, &seal(bytes.to_vec()));
}

/// Write an already [`seal`]ed overlay to `file`. Best-effort: any I/O error
/// removes what was written and is otherwise ignored.
///
/// The file is created in place with `O_EXCL` instead of written to a temp
/// file and renamed over `file`. On APFS the rename was the most expensive of
/// the writer thread's syscalls (about 80µs each, 1.3% of a cold prometheus
/// run's CPU, PERF_TASKS_V9 §V9-60). Atomicity moves to the reader:
/// [`load_overlay`] accepts only a file whose footer matches its length.
/// `O_EXCL` keeps two runs that miss the same key from interleaving their
/// writes into one file; the one that loses the race skips. The parent
/// directory is created only when the create fails with `NotFound`, not
/// before every file.
pub fn write_sealed(file: &Path, sealed: &[u8]) {
    let open = || fs::OpenOptions::new().write(true).create_new(true).open(file);
    let opened = match open() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => match file.parent() {
            Some(parent) if fs::create_dir_all(parent).is_ok() => open(),
            _ => Err(e),
        },
        r => r,
    };
    let Ok(mut f) = opened else {
        // `AlreadyExists`: another run (or an earlier wave of this one) owns
        // the file. Anything else: the cache directory is unusable.
        return;
    };
    if f.write_all(sealed).is_err() {
        drop(f);
        let _ = fs::remove_file(file);
    }
}

/// Background thread that performs overlay disk writes off the type-check
/// critical path. Workers encode and [`seal`] overlays (cheap, parallel); the
/// seed build hands each wave's files over in one [`submit`] and the writer
/// drains them while later waves compute. Call [`finish`] once to flush the
/// tail before relying on the cache.
///
/// One message per wave rather than per file: a cold prometheus seed writes
/// about 1,600 overlays, and when the writer outpaces the workers every file
/// cost the writer a blocking `recv` and a wake-up (0.09s of CPU in
/// `semaphore_wait_trap`, PERF_TASKS_V9 §V9-61).
///
/// [`submit`]: OverlayWriter::submit
/// [`finish`]: OverlayWriter::finish
pub struct OverlayWriter {
    tx: Option<std::sync::mpsc::Sender<Vec<(PathBuf, Vec<u8>)>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl OverlayWriter {
    /// Spawn the writer thread, which first trims `seed_dir` when that is due
    /// ([`trim_if_due`]). If the thread cannot be spawned, [`submit`]
    /// becomes a no-op (bytes are dropped rather than buffered unboundedly).
    ///
    /// [`submit`]: OverlayWriter::submit
    pub fn spawn(seed_dir: PathBuf) -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<Vec<(PathBuf, Vec<u8>)>>();
        let handle = std::thread::Builder::new()
            .name("guff-seed-writer".into())
            .spawn(move || {
                trim_if_due(&seed_dir);
                for batch in rx {
                    for (file, sealed) in batch {
                        write_sealed(&file, &sealed);
                    }
                }
            })
            .ok();
        // If the spawn failed, drop the sender so `submit` short-circuits
        // instead of buffering messages that no thread will ever consume.
        let tx = handle.as_ref().map(|_| tx);
        Self { tx, handle }
    }

    /// Queue a batch of [`seal`]ed overlays for writing. Non-blocking; drops
    /// the bytes if the writer thread is gone. An empty batch is not sent.
    pub fn submit(&self, batch: Vec<(PathBuf, Vec<u8>)>) {
        if batch.is_empty() {
            return;
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(batch);
        }
    }

    /// Close the queue and wait for all pending writes to land.
    pub fn finish(mut self) {
        drop(self.tx.take());
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for OverlayWriter {
    fn drop(&mut self) {
        // Safety net if `finish` was not called: close and join so writes are
        // not silently abandoned (and the thread is not detached).
        drop(self.tx.take());
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn hex_encode(bytes: impl AsRef<[u8]>) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = bytes.as_ref();
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_fingerprint_is_order_sensitive_for_merged() {
        let s0_paths = vec!["fmt".into(), "io".into()];
        let a = base_fingerprint(&BaseFingerprintInput {
            go_version: "go1.26",
            arch: "arm64",
            s0_lens: (1, 2, 3, 4),
            s0_import_paths: &s0_paths,
            merged: &[("a".into(), "h1".into()), ("b".into(), "h2".into())],
        });
        let b = base_fingerprint(&BaseFingerprintInput {
            go_version: "go1.26",
            arch: "arm64",
            s0_lens: (1, 2, 3, 4),
            s0_import_paths: &s0_paths,
            merged: &[("b".into(), "h2".into()), ("a".into(), "h1".into())],
        });
        assert_ne!(a, b);
    }

    #[test]
    fn base_fingerprint_stable_for_identical_inputs() {
        let s0_paths = vec!["fmt".into()];
        let input = BaseFingerprintInput {
            go_version: "go1.26",
            arch: "arm64",
            s0_lens: (10, 20, 30, 40),
            s0_import_paths: &s0_paths,
            merged: &[("x".into(), "abc".into())],
        };
        assert_eq!(base_fingerprint(&input), base_fingerprint(&input));
    }

    #[test]
    fn seed_persist_enabled_respects_flag() {
        fn parse(v: Option<&str>) -> bool {
            match v {
                Some(v) => {
                    let v = v.trim();
                    v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("on")
                }
                None => false,
            }
        }
        assert!(!parse(None));
        assert!(parse(Some("1")));
        assert!(parse(Some("on")));
        assert!(!parse(Some("0")));
        assert!(!parse(Some("false")));
    }

    #[test]
    fn load_overlay_miss_on_corrupt() {
        let dir = std::env::temp_dir().join(format!(
            "guff-seed-test-{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let path = overlay_path(&dir, "example.com/pkg", "abc", "0123456789abcdef");
        fs::write(&path, b"not-valid-bincode").unwrap();
        assert!(load_overlay(&dir, "example.com/pkg", "abc", "0123456789abcdef").is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    fn scratch_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "guff-seed-test-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn sample_overlay() -> WorkerOverlays {
        let checker = guff_types::Checker::new(guff_types::Config::default());
        let pkg = checker.pkg;
        checker.into_worker_overlays("example.com/pkg".to_string(), pkg)
    }

    fn aged(dir: &Path, name: &str, len: usize, age: Duration) -> PathBuf {
        let p = dir.join(name);
        fs::write(&p, vec![0u8; len]).unwrap();
        let f = fs::OpenOptions::new().write(true).open(&p).unwrap();
        f.set_modified(SystemTime::now() - age).unwrap();
        p
    }

    const HOUR: Duration = Duration::from_secs(3600);

    #[test]
    fn trim_drops_unused_then_least_recently_used() {
        let dir = scratch_dir("trim");
        fs::create_dir_all(&dir).unwrap();
        let expired = aged(&dir, "a.v1.bin", 10, HOUR * 200);
        let oldest = aged(&dir, "b.bin", 10, HOUR * 30);
        let middle = aged(&dir, "c.bin", 10, HOUR * 20);
        let newest = aged(&dir, "d.bin", 10, HOUR);
        let foreign = aged(&dir, "notes.txt", 10, HOUR * 200);
        assert!(trim(&dir, SystemTime::now(), TRIM_AGE, 20, HOUR));
        assert!(!expired.exists() && !oldest.exists());
        assert!(middle.exists() && newest.exists() && foreign.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn trim_runs_once_per_interval() {
        let dir = scratch_dir("trim-due");
        trim_if_due(&dir);
        assert!(!dir.exists(), "a missing cache is not created");
        fs::create_dir_all(&dir).unwrap();
        let first = aged(&dir, "a.bin", 1, HOUR * 200);
        trim_if_due(&dir);
        assert!(!first.exists());
        let second = aged(&dir, "b.bin", 1, HOUR * 200);
        trim_if_due(&dir);
        assert!(second.exists(), "not due again yet");
        aged(&dir, TRIM_MARKER, 0, HOUR * 25);
        trim_if_due(&dir);
        assert!(!second.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// Out of time: nothing more is removed, and the next attempt comes after
    /// [`TRIM_RETRY`] rather than a day.
    #[test]
    fn trim_out_of_budget_is_continued_soon() {
        let dir = scratch_dir("trim-budget");
        fs::create_dir_all(&dir).unwrap();
        let old = aged(&dir, "a.bin", 1, HOUR * 200);
        trim_if_due_within(&dir, Duration::ZERO);
        assert!(old.exists());
        let last = fs::metadata(dir.join(TRIM_MARKER)).unwrap().modified().unwrap();
        let now = SystemTime::now();
        assert!(!older_than(last, now, TRIM_INTERVAL), "not at once");
        assert!(older_than(last, now + TRIM_RETRY, TRIM_INTERVAL), "but soon");
        trim_if_due(&dir);
        assert!(old.exists());
        aged(&dir, TRIM_MARKER, 0, HOUR * 25);
        trim_if_due(&dir);
        assert!(!old.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// A hit must keep an overlay alive; otherwise a cache used every day would
    /// still lose everything five days after it was written.
    #[cfg(unix)]
    #[test]
    fn a_hit_refreshes_a_stale_mtime() {
        let dir = scratch_dir("mark-used");
        let path = overlay_path(&dir, KEY.0, KEY.1, KEY.2);
        save_overlay(&dir, KEY.0, KEY.1, KEY.2, &sample_overlay(), &[]);
        let old = SystemTime::now() - HOUR * 100;
        fs::File::open(&path).unwrap().set_modified(old).unwrap();
        assert!(load_overlay(&dir, KEY.0, KEY.1, KEY.2).is_some());
        let m = fs::metadata(&path).unwrap().modified().unwrap();
        assert!(!older_than(m, SystemTime::now(), HOUR));
        let _ = fs::remove_dir_all(&dir);
    }

    const KEY: (&str, &str, &str) = ("example.com/pkg", "abc", "0123456789abcdef");

    #[test]
    fn write_then_load_roundtrips_and_creates_the_directory() {
        let dir = scratch_dir("roundtrip").join("nested").join("seed");
        let bytes = with_hints(sample_overlay().encode().unwrap(), &[3, 0, 1]);
        let path = overlay_path(&dir, KEY.0, KEY.1, KEY.2);
        write_overlay_bytes(&path, &bytes);
        assert_eq!(unseal(&fs::read(&path).unwrap()), Some(&bytes[..]));
        let (_, hints) = load_overlay(&dir, KEY.0, KEY.1, KEY.2).unwrap();
        assert_eq!(hints, [3, 0, 1]);
        assert!(path.exists(), "a hit keeps the file");
        let _ = fs::remove_dir_all(dir.parent().unwrap().parent().unwrap());
    }

    /// Every way an in-place write can be caught unfinished: each prefix of the
    /// file (a reader racing the writer, or a crash), and a full-length file
    /// whose tail never reached the disk. Each is a miss, and the file is
    /// removed so the rebuild can write it again.
    #[test]
    fn unfinished_files_are_misses_and_are_removed() {
        let dir = scratch_dir("unfinished");
        let path = overlay_path(&dir, KEY.0, KEY.1, KEY.2);
        save_overlay(&dir, KEY.0, KEY.1, KEY.2, &sample_overlay(), &[]);
        let full = fs::read(&path).unwrap();
        assert!(full.len() > SEAL_LEN);
        let mut shapes: Vec<Vec<u8>> = (0..full.len()).map(|n| full[..n].to_vec()).collect();
        for zeros in [1, 8, SEAL_LEN, full.len() / 2] {
            let mut z = full.clone();
            let n = z.len();
            z[n - zeros..].fill(0);
            shapes.push(z);
        }
        let mut longer = full.clone();
        longer.extend_from_slice(&full);
        shapes.push(longer);
        for (i, bytes) in shapes.iter().enumerate() {
            fs::write(&path, bytes).unwrap();
            assert!(load_overlay(&dir, KEY.0, KEY.1, KEY.2).is_none(), "shape {i} loaded");
            assert!(!path.exists(), "shape {i} left behind");
        }
        // After the removal the rebuild's write lands and hits again.
        save_overlay(&dir, KEY.0, KEY.1, KEY.2, &sample_overlay(), &[]);
        assert!(load_overlay(&dir, KEY.0, KEY.1, KEY.2).is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    /// A sealed file whose payload does not decode (another schema's bytes
    /// under this name, or garbage) is a miss and is removed too.
    #[test]
    fn sealed_garbage_is_a_miss_and_is_removed() {
        let dir = scratch_dir("garbage");
        let path = overlay_path(&dir, KEY.0, KEY.1, KEY.2);
        write_overlay_bytes(&path, b"not-valid-bincode");
        assert!(path.exists());
        assert!(load_overlay(&dir, KEY.0, KEY.1, KEY.2).is_none());
        assert!(!path.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// Files written in the unsealed format by an older binary sit under
    /// another name and are neither loaded nor removed.
    #[test]
    fn unsealed_files_from_older_binaries_are_not_read() {
        let dir = scratch_dir("legacy");
        fs::create_dir_all(&dir).unwrap();
        let sealed = overlay_path(&dir, KEY.0, KEY.1, KEY.2);
        let name = sealed.file_name().unwrap().to_str().unwrap();
        let legacy = dir.join(name.replace(".sealed.bin", ".bin"));
        assert_ne!(legacy, sealed);
        fs::write(&legacy, sample_overlay().encode().unwrap()).unwrap();
        // Sealed files without the hint trailer (before V9-98) sit under the
        // name without the `.h{N}` infix.
        let infix = format!(".h{}.sealed.bin", crate::source_hints::BITS_VERSION);
        assert!(name.ends_with(&infix));
        let no_hints = dir.join(name.replace(&infix, ".sealed.bin"));
        assert_ne!(no_hints, sealed);
        fs::write(&no_hints, seal(sample_overlay().encode().unwrap())).unwrap();
        assert!(load_overlay(&dir, KEY.0, KEY.1, KEY.2).is_none());
        assert!(legacy.exists());
        assert!(no_hints.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// A write never replaces an existing file: the run that loses the race to
    /// create it skips instead of interleaving its bytes into the winner's.
    #[test]
    fn write_does_not_replace_an_existing_file() {
        let dir = scratch_dir("exclusive");
        fs::create_dir_all(&dir).unwrap();
        let path = overlay_path(&dir, KEY.0, KEY.1, KEY.2);
        fs::write(&path, b"someone else's").unwrap();
        save_overlay(&dir, KEY.0, KEY.1, KEY.2, &sample_overlay(), &[]);
        assert_eq!(fs::read(&path).unwrap(), b"someone else's");
        let _ = fs::remove_dir_all(&dir);
    }

    /// The writer thread lands every file of every batch it was handed
    /// (including the tail drained by `finish`), each loadable, and the sealed
    /// bytes on disk are exactly `seal(payload)` — the same file the
    /// two-`write` form produced.
    #[test]
    fn writer_lands_every_file_of_every_batch() {
        let dir = scratch_dir("writer").join("seed");
        let payload = with_hints(sample_overlay().encode().unwrap(), &[]);
        let keys: Vec<String> = (0..5).map(|i| format!("example.com/p{i}")).collect();
        let w = OverlayWriter::spawn(dir.clone());
        w.submit(Vec::new());
        for chunk in keys.chunks(2) {
            let batch = chunk
                .iter()
                .map(|k| (overlay_path(&dir, k, KEY.1, KEY.2), seal(payload.clone())))
                .collect();
            w.submit(batch);
        }
        w.finish();
        for k in &keys {
            let path = overlay_path(&dir, k, KEY.1, KEY.2);
            let on_disk = fs::read(&path).unwrap();
            assert_eq!(unseal(&on_disk), Some(&payload[..]), "{k}");
            let mut two_writes = payload.clone();
            two_writes.extend_from_slice(&seal_footer(payload.len()));
            assert_eq!(on_disk, two_writes, "{k}");
            assert!(load_overlay(&dir, k, KEY.1, KEY.2).is_some(), "{k}");
        }
        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn overlay_path_differs_by_import_path() {
        let dir = Path::new("/tmp/seed");
        let a = overlay_path(dir, "example.com/a", "samehash", "samefp");
        let b = overlay_path(dir, "example.com/b", "samehash", "samefp");
        assert_ne!(a, b);
    }

    /// Which seed packages are keyed by their paths (and so never read on a
    /// hit), one shape per branch of `immutable_dir` plus the seed's own
    /// conditions, and which changes move the key (PERF V9-98).
    #[test]
    fn immutable_seed_hash_covers_each_shape() {
        use crate::immutable::released_goroot;
        use crate::package::Module;
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let tmp = scratch_dir(&format!("immutable-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
        let modcache = tmp.join("gomodcache");
        let goroot = tmp.join("goroot");
        let mkdir = |d: &Path| {
            fs::create_dir_all(d).unwrap();
            d.to_path_buf()
        };
        let set_readonly = |dir: &Path, ro: bool| {
            let mut perm = fs::metadata(dir).unwrap().permissions();
            perm.set_readonly(ro);
            fs::set_permissions(dir, perm).unwrap();
        };
        let module = |path: &str, version: &str, dir: &Path, main: bool| Module {
            path: path.into(),
            version: version.into(),
            dir: dir.to_path_buf(),
            main,
            ..Module::default()
        };
        let pkg = |pkg_path: &str, dir: &Path, m: Option<Module>| Package {
            id: pkg_path.into(),
            pkg_path: pkg_path.into(),
            dir: dir.to_path_buf(),
            module: m,
            ..Package::default()
        };
        let files = |dir: &Path, names: &[&str]| -> Vec<PathBuf> {
            names.iter().map(|n| dir.join(n)).collect()
        };

        // A module-cache package (read-only, `<escaped path>@<escaped version>`).
        let rc_dir = mkdir(&modcache.join("example.com/!foo@v1.0.0-!r!c1"));
        let rc_mod = module("example.com/Foo", "v1.0.0-RC1", &rc_dir, false);
        set_readonly(&rc_dir, true);
        let rc = pkg("example.com/Foo", &rc_dir, Some(rc_mod.clone()));
        let rc_files = files(&rc_dir, &["a.go", "b.go"]);
        let key = immutable_seed_hash(&rc, &rc_files, None).expect("module cache is immutable");
        // File order does not matter; the file set does (build tags, tests).
        let mut reversed = rc_files.clone();
        reversed.reverse();
        assert_eq!(immutable_seed_hash(&rc, &reversed, None).as_deref(), Some(key.as_str()));
        let with_test = files(&rc_dir, &["a.go", "b.go", "a_test.go"]);
        assert_ne!(immutable_seed_hash(&rc, &with_test, None).unwrap(), key);
        // Another version of the same path is another directory, and key.
        let v2_dir = mkdir(&modcache.join("example.com/!foo@v1.0.0"));
        set_readonly(&v2_dir, true);
        let v2 = pkg("example.com/Foo", &v2_dir, Some(module("example.com/Foo", "v1.0.0", &v2_dir, false)));
        let v2_key = immutable_seed_hash(&v2, &files(&v2_dir, &["a.go", "b.go"]), None).unwrap();
        assert_ne!(v2_key, key);
        // Content-keyed hashes never collide with path-keyed ones.
        assert_ne!(pkg_self_hash_from_sources("example.com/Foo", &[]), pkg_immutable_self_hash("example.com/Foo", &[], None));

        // A file outside the module directory (cgo output) keeps the content key.
        let mut cgo = rc_files.clone();
        cgo.push(tmp.join("go-build").join("_cgo_gotypes.go"));
        assert_eq!(immutable_seed_hash(&rc, &cgo, None), None);
        // A writable package directory (`-modcacherw`) keeps the content key.
        set_readonly(&rc_dir, false);
        assert_eq!(immutable_seed_hash(&rc, &rc_files, None), None);
        set_readonly(&rc_dir, true);
        // A directory that is not the escaped `<path>@<version>`.
        let unescaped = mkdir(&modcache.join("example.com/Foo@v1.0.0-RC1"));
        set_readonly(&unescaped, true);
        let mut m = rc_mod.clone();
        m.dir = unescaped.clone();
        let bad = pkg("example.com/Foo", &unescaped, Some(m));
        assert_eq!(immutable_seed_hash(&bad, &files(&unescaped, &["a.go"]), None), None);
        // The main module, a local replace, and a vendored copy (no version
        // directory) keep the content key.
        let main_dir = mkdir(&tmp.join("main"));
        let main = pkg("example.com/main", &main_dir, Some(module("example.com/main", "", &main_dir, true)));
        assert_eq!(immutable_seed_hash(&main, &files(&main_dir, &["m.go"]), None), None);
        let local = mkdir(&tmp.join("local"));
        let mut rep = module("example.com/r", "v0.1.0", &local, false);
        rep.replace = Some(Box::new(module("../local", "", &local, false)));
        let replaced = pkg("example.com/r", &local, Some(rep));
        assert_eq!(immutable_seed_hash(&replaced, &files(&local, &["r.go"]), None), None);
        let vendored_dir = mkdir(&main_dir.join("vendor/example.com/v"));
        let vendored = pkg("example.com/v", &vendored_dir, Some(module("example.com/v", "v1.2.0", &vendored_dir, false)));
        assert_eq!(immutable_seed_hash(&vendored, &files(&vendored_dir, &["v.go"]), None), None);

        // The standard library of a released GOROOT: keyed by path and the
        // toolchain identity.
        let rt_dir = mkdir(&goroot.join("src/runtime"));
        let os_dir = mkdir(&goroot.join("src/os"));
        let runtime = pkg("runtime", &rt_dir, None);
        let os = pkg("os", &os_dir, None);
        let os_files = files(&os_dir, &["file.go"]);
        assert!(released_goroot([&runtime, &os]).is_none(), "no VERSION: a source build");
        assert_eq!(immutable_seed_hash(&os, &os_files, None), None);
        fs::write(goroot.join("VERSION"), "go1.27.5\n").unwrap();
        let g = released_goroot([&runtime, &os]).unwrap();
        let std_key = immutable_seed_hash(&os, &os_files, Some(&g)).expect("released GOROOT");
        fs::write(goroot.join("VERSION"), "go1.27.6\n").unwrap();
        let g2 = released_goroot([&runtime, &os]).unwrap();
        assert_ne!(immutable_seed_hash(&os, &os_files, Some(&g2)).unwrap(), std_key);
        // ...but not when `std` is the main module (linting GOROOT/src).
        let std_main = pkg("os", &os_dir, Some(module("std", "", &goroot.join("src"), true)));
        assert_eq!(immutable_seed_hash(&std_main, &os_files, Some(&g2)), None);
        // A module-cache key does not carry the GOROOT identity.
        assert_eq!(immutable_seed_hash(&rc, &rc_files, Some(&g2)).as_deref(), Some(key.as_str()));

        for d in [&rc_dir, &v2_dir, &unescaped] {
            set_readonly(d, false);
        }
        let _ = fs::remove_dir_all(&tmp);
    }

    /// The hints an overlay is written with come back on a hit and are
    /// recorded for the files the hit did not read, in any file order; a count
    /// that does not match the file list records nothing (PERF V9-98).
    #[test]
    fn hints_round_trip_through_the_overlay_file() {
        use crate::source_hints::lookup;
        let dir = scratch_dir("hints");
        let src_dir = Path::new("/seed-hints-test/pkg");
        let (a, b, c) = (src_dir.join("a.go"), src_dir.join("b.go"), src_dir.join("c.go"));
        let sources = vec![
            (c.clone(), b"package p\n// Deprecated: x\n".to_vec()),
            (a.clone(), b"package p\n//go:fix inline\n".to_vec()),
            (b.clone(), b"package p\n".to_vec()),
        ];
        let hints = hint_bytes(&sources);
        assert_eq!(hints.len(), 3);
        save_overlay(&dir, KEY.0, KEY.1, KEY.2, &sample_overlay(), &hints);
        let (_, loaded) = load_overlay(&dir, KEY.0, KEY.1, KEY.2).unwrap();
        assert_eq!(loaded, hints);

        // One file short (unreadable when written): nothing is recorded.
        record_hints(&[b.clone(), a.clone()], &loaded);
        assert_eq!(lookup(&a), None);
        record_hints(&[b.clone(), c.clone(), a.clone()], &loaded);
        let got = |p: &Path| lookup(p).map(|h| (h.may_contain_go_fix(), h.may_contain_deprecated()));
        assert_eq!(got(&a), Some((true, false)));
        assert_eq!(got(&b), Some((false, false)));
        assert_eq!(got(&c), Some((false, true)));
        let _ = fs::remove_dir_all(&dir);
    }
}
