//! "Could this file contain X?" bits for dependency sources, recorded while the
//! source seed already holds their bytes.
//!
//! Two analyzers scan *dependency* files that the run never keeps in memory:
//! govet `inline` looks for `//go:fix inline` directives in every package a
//! selector resolves into, and staticcheck `SA1019` looks for `Deprecated:`
//! docs. Both first run a cheap substring probe over the whole file and skip
//! it on a miss — which is nearly every file. On prometheus `./...` that was
//! ~6,900 (inline) plus several thousand (SA1019) `open` + `read` calls during
//! analyze, and `open` alone was ~2–3% of cold CPU.
//!
//! The source seed reads each source dependency's `compiled_go_files` on every
//! run (warm runs too: the bytes key the overlay cache), so it can answer the
//! probe for free. [`record`] stores one byte per file; a consumer that gets
//! `Some(hints)` saying the marker is absent may skip the read, and anything
//! else (no entry — export-data deps, test files the seed skipped, roots
//! that were never seeded — or a marker that *is* present) falls back to
//! reading the file exactly as before.
//!
//! Each bit is a **necessary condition** for its consumer's own probe, so a
//! skip can never change an answer:
//! - [`SourceHints::may_contain_go_fix`]: the file contains `go:fix`. This is
//!   `guff_govet::inline::may_carry_fix_inline` byte for byte.
//! - [`SourceHints::may_contain_deprecated`]: the file contains `Deprecated:`.
//!   Every marker `SA1019`'s `src_has_deprecated_doc` /
//!   `src_has_package_deprecated_doc` searches for (`// Deprecated:`,
//!   `* Deprecated:`, `\nDeprecated:`) contains it, and the package-doc probe
//!   searches a prefix of the file.
//! - [`SourceHints::may_contain_package_deprecated`]: that marker appears
//!   before the first `\npackage`, where `src_has_package_deprecated_doc` stops
//!   looking. Most files with a `Deprecated:` have it on a declaration, and
//!   opening each of them for a package doc cost 1% of teleport's CPU.
//!
//! The store is process-wide and keyed by path, like the per-analyzer caches
//! it sits under (`inline`'s decl cache, `SA1019`'s dep store). A later seed
//! that re-reads a path overwrites its entry.
//!
//! The key is the first 128 bits of the path's BLAKE3 hash, not a copy of the
//! path. The entries are written from the seed's worker threads and live to
//! the end of the run; ~13k small `PathBuf` copies (prometheus `./...`)
//! interleaved with the seed's transient AST allocations cost a measured
//! +13 MiB of peak RSS, the fixed-size keys nothing measurable. A false skip
//! would need two paths of one run to collide in 128 bits.

use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

use crate::hash::HashMap;

const GO_FIX: u8 = 1 << 0;
const DEPRECATED: u8 = 1 << 1;
const PACKAGE_DEPRECATED: u8 = 1 << 2;

/// Version of what the bits of [`SourceHints::bits`] mean. The seed overlay
/// cache persists them (PERF V9-98) and names its files after this, so bump it
/// when a bit is added or a probe changes: an older file would otherwise read
/// a new bit as "absent" and a consumer would skip a file it must read.
pub const BITS_VERSION: u32 = 2;

/// The probe results for one file's bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceHints {
    bits: u8,
}

impl SourceHints {
    /// Probe `src` for every marker.
    pub fn of(src: &[u8]) -> Self {
        let mut bits = 0;
        if memchr::memmem::find(src, b"go:fix").is_some() {
            bits |= GO_FIX;
        }
        if let Some(first) = memchr::memmem::find(src, b"Deprecated:") {
            bits |= DEPRECATED;
            // `SA1019` ends the preamble at the first `\npackage`, or at byte 0
            // when the file starts with the clause. Neither: say "may".
            let in_preamble = match memchr::memmem::find(src, b"\npackage") {
                Some(clause) => first < clause,
                None => !src.starts_with(b"package"),
            };
            if in_preamble {
                bits |= PACKAGE_DEPRECATED;
            }
        }
        Self { bits }
    }

    /// The probe results as one byte, for the seed overlay cache to persist
    /// (PERF V9-98).
    pub fn bits(self) -> u8 {
        self.bits
    }

    /// Hints persisted by [`Self::bits`]. Unknown bits are kept: they only
    /// ever say "may contain", which makes a consumer read the file.
    pub fn from_bits(bits: u8) -> Self {
        Self { bits }
    }

    /// The file contains `go:fix` (a `//go:fix inline` directive is possible).
    pub fn may_contain_go_fix(self) -> bool {
        self.bits & GO_FIX != 0
    }

    /// The file contains `Deprecated:` (a deprecation doc is possible).
    pub fn may_contain_deprecated(self) -> bool {
        self.bits & DEPRECATED != 0
    }

    /// The file contains `Deprecated:` above its `package` clause (a package
    /// deprecation doc is possible).
    pub fn may_contain_package_deprecated(self) -> bool {
        self.bits & PACKAGE_DEPRECATED != 0
    }
}

fn store() -> &'static RwLock<HashMap<u128, SourceHints>> {
    static STORE: OnceLock<RwLock<HashMap<u128, SourceHints>>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(HashMap::default()))
}

fn key(path: &Path) -> u128 {
    let hash = blake3::hash(path.as_os_str().as_encoded_bytes());
    let mut first = [0u8; 16];
    first.copy_from_slice(&hash.as_bytes()[..16]);
    u128::from_le_bytes(first)
}

/// Record the hints for files whose bytes the caller has just read.
pub fn record<'a>(files: impl IntoIterator<Item = (&'a Path, &'a [u8])>) {
    let hints: Vec<(u128, SourceHints)> = files
        .into_iter()
        .map(|(path, src)| (key(path), SourceHints::of(src)))
        .collect();
    if hints.is_empty() {
        return;
    }
    if let Ok(mut map) = store().write() {
        map.extend(hints);
    }
}

/// Record hints computed when the files were read by an earlier run (a seed
/// overlay hit that did not read them again, PERF V9-98).
pub fn record_bits<'a>(files: impl IntoIterator<Item = (&'a Path, SourceHints)>) {
    let hints: Vec<(u128, SourceHints)> = files.into_iter().map(|(p, h)| (key(p), h)).collect();
    if hints.is_empty() {
        return;
    }
    if let Ok(mut map) = store().write() {
        map.extend(hints);
    }
}

/// Drop the hints for `paths` (files that changed on disk).
///
/// `--watch` re-runs in the same process. A changed file is normally re-read
/// (and re-recorded) by the next pass's seed or root type-check, but nothing
/// guarantees the next pass reads it from source at all; forgetting it makes
/// the consumers read the file themselves until a seed records it again.
pub fn forget(paths: &[PathBuf]) {
    if let Ok(mut map) = store().write() {
        for path in paths {
            map.remove(&key(path));
        }
    }
}

/// The hints recorded for `path`, if a seed read it this process.
pub fn lookup(path: &Path) -> Option<SourceHints> {
    store().read().ok()?.get(&key(path)).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probes_each_marker() {
        let none = SourceHints::of(b"package p\n\nfunc F() {}\n");
        assert!(!none.may_contain_go_fix());
        assert!(!none.may_contain_deprecated());

        let fix = SourceHints::of(b"package p\n\n//go:fix inline\nfunc F() {}\n");
        assert!(fix.may_contain_go_fix());
        assert!(!fix.may_contain_deprecated());

        // All three doc shapes SA1019 probes for contain the marker.
        for src in [
            &b"// Deprecated: use G.\nfunc F() {}\n"[..],
            &b"/*\n * Deprecated: use G.\n */\npackage p\n"[..],
            &b"/*\nDeprecated: use G.\n*/\npackage p\n"[..],
        ] {
            let h = SourceHints::of(src);
            assert!(h.may_contain_deprecated());
            assert!(!h.may_contain_go_fix());
        }

        // Only a marker above the clause can be a package doc.
        let pkg = SourceHints::of(b"// Deprecated: x.\npackage p\n");
        assert!(pkg.may_contain_package_deprecated());
        let decl = SourceHints::of(b"package p\n\n// Deprecated: x.\nfunc F() {}\n");
        assert!(decl.may_contain_deprecated());
        assert!(!decl.may_contain_package_deprecated());
    }

    #[test]
    fn unrecorded_paths_have_no_hints() {
        let dir = Path::new("/source-hints-test/recorded");
        let a = dir.join("a.go");
        let b = dir.join("b.go");
        record([(a.as_path(), &b"package p // Deprecated: x\n"[..])]);
        assert_eq!(lookup(&a).map(SourceHints::may_contain_deprecated), Some(true));
        assert_eq!(lookup(&b), None);
        // A re-read overwrites the earlier answer.
        record([(a.as_path(), &b"package p\n"[..])]);
        assert_eq!(lookup(&a).map(SourceHints::may_contain_deprecated), Some(false));
        // A changed file is forgotten until something reads it again.
        forget(&[a.clone()]);
        assert_eq!(lookup(&a), None);
    }
}
