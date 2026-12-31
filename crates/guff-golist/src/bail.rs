//! Reasons the native lister cannot handle a request (fall back to `go list`).

use std::fmt;

/// Native list refused the request; callers should fall back to `go list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bail {
    pub reason: BailReason,
    pub detail: String,
}

impl Bail {
    pub fn new(reason: BailReason, detail: impl Into<String>) -> Self {
        Self {
            reason,
            detail: detail.into(),
        }
    }
}

impl fmt::Display for Bail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "native list bail ({:?}): {}", self.reason, self.detail)
    }
}

impl std::error::Error for Bail {}

/// Why the native lister bailed (C-3c support matrix).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BailReason {
    /// No `go.mod` at or above `dir`.
    NoGoMod,
    /// `go` directive older than 1.17 (lazy module graph pruning required).
    GoVersionTooOld,
    /// `go.work` present but the cwd is not inside any `use` module.
    GoWork,
    /// `vendor/` directory present without usable `modules.txt`.
    Vendor,
    /// `go.sum` has no checksum of a module that packages come from, or another
    /// one than the module cache.
    GoSum,
    /// `exclude` / `retract` in go.mod (conservative).
    ExcludeOrRetract,
    /// Unsupported pattern (only `.` / `./...` / abs / main-module paths).
    UnsupportedPattern,
    /// Formerly used when `Config.tests` was unsupported; kept for ABI stability.
    Tests,
    /// Build flags other than `-tags=...`, `-mod=readonly` and a `-mod=vendor`
    /// that is the default.
    UnsupportedBuildFlags,
    /// A required module is not extracted under GOMODCACHE (never download).
    ModuleNotInCache,
    /// Package imports `"C"` / has cgo files (reserved; C-3e delegates per-package).
    HasCgo,
    /// Import path could not be resolved.
    UnresolvedImport,
    /// Compiler export data was requested. The native lister reads the module
    /// graph off disk and never builds anything, so only `go list -export` can
    /// answer; nothing here can synthesize a `.a` path.
    ExportData,
    /// The import graph has a cycle. `go list` reports it as the package's
    /// `Error` (`import cycle not allowed`, with an `ImportStack` whose shape
    /// depends on `cmd/go`'s load order), so it is left to `go list`.
    ImportCycle,
    /// A `package main` for a target that must link externally (android,
    /// ios/arm64, …) while cgo is off. `go list -e` makes `LinkerDeps`'
    /// error the package's `Error` and lists no Deps for it.
    ExternalLinkWithoutCgo,
    /// A `godebug` line of `go.mod` / `go.work` that `cmd/go` would refuse
    /// (`modload.CheckGodebug`, or `x/mod`'s `usage: godebug key=value`).
    /// That fails the whole `go list`, so golangci-lint's run ends in
    /// `Running error` — the message is `go list`'s stderr, left to it.
    InvalidGodebug,
    /// A directory named by a pattern (not reached by a `...` walk) has no
    /// buildable Go file. `go list -e` still lists it, with the package's
    /// `Error` saying `no Go files in <dir>` or `build constraints exclude
    /// all Go files in <dir>` — what golangci-lint ends the run on (exit 5)
    /// or logs (exit 7) — so it is left to `go list`.
    NoGoFilesInNamedDir,
    /// A directory `go/build` finds an error in: `found packages a (x.go) and
    /// b (y.go) in <dir>`, or a file whose package clause or imports do not
    /// parse. `go list -e` lists it with that as its `Error`, and golangci-lint
    /// reports it (`typecheck`).
    PackageError,
    /// A setting of the `go` command (`GOFLAGS`, `GOWORK`, …) that changes
    /// what it lists, or makes it refuse to.
    Environment,
    /// The module asks for a toolchain that is neither the one at GOROOT nor
    /// in the module cache, or `GOTOOLCHAIN` names none.
    Toolchain,
    /// Filesystem / parse error while listing.
    Io,
}
