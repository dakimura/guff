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
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

static ACTIVE: AtomicUsize = AtomicUsize::new(0);

/// Set by [`release`], cleared by the outermost [`Scope::enter`]: once the
/// type check has released the store, nothing [`offer`]ed can still find a
/// reader, so it is not kept through analyze (where peak RSS is).
static RELEASED: AtomicBool = AtomicBool::new(false);

/// Set by [`peek_for_key`], cleared by the outermost [`Scope::enter`]: no
/// [`offer`] is kept once the issue cache has started keying files.
static OFFERS_CLOSED: AtomicBool = AtomicBool::new(false);

/// Entries are shared so [`peek`] can run its closure outside the lock: the
/// issue cache hashes every root file through it from all rayon workers at
/// once, and hashing under one process-wide mutex serialised them (V9-83).
fn store() -> &'static Mutex<HashMap<PathBuf, Arc<Vec<u8>>>> {
    static S: OnceLock<Mutex<HashMap<PathBuf, Arc<Vec<u8>>>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// Enables stashing until dropped. Nested / concurrent scopes share one store;
/// it is cleared when the last one ends.
#[must_use = "stashing stops when the scope is dropped"]
pub struct Scope(());

impl Scope {
    /// Only the outermost scope (no other one alive) reopens the store. A
    /// nested or concurrent scope (another load inside the same run, or a
    /// parallel test in the same process) entered after the cache keyed its
    /// files must not let a still-running format thread offer older bytes
    /// than the key saw, nor keep bytes past [`release`]; such a scope just
    /// reads the disk.
    pub fn enter() -> Self {
        let mut store = store().lock().unwrap_or_else(|e| e.into_inner());
        if ACTIVE.fetch_add(1, Ordering::SeqCst) == 0 {
            RELEASED.store(false, Ordering::SeqCst);
            OFFERS_CLOSED.store(false, Ordering::SeqCst);
            // Left by a scope that ended while an offer was in flight.
            store.clear();
        }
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
    RELEASED.store(true, Ordering::SeqCst);
    let leftovers = std::mem::take(&mut *store().lock().unwrap_or_else(|e| e.into_inner()));
    drop(leftovers);
}

/// Keep `bytes` (the complete contents of `path`) for one later reader.
/// A no-op outside a [`Scope`].
pub(crate) fn put(path: PathBuf, mut bytes: Vec<u8>) {
    if !accepting() {
        return;
    }
    bytes.shrink_to_fit();
    store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(path, Arc::new(bytes));
}

/// Keep `bytes` (the complete contents of `path`, read by someone other than
/// the listing) for one later reader, unless the store already holds `path`.
///
/// The format checks read every `.go` file of the linted directories while
/// the package graph loads. On a cached run the listing reads nothing (its
/// result is cached too), so the issue cache would read the root files a
/// second time to key them; offered bytes let it hash these instead, and a
/// root the cache misses is type-checked from the same bytes it was keyed by
/// (PERF V9-83). The listing's own bytes win over offered ones: they are what
/// it classified. A no-op outside a [`Scope`], after [`release`], and once
/// [`peek_for_key`] has run.
pub fn offer(path: PathBuf, mut bytes: Vec<u8>) {
    if !accepting() || OFFERS_CLOSED.load(Ordering::Relaxed) {
        return;
    }
    let mut store = store().lock().unwrap_or_else(|e| e.into_inner());
    // Re-checked under the lock: `release` empties the store and
    // `peek_for_key` closes it under the lock, so an offer that raced past
    // the first check cannot land after either.
    if RELEASED.load(Ordering::Relaxed) || OFFERS_CLOSED.load(Ordering::Relaxed) {
        return;
    }
    if let std::collections::hash_map::Entry::Vacant(slot) = store.entry(path) {
        bytes.shrink_to_fit();
        slot.insert(Arc::new(bytes));
    }
}

/// Inside a [`Scope`] and before [`release`]: what is stored now can still
/// reach a reader.
fn accepting() -> bool {
    ACTIVE.load(Ordering::Relaxed) != 0 && !RELEASED.load(Ordering::Relaxed)
}

/// [`peek`] for the issue cache's key, closing the stash to [`offer`]s from
/// now on (until the next [`Scope::enter`]).
///
/// An offer landing after the key was computed from the disk would hand the
/// type checker other bytes than the key's: the format checks read `a.go`
/// (V1), the user saves V2, the key hashes V2 from disk, the check offers V1,
/// and the type checker of the missed root takes V1 — V1's findings stored
/// under V2's key and served on every later run of V2. Once closed, a file
/// the key did not find here is read from disk by both, and the type checker
/// sees what the key saw or newer, as before offers existed. The listing's
/// [`put`]s are not affected: the key is computed after the listing.
pub fn peek_for_key<R>(path: &Path, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
    if ACTIVE.load(Ordering::Relaxed) == 0 {
        return None;
    }
    if !OFFERS_CLOSED.load(Ordering::Relaxed) {
        // Under the lock `offer` checks the flag in, so an offer either
        // landed before (and is seen below) or sees the flag.
        let _store = store().lock().unwrap_or_else(|e| e.into_inner());
        OFFERS_CLOSED.store(true, Ordering::SeqCst);
    }
    peek(path, f)
}

/// The stashed bytes of `path`, removing them, or `None`.
fn take(path: &Path) -> Option<Vec<u8>> {
    if ACTIVE.load(Ordering::Relaxed) == 0 {
        return None;
    }
    let bytes = store().lock().unwrap_or_else(|e| e.into_inner()).remove(path)?;
    // Only a `peek` running at this very moment still holds a reference.
    Some(Arc::try_unwrap(bytes).unwrap_or_else(|shared| (*shared).clone()))
}

/// Drop the stashed bytes of `path`, a file the listing looked at but does not
/// list.
pub fn discard(path: &Path) {
    drop(take(path));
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
    let bytes = store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(path)
        .cloned()?;
    Some(f(&bytes))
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
        // Offered bytes: kept only when the listing has none for the path,
        // and no longer once the type check released the store.
        {
            let q = dir.join("b.go");
            std::fs::write(&q, b"package disk\n").unwrap();
            offer(q.clone(), b"offered outside".to_vec());
            assert_eq!(read(&q).unwrap(), b"package disk\n");

            let _s = Scope::enter();
            put(p.clone(), b"listed".to_vec());
            offer(p.clone(), b"formatted".to_vec());
            offer(q.clone(), b"formatted".to_vec());
            offer(q.clone(), b"formatted again".to_vec());
            assert_eq!(peek(&p, |b| b.to_vec()), Some(b"listed".to_vec()));
            // A peek may run while another reader takes the entry.
            assert_eq!(peek(&q, |b| {
                let taken = read(&q).unwrap();
                assert_eq!(taken, b"formatted");
                b.to_vec()
            }), Some(b"formatted".to_vec()));
            assert_eq!(read(&q).unwrap(), b"package disk\n");
            assert_eq!(read(&p).unwrap(), b"listed");

            // The key's peek sees what was stashed and offered before it,
            // and closes the stash to later offers (not to the listing).
            let r = dir.join("c.go");
            put(p.clone(), b"listed".to_vec());
            offer(q.clone(), b"offered before".to_vec());
            assert_eq!(peek_for_key(&p, |b| b.to_vec()), Some(b"listed".to_vec()));
            assert_eq!(peek_for_key(&q, |b| b.to_vec()), Some(b"offered before".to_vec()));
            assert_eq!(peek_for_key(&r, |b| b.len()), None);
            offer(r.clone(), b"offered after".to_vec());
            assert_eq!(peek(&r, |b| b.len()), None);
            put(r.clone(), b"listed after".to_vec());
            assert_eq!(read(&r).unwrap(), b"listed after");
            assert_eq!(read(&p).unwrap(), b"listed");
            assert_eq!(read(&q).unwrap(), b"offered before");

            release();
            offer(q.clone(), b"too late".to_vec());
            assert_eq!(peek(&q, |b| b.len()), None);
            put(q.clone(), b"too late".to_vec());
            assert_eq!(peek(&q, |b| b.len()), None);
            // A nested scope (another load in the same run, or a parallel
            // test) does not reopen a released or keyed store ...
            {
                let _t = Scope::enter();
                offer(q.clone(), b"nested".to_vec());
                put(q.clone(), b"nested".to_vec());
                assert_eq!(read(&q).unwrap(), b"package disk\n");
            }
        }
        // ... a new outermost load (watch mode) accepts offers again.
        {
            let q = dir.join("b.go");
            let _s = Scope::enter();
            offer(q.clone(), b"next load".to_vec());
            assert_eq!(read(&q).unwrap(), b"next load");
            assert_eq!(peek_for_key(&q, |b| b.len()), None);
            let _t = Scope::enter();
            offer(q.clone(), b"after key".to_vec());
            assert_eq!(read(&q).unwrap(), b"package disk\n");
            let _ = std::fs::remove_file(&q);
        }
        // A missing file still reports the read error.
        let _ = std::fs::remove_file(&p);
        let _s = Scope::enter();
        assert!(read(&p).is_err());
    }
}
