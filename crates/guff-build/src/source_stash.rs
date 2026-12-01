//! Whole-file bytes the listing already read, handed to the type checker so it
//! does not open the same `.go` file a second time.
//!
//! `load_package_files` reads up to `GO_HEADER_BYTES` (64 KiB) of every
//! candidate `.go` file to evaluate build constraints and imports. When the file
//! is shorter than that, the header read *is* the whole file. The source seed
//! and the root type-check then `fs::read` the same path again — on prometheus
//! `./...` (cold) that was ~17k second opens, and `open()` is serialised in the
//! macOS kernel (docs/PERF_TASKS_V9.md §V9-4, §V9-21).
//!
//! Stashing only happens inside a [`Scope`] (one package load). Each entry is
//! taken (removed) by its first reader, and whatever is left when the last
//! scope ends is dropped, so bytes never outlive the load that read them: a
//! later load in the same process (tests, `--watch`) always reads the disk
//! again. Inside one load a reader sees exactly the bytes the listing
//! classified, which is the same snapshot `go list` + the compiler would race
//! on anyway.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

static ACTIVE: AtomicUsize = AtomicUsize::new(0);

fn store() -> &'static Mutex<HashMap<PathBuf, Vec<u8>>> {
    static S: OnceLock<Mutex<HashMap<PathBuf, Vec<u8>>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// Enables stashing until dropped. Nested / concurrent scopes share one store;
/// it is cleared when the last one ends.
#[must_use = "stashing stops when the scope is dropped"]
pub struct Scope(());

impl Scope {
    pub fn enter() -> Self {
        ACTIVE.fetch_add(1, Ordering::SeqCst);
        Scope(())
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        if ACTIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            release();
        }
    }
}

/// Drop every stashed entry now, keeping the scope. For the point after which
/// no reader is left (the end of type checking).
pub fn release() {
    let leftovers = std::mem::take(&mut *store().lock().unwrap_or_else(|e| e.into_inner()));
    drop(leftovers);
}

/// Keep `bytes` (the complete contents of `path`) for one later reader.
/// A no-op outside a [`Scope`].
pub(crate) fn put(path: PathBuf, mut bytes: Vec<u8>) {
    if ACTIVE.load(Ordering::Relaxed) == 0 {
        return;
    }
    bytes.shrink_to_fit();
    store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(path, bytes);
}

/// The stashed bytes of `path`, removing them, or `None`.
fn take(path: &Path) -> Option<Vec<u8>> {
    if ACTIVE.load(Ordering::Relaxed) == 0 {
        return None;
    }
    store().lock().unwrap_or_else(|e| e.into_inner()).remove(path)
}

/// `f` applied to the stashed bytes of `path`, leaving them for the reader
/// that takes them; `None` when nothing is stashed.
///
/// The issue cache keys a package by a hash of these bytes. It hashes before
/// the type checker takes them, so key and findings describe the same
/// snapshot even if the file is saved in between; hashing the disk instead
/// would store the listing-time findings under the new content's key.
pub fn peek<R>(path: &Path, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
    if ACTIVE.load(Ordering::Relaxed) == 0 {
        return None;
    }
    let guard = store().lock().unwrap_or_else(|e| e.into_inner());
    guard.get(path).map(|b| f(b))
}

/// `fs::read(path)`, served from the stash when the listing already read the
/// whole file in this load.
pub fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    match take(path) {
        Some(bytes) => Ok(bytes),
        None => std::fs::read(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test owns the process-wide store; splitting it would let the test
    // harness interleave scopes across threads.
    #[test]
    fn stash_lives_only_inside_a_scope_and_serves_once() {
        let dir = std::env::temp_dir().join(format!("guff-stash-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.go");
        std::fs::write(&p, b"package a\r\n").unwrap();

        // Outside a scope nothing is kept.
        put(p.clone(), b"stale".to_vec());
        assert_eq!(read(&p).unwrap(), b"package a\r\n");

        {
            let _s = Scope::enter();
            put(p.clone(), b"listed".to_vec());
            std::fs::write(&p, b"package b\n").unwrap();
            // Peeking leaves the bytes for the reader.
            assert_eq!(peek(&p, |b| b.to_vec()), Some(b"listed".to_vec()));
            // First reader gets the listing's snapshot, the next one the disk.
            assert_eq!(read(&p).unwrap(), b"listed");
            assert_eq!(peek(&p, |b| b.len()), None);
            assert_eq!(read(&p).unwrap(), b"package b\n");

            put(p.clone(), b"released".to_vec());
            release();
            assert_eq!(read(&p).unwrap(), b"package b\n");

            // Unconsumed entries are dropped when the scope ends ...
            put(p.clone(), b"leftover".to_vec());
        }
        // ... so a later load (watch mode) never sees them.
        {
            let _s = Scope::enter();
            assert_eq!(read(&p).unwrap(), b"package b\n");
        }
        // A missing file still reports the read error.
        let _ = std::fs::remove_file(&p);
        let _s = Scope::enter();
        assert!(read(&p).is_err());
    }
}
