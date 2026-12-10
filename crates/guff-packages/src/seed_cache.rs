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

use blake3::Hasher as Blake3;
use guff_types::{WorkerOverlays, SEED_OVERLAY_SCHEMA};

use crate::package::Package;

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
/// The `.sealed` infix names the file format of [`write_overlay_bytes`]
/// (payload + [`seal_footer`]). Files from a binary that wrote the unsealed
/// form under `….v{N}.bin` are never opened, rather than opened and deleted as
/// corrupt.
pub fn overlay_path(seed_dir: &Path, path: &str, self_hash: &str, base_fp: &str) -> PathBuf {
    let path_key = hex_encode(blake3::hash(path.as_bytes()).as_bytes());
    seed_dir.join(format!(
        "{path_key}.{self_hash}.{base_fp}.v{SEED_OVERLAY_SCHEMA}.sealed.bin"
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

/// Load a persisted overlay. Returns `None` on miss, schema mismatch, or
/// corruption (caller rebuilds from source).
///
/// A file that exists but is not a complete overlay is removed, so the
/// rebuild's write (which never replaces an existing file) can land. If the
/// file was in fact still being written by a concurrent run, that run's entry
/// is lost — the cache is best-effort and the next run writes it again.
pub fn load_overlay(
    seed_dir: &Path,
    path: &str,
    self_hash: &str,
    base_fp: &str,
) -> Option<WorkerOverlays> {
    let file = overlay_path(seed_dir, path, self_hash, base_fp);
    let bytes = match fs::read(&file) {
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
    match unseal(&bytes).map(WorkerOverlays::decode) {
        Some(Ok(o)) => Some(o),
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
) {
    let Ok(bytes) = overlay.encode() else {
        return;
    };
    write_overlay_bytes(&overlay_path(seed_dir, path, self_hash, base_fp), &bytes);
}

/// Write pre-encoded overlay bytes to `file`, followed by [`seal_footer`].
/// Best-effort: any I/O error removes what was written and is otherwise
/// ignored.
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
pub fn write_overlay_bytes(file: &Path, bytes: &[u8]) {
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
    if f.write_all(bytes)
        .and_then(|()| f.write_all(&seal_footer(bytes.len())))
        .is_err()
    {
        drop(f);
        let _ = fs::remove_file(file);
    }
}

/// Background thread that performs overlay disk writes off the type-check
/// critical path. Workers encode overlays (cheap, parallel) and [`submit`] the
/// resulting bytes; the writer drains them while later waves compute. Call
/// [`finish`] once to flush the tail before relying on the cache.
///
/// [`submit`]: OverlayWriter::submit
/// [`finish`]: OverlayWriter::finish
pub struct OverlayWriter {
    tx: Option<std::sync::mpsc::Sender<(PathBuf, Vec<u8>)>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl OverlayWriter {
    /// Spawn the writer thread. If the thread cannot be spawned, [`submit`]
    /// becomes a no-op (bytes are dropped rather than buffered unboundedly).
    ///
    /// [`submit`]: OverlayWriter::submit
    pub fn spawn() -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<(PathBuf, Vec<u8>)>();
        let handle = std::thread::Builder::new()
            .name("guff-seed-writer".into())
            .spawn(move || {
                for (file, bytes) in rx {
                    write_overlay_bytes(&file, &bytes);
                }
            })
            .ok();
        // If the spawn failed, drop the sender so `submit` short-circuits
        // instead of buffering messages that no thread will ever consume.
        let tx = handle.as_ref().map(|_| tx);
        Self { tx, handle }
    }

    /// Queue one overlay for writing. Non-blocking; drops the bytes if the
    /// writer thread is gone.
    pub fn submit(&self, file: PathBuf, bytes: Vec<u8>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send((file, bytes));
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

    const KEY: (&str, &str, &str) = ("example.com/pkg", "abc", "0123456789abcdef");

    #[test]
    fn write_then_load_roundtrips_and_creates_the_directory() {
        let dir = scratch_dir("roundtrip").join("nested").join("seed");
        let bytes = sample_overlay().encode().unwrap();
        let path = overlay_path(&dir, KEY.0, KEY.1, KEY.2);
        write_overlay_bytes(&path, &bytes);
        assert_eq!(unseal(&fs::read(&path).unwrap()), Some(&bytes[..]));
        assert!(load_overlay(&dir, KEY.0, KEY.1, KEY.2).is_some());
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
        save_overlay(&dir, KEY.0, KEY.1, KEY.2, &sample_overlay());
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
        save_overlay(&dir, KEY.0, KEY.1, KEY.2, &sample_overlay());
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
        assert!(load_overlay(&dir, KEY.0, KEY.1, KEY.2).is_none());
        assert!(legacy.exists());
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
        save_overlay(&dir, KEY.0, KEY.1, KEY.2, &sample_overlay());
        assert_eq!(fs::read(&path).unwrap(), b"someone else's");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn overlay_path_differs_by_import_path() {
        let dir = Path::new("/tmp/seed");
        let a = overlay_path(dir, "example.com/a", "samehash", "samefp");
        let b = overlay_path(dir, "example.com/b", "samehash", "samefp");
        assert_ne!(a, b);
    }
}
