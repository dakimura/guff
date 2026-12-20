//! Package directories whose files never change under a fixed path.
//!
//! Two caches key such files by path instead of by their bytes or stat: the
//! issue cache's graph key (guff-runner, PERF V9-91) and the source seed's
//! overlay cache ([`crate::seed_cache::pkg_immutable_self_hash`], V9-98). Both
//! rest on the same decision (issue #323, option 2, by the owner): a module
//! extracted read-only into the module cache under `<path>@<version>`, and the
//! `src/` of a released GOROOT, are not edited in place. They share this one
//! predicate so the two caches cannot disagree about which files that covers.

use std::fs;
use std::path::{Path, PathBuf};

use crate::package::Package;

/// The GOROOT the graph's standard library was listed from, when it is a
/// released toolchain (has a `VERSION` file).
///
/// Its `src/` files are keyed by path and [`Self::identity`] instead of
/// size+mtime: a toolchain's sources only change when it is reinstalled. A
/// GOROOT without `VERSION` is a source build (`gotip`, a Go contributor's
/// master checkout) whose files are edited in place, and keeps the stat. A
/// release-branch checkout does carry `VERSION`, so editing its `src/` in place
/// goes unnoticed until `guff cache clean` — the trade the owner accepted for
/// GOROOT in #323.
pub struct ReleasedGoroot {
    /// `$GOROOT/src`.
    pub src: PathBuf,
    /// `$GOROOT/VERSION` verbatim, then the size and mtime of `VERSION` and of
    /// `bin/go`. The text alone misses a distro package that backports a fix
    /// into the same directory under the same `VERSION` (Debian's
    /// `golang-1.NN`); a package update rewrites both files.
    pub identity: String,
}

/// Find [`ReleasedGoroot`] from the graph itself — `runtime` is listed by
/// every Go program and sits at `$GOROOT/src/runtime` — so the key follows
/// whatever toolchain `go list` used rather than guff's own environment.
///
/// Standard-library packages have no `Module` unless the main module *is*
/// `std` (linting inside `$GOROOT/src`), and then nothing is treated as
/// immutable: those are the files being edited.
pub fn released_goroot<'a>(pkgs: impl IntoIterator<Item = &'a Package>) -> Option<ReleasedGoroot> {
    let runtime = pkgs
        .into_iter()
        .find(|p| p.pkg_path == "runtime" && p.module.is_none() && p.for_test.is_empty())?;
    if runtime.dir.file_name()? != "runtime" {
        return None;
    }
    let src = runtime.dir.parent()?;
    if src.file_name()? != "src" {
        return None;
    }
    let root = src.parent()?;
    let version_file = root.join("VERSION");
    let mut identity = fs::read_to_string(&version_file).ok()?;
    if identity.trim().is_empty() {
        return None;
    }
    let go_bin = root.join("bin").join(if cfg!(windows) { "go.exe" } else { "go" });
    for f in [&version_file, &go_bin] {
        // A missing `bin/go` (a GOROOT handed over without its binary) is
        // part of the identity too, not a reason to fall back.
        let (len, mtime) = fs::metadata(f).map_or((0, 0), |m| {
            let mtime = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            (u128::from(m.len()), mtime)
        });
        identity.push_str(&format!("\n{len} {mtime}"));
    }
    Some(ReleasedGoroot {
        src: src.to_path_buf(),
        identity,
    })
}

/// The directory under which `pkg`'s files never change for a fixed path, if
/// any: a non-main module extracted to the module cache
/// (`.../<escaped path>@<version>`, read-only and checked against `go.sum`),
/// or `$GOROOT/src` of a [`ReleasedGoroot`] for a standard-library package.
///
/// A module replaced by a local directory, a vendored one, and the main
/// module all fail the `<path>@<version>` test and keep their stat, and so does
/// a module-cache package whose directory is writable (`-modcacherw`). Files
/// outside the directory (cgo's generated files in the build cache) do too.
pub fn immutable_dir<'a>(pkg: &'a Package, goroot: Option<&'a ReleasedGoroot>) -> Option<&'a Path> {
    match &pkg.module {
        Some(m) => {
            if m.main || m.version.is_empty() || m.replace.is_some() {
                return None;
            }
            // `module.EscapeVersion` is the same escaping as the path's
            // (`v1.0.0-RC1` is extracted to `@v1.0.0-!r!c1`).
            let want = format!(
                "{}@{}",
                guff_golist::escape_path(&m.path)?,
                guff_golist::escape_path(&m.version)?
            );
            if !m.dir.ends_with(Path::new(&want)) {
                return None;
            }
            // Go extracts modules read-only (dirs 0555, files 0444). A
            // writable package directory means `-modcacherw` (or a manual
            // chmod): the user may be editing a dependency in place to debug
            // it, so its files keep the stat. One stat per package instead of
            // one per file.
            let writable = fs::metadata(&pkg.dir).map_or(true, |md| !md.permissions().readonly());
            (!writable).then_some(m.dir.as_path())
        }
        None => {
            let g = goroot?;
            pkg.dir.starts_with(&g.src).then_some(g.src.as_path())
        }
    }
}
