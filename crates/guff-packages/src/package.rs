//! [`Package`], [`Module`], and related types.
//!
//! Port of `packages.Package`, `packages.Module`, and `packages.Error` from `packages.go`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use guff::ast::File;
use guff::position::FileSet;
use guff_types::api::Info;
use guff_types::arena::{ObjectArena, PackageId, ScopeArena, TypeArena};
use guff_types::arena::PackageArena;
use guff_types::sizes::Sizes;

/// Type-checker arenas and results for a loaded package.
///
/// Holds the ownership of `guff-types` state produced when a package is
/// type-checked from source. Consumers such as `guff-ssa` take this bundle to
/// build SSA without re-running the checker.
#[derive(Clone)]
pub struct TypecheckArtifacts {
    pub type_pkg: PackageId,
    pub types: TypeArena,
    pub objects: ObjectArena,
    pub scopes: ScopeArena,
    pub packages: PackageArena,
    /// Shared with [`Package::types_info`] and SSA [`Program`] via Arc so
    /// buildir does not deep-clone the (often large) `types`/`defs`/`uses` maps.
    ///
    /// The analyze scheduler [`Releasable::replace`]s it with an empty map when
    /// the package's last action finishes (with [`Package::types_info`]): like
    /// the syntax trees, only the package's own actions read it. Other
    /// packages' actions do read these artifacts — fact inheritance resolves
    /// object paths in a dependency's arenas — but never its `info`.
    pub info: Releasable<Arc<Info>>,
}

impl TypecheckArtifacts {
    /// Deep copy for SSA construction without consuming the package's artifacts.
    pub fn snapshot(&self) -> Self {
        self.clone()
    }

    /// Clone arenas SSA actually uses. `scopes` are unused by
    /// [`guff_ssa::ssautil::build_package_for_analysis`] and are left empty to
    /// avoid cloning a large ScopeArena on every buildir package. `info` is an
    /// Arc bump (shared with the package and other readers).
    pub fn snapshot_for_ssa(&self) -> Self {
        Self {
            type_pkg: self.type_pkg,
            types: self.types.clone(),
            objects: self.objects.clone(),
            scopes: ScopeArena::new(),
            packages: self.packages.clone(),
            info: Arc::clone(&self.info).into(),
        }
    }
}

/// A value that can be swapped out through a shared reference.
///
/// Reads like the `T` it wraps (`Deref`/`DerefMut`); [`Releasable::replace`]
/// is the one write through `&self`. [`Package`] keeps its type information in
/// these so the analyze scheduler can free a finished package's `Info` maps
/// while every action still holds its `Arc<Package>` (PERF_TASKS_V9 §V9-10).
/// [`Syntax`] is the same idea for the trees.
#[derive(Default)]
pub struct Releasable<T>(std::cell::UnsafeCell<T>);

// Safety: the cell is only written through `&mut self` or through `replace`,
// whose contract is that nobody else is looking at the value. Everything else
// is a shared read of a `T`.
unsafe impl<T: Sync + Send> Sync for Releasable<T> {}

impl<T> Releasable<T> {
    /// Swap in `value`, returning the old one.
    ///
    /// # Safety
    ///
    /// No reference into the value may be alive, and none may be created
    /// concurrently: nothing may read it while this runs. Reads that happen
    /// strictly *after* it see `value`.
    pub unsafe fn replace(&self, value: T) -> T {
        // Safety: forwarded to the caller.
        std::mem::replace(unsafe { &mut *self.0.get() }, value)
    }

    pub fn into_inner(self) -> T {
        self.0.into_inner()
    }
}

impl<T> From<T> for Releasable<T> {
    fn from(value: T) -> Self {
        Self(std::cell::UnsafeCell::new(value))
    }
}

impl<T> std::ops::Deref for Releasable<T> {
    type Target = T;
    fn deref(&self) -> &T {
        // Safety: see `unsafe impl Sync` — mutation is excluded by `replace`'s
        // contract while this borrow lives.
        unsafe { &*self.0.get() }
    }
}

impl<T> std::ops::DerefMut for Releasable<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.0.get_mut()
    }
}

impl<T: Clone> Clone for Releasable<T> {
    fn clone(&self) -> Self {
        Self::from((**self).clone())
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Releasable<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

/// A package's parsed files: [`Package::syntax`].
///
/// Reads like the `Vec<File>` it wraps (`Deref`/`DerefMut`). The one thing a
/// plain `Vec` field cannot do is [`Syntax::release`]: free the trees through
/// a shared `&Package`. The analyze scheduler needs that because every action
/// holds an `Arc<Package>` until the whole graph is dropped, while the last
/// reader of a package's trees is that package's last action — on prometheus
/// `./...` the trees of the packages that finished early are ~100 MiB of the
/// analyze peak (PERF_TASKS_V9 §V9-9).
#[derive(Default)]
pub struct Syntax(std::cell::UnsafeCell<Vec<File>>);

// Safety: the cell is only ever written through `&mut self` or through
// `release`, whose contract is that no other thread (and no live borrow) is
// looking at the trees. Everything else is a shared read of a `Vec<File>`,
// which is `Sync`.
unsafe impl Sync for Syntax {}

impl Syntax {
    /// Free the trees, leaving the package with no files.
    ///
    /// # Safety
    ///
    /// No reference into the trees may be alive, and none may be created
    /// concurrently: nothing may read this package's `syntax` (directly, via
    /// `Pass::files`, or via pointers such as `InspectResult`'s) while this
    /// runs. Reads that happen strictly *after* it see an empty `Vec`.
    pub unsafe fn release(&self) {
        // Safety: forwarded to the caller.
        drop(std::mem::take(unsafe { &mut *self.0.get() }));
    }
}

impl From<Vec<File>> for Syntax {
    fn from(files: Vec<File>) -> Self {
        Self(std::cell::UnsafeCell::new(files))
    }
}

impl std::ops::Deref for Syntax {
    type Target = Vec<File>;
    fn deref(&self) -> &Vec<File> {
        // Safety: see `unsafe impl Sync` — mutation is excluded by `release`'s
        // contract while this borrow lives.
        unsafe { &*self.0.get() }
    }
}

impl std::ops::DerefMut for Syntax {
    fn deref_mut(&mut self) -> &mut Vec<File> {
        self.0.get_mut()
    }
}

impl<'a> IntoIterator for &'a Syntax {
    type Item = &'a File;
    type IntoIter = std::slice::Iter<'a, File>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl Clone for Syntax {
    fn clone(&self) -> Self {
        Self::from((**self).clone())
    }
}

impl std::fmt::Debug for Syntax {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// A loaded Go package.
///
/// Equivalent to `packages.Package`.
#[derive(Default)]
pub struct Package {
    /// Unique identifier from the build system (typically the import path).
    pub id: String,
    /// Package name from source `package` declarations.
    pub name: String,
    /// Import path used by `go/types`.
    pub pkg_path: String,
    /// Directory containing package sources.
    pub dir: PathBuf,
    /// Errors from metadata lookup, parsing, or type checking.
    pub errors: Vec<Error>,
    /// Absolute paths of Go source files.
    pub go_files: Vec<PathBuf>,
    /// Go files suitable for type checking.
    pub compiled_go_files: Vec<PathBuf>,
    /// Non-Go source files (assembly, C, etc.).
    pub other_files: Vec<PathBuf>,
    /// Files embedded with `go:embed`.
    pub embed_files: Vec<PathBuf>,
    /// `go:embed` patterns.
    pub embed_patterns: Vec<PathBuf>,
    /// Source files excluded by the current build configuration.
    pub ignored_files: Vec<PathBuf>,
    /// Path to export data for the package.
    pub export_file: PathBuf,
    /// Install path of the `.a` file or binary.
    pub target: PathBuf,
    /// Import path → imported package.
    pub imports: HashMap<String, Arc<Package>>,
    /// Transitive dependency import paths from `go list`.
    ///
    /// `Arc<str>` rather than `String`: a graph names the same few thousand ids
    /// hundreds of thousands of times (prometheus `./...`: 368k entries, 1,718
    /// distinct), so loaders share one allocation per id ([`DepInterner`]) and
    /// every `Package` clone copies pointers instead of strings.
    pub deps: Vec<Arc<str>>,
    /// Module metadata when available.
    pub module: Option<Module>,
    /// Package under test, if any (`ForTest` in go list JSON).
    pub for_test: String,
    /// [`Self::deps`] of the plain `P` that [`crate::filter_duplicate_packages`]
    /// dropped in favour of this `P [P.test]` — i.e. the dependencies of P's
    /// **production** files alone.
    ///
    /// `None` for every other package, including a plain `P` that survived (its
    /// own `deps` already are the production ones). Only the seed reads it: the
    /// seed compiles production files for every path but the augmented ones, so
    /// it needs production edges to order them, and `P [P.test]`'s own `deps`
    /// carry whatever the tests import. See `dedup::seed_variant_rank`.
    pub production_deps: Option<Vec<Arc<str>>>,
    /// True when the package has cgo sources (`CgoFiles`). Used by C-3e to
    /// decide which packages need a `go list -compiled=true` attach.
    pub has_cgo: bool,
    /// True when a package without cgo sources has SWIG ones (`SwigFiles`,
    /// `SwigCXXFiles`): its build has Go files that are in no list here. Only
    /// to be relied on where [`Self::go_files`] is empty.
    pub uses_swig: bool,
    /// The listing knew of nothing wrong with this cgo package, but there is no
    /// cgo output for it. Either cgo failed, and the `go list` error in
    /// [`Self::errors`] says why, or it never ran and there is no such error.
    pub cgo_failed: bool,
    /// `CgoFiles`: the sources that import "C". They are in `go_files` as well.
    pub cgo_files: Vec<PathBuf>,

    // -- Filled in Phase 4; left empty in Phase 2 --

    /// Type-checked package (arena id).
    pub types: Option<PackageId>,
    /// Owned type-checker state (`Types`, `TypesInfo`, arenas).
    pub type_artifacts: Option<TypecheckArtifacts>,
    /// The predeclared handles `type_artifacts`' arenas were built with, so a
    /// consumer can type-check again inside them
    /// ([`guff_types::Checker::reopen`]; revive's std-only check). Shared with
    /// the seed (an `Arc` bump) when the package was checked from one.
    pub predeclared: Option<Arc<guff_types::Predeclared>>,
    /// Shared file set for syntax and types.
    pub fset: Option<Arc<FileSet>>,
    /// Whether the package or a dependency has type errors.
    pub ill_typed: bool,
    /// Parsed syntax trees for `compiled_go_files`.
    ///
    /// Only this package's own analyze actions may borrow it: the scheduler
    /// [`Syntax::release`]s it when the package's last action finishes, so an
    /// analyzer must not read an *imported* package's trees.
    pub syntax: Syntax,
    /// Source bytes for each entry in [`Self::syntax`] (same length/order).
    ///
    /// Filled during typecheck so byte-oriented analyzers (misspell, revive
    /// line/file length, bidichk, …) can avoid a second `fs::read` of files
    /// that were already loaded to parse.
    pub source_files: Vec<Arc<[u8]>>,
    /// Type information for syntax trees.
    ///
    /// Shared with [`TypecheckArtifacts::info`] (same `Arc`) when both are
    /// populated, so analyzers and buildir see one map without a deep clone.
    ///
    /// Like [`Self::syntax`], only this package's own analyze actions may read
    /// it: the scheduler releases it (and `type_artifacts.info`) when the
    /// package's last action finishes.
    pub types_info: Releasable<Option<Arc<Info>>>,
    /// Effective sizes for `types_info`.
    pub types_sizes: Option<Sizes>,
}

impl std::fmt::Debug for Package {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Package")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("pkg_path", &self.pkg_path)
            .field("dir", &self.dir)
            .field("errors", &self.errors)
            .field("go_files", &self.go_files)
            .field("compiled_go_files", &self.compiled_go_files)
            .field("imports", &self.imports.keys().collect::<Vec<_>>())
            .field("deps", &self.deps)
            .field("module", &self.module)
            .field("for_test", &self.for_test)
            .field("ill_typed", &self.ill_typed)
            .finish_non_exhaustive()
    }
}

impl Clone for Package {
    fn clone(&self) -> Self {
        Self {
            id: self.id.clone(),
            name: self.name.clone(),
            pkg_path: self.pkg_path.clone(),
            dir: self.dir.clone(),
            errors: self.errors.clone(),
            go_files: self.go_files.clone(),
            compiled_go_files: self.compiled_go_files.clone(),
            other_files: self.other_files.clone(),
            embed_files: self.embed_files.clone(),
            embed_patterns: self.embed_patterns.clone(),
            ignored_files: self.ignored_files.clone(),
            export_file: self.export_file.clone(),
            target: self.target.clone(),
            imports: self.imports.clone(),
            deps: self.deps.clone(),
            module: self.module.clone(),
            for_test: self.for_test.clone(),
            production_deps: self.production_deps.clone(),
            has_cgo: self.has_cgo,
            uses_swig: self.uses_swig,
            cgo_failed: self.cgo_failed,
            cgo_files: self.cgo_files.clone(),
            types: self.types,
            type_artifacts: None,
            predeclared: self.predeclared.clone(),
            fset: self.fset.clone(),
            ill_typed: self.ill_typed,
            syntax: self.syntax.clone(),
            source_files: self.source_files.clone(),
            types_info: self.types_info.clone(),
            types_sizes: self.types_sizes,
        }
    }
}

impl Package {
    /// Source bytes for the `i`-th syntax file, when retained at typecheck.
    pub fn source_bytes(&self, i: usize) -> Option<&[u8]> {
        self.source_files.get(i).map(|b| b.as_ref())
    }
}

/// Module metadata for a package.
///
/// Equivalent to `packages.Module`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Module {
    pub path: String,
    pub version: String,
    pub replace: Option<Box<Module>>,
    pub main: bool,
    pub indirect: bool,
    pub dir: PathBuf,
    pub go_mod: PathBuf,
    pub go_version: String,
    pub error: Option<ModuleError>,
}

/// Error loading a module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleError {
    pub err: String,
}

/// A package metadata, syntax, or type error.
///
/// Equivalent to `packages.Error`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub pos: String,
    pub msg: String,
    pub kind: ErrorKind,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let pos = if self.pos.is_empty() { "-" } else { &self.pos };
        write!(f, "{pos}: {}", self.msg)
    }
}

impl std::error::Error for Error {}

/// Source of a [`Error`].
///
/// Equivalent to `packages.ErrorKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ErrorKind {
    #[default]
    Unknown,
    List,
    Parse,
    Type,
}

/// Response from a package driver (`go list` or external tool).
///
/// Equivalent to `packages.DriverResponse`.
#[derive(Debug, Clone, Default)]
pub struct DriverResponse {
    pub not_handled: bool,
    pub compiler: String,
    pub arch: String,
    pub roots: Vec<String>,
    pub packages: Vec<Arc<Package>>,
    pub go_version: u32,
}

/// Shares one `Arc<str>` per distinct [`Package::deps`] entry across a load.
#[derive(Default)]
pub(crate) struct DepInterner(crate::hash::HashSet<Arc<str>>);

impl DepInterner {
    pub(crate) fn intern(&mut self, id: &str) -> Arc<str> {
        if let Some(shared) = self.0.get(id) {
            return shared.clone();
        }
        let shared: Arc<str> = Arc::from(id);
        self.0.insert(shared.clone());
        shared
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dep_interner_shares_one_arc_per_id() {
        let mut interner = DepInterner::default();
        let a = interner.intern("fmt");
        let b = interner.intern(&String::from("fmt"));
        let c = interner.intern("io");
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!((&*a, &*c), ("fmt", "io"));
    }

    #[test]
    fn package_default_is_empty() {
        let pkg = Package::default();
        assert!(pkg.id.is_empty());
        assert!(pkg.imports.is_empty());
        assert!(pkg.types.is_none());
        assert!(!pkg.ill_typed);
    }

    #[test]
    fn error_display_uses_dash_for_empty_pos() {
        let err = Error {
            pos: String::new(),
            msg: "boom".into(),
            kind: ErrorKind::List,
        };
        assert_eq!(err.to_string(), "-: boom");
    }
}
