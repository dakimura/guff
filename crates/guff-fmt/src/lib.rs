//! Go source formatters for `guff fmt` (golangci-lint `pkg/goformatters` equivalent).
//!
//! Implemented: **gofmt** / **gofumpt** / **goimports** / **gci** / **golines** /
//! **swaggo**. Native ports under [`native`] (PERF_TASKS Task 1).

mod context;
mod fmt_cache;
mod gci;
mod generated;
mod gofmt;
mod gofumpt;
pub mod godiff;
mod goimports;
mod golines;
mod meta;
mod highlight;
pub mod native;
mod runner;
mod swaggo;
mod timing;

pub use context::Basis;
pub use fmt_cache::{
    content_hash, fingerprint_parts, format_cache_dir_from_env, CachedCheck, FormatCheckCache,
    FormatRecord, FMT_CHECK_SCHEMA,
};
pub use gci::{Gci, GciOptions};
pub use generated::{is_generated, GeneratedMode};
pub use gofmt::{Gofmt, GofmtOptions, RewriteRule};
pub use gofumpt::{Gofumpt, GofumptOptions};
pub use goimports::{Goimports, GoimportsOptions};
pub use golines::{Golines, GolinesOptions};
pub use meta::{is_formatter, MetaFormatter, KNOWN_FORMATTERS};
pub use native::{NativeKind, NativeOptions, SharedSkipObject};
pub use runner::{
    check_files_multi, check_files_multi_each, clean_args, AttributedFinding, FilesCheck, FormatError,
    FormatFinding, PathExclusion, Runner, RunnerOptions, RunStats,
};
pub use swaggo::Swaggo;
pub use timing::report as format_stage_report;

/// A source formatter: rewrite Go source bytes.
pub trait Formatter: Send + Sync {
    fn name(&self) -> &str;
    fn format(&self, filename: &str, src: &[u8]) -> Result<Vec<u8>, FormatError>;

    /// Why `formatted`, upstream's answer for `src`, must not be written to the
    /// file. It is still what is reported. Default: it may be.
    fn refuses(&self, _filename: &str, _src: &[u8], _formatted: &[u8]) -> Option<String> {
        None
    }

    /// Stable fingerprint of options that affect formatting output.
    /// Used as part of the format-check cache key, so a formatter whose
    /// [`format`](Self::format) reads anything but `src` has to cover that here
    /// or report it as the [`Basis`] of its answer. Default: empty.
    fn options_fingerprint(&self) -> String {
        String::new()
    }

    /// Identifies what else a [`Basis::Module`] answer depends on and is not a
    /// file of the module: an external tool, the environment.
    fn outside(&self) -> String {
        String::new()
    }

    /// The 1-based lines at which `golangci-lint run` reports that `src` should
    /// have been `formatted`; none if it does not.
    fn changed_lines(&self, src: &[u8], formatted: &[u8]) -> Vec<i64> {
        if formatted == src {
            Vec::new()
        } else {
            runner::first_changed_lines(src, formatted)
        }
    }

    /// Batch pre-filter for check mode: given real file paths, return the subset
    /// whose formatting differs (equivalent to `format(read(f)) != read(f)` for
    /// each `f`) using a single tool invocation per chunk — most formatter
    /// binaries expose a "list files that need formatting" mode (`gofmt -l`,
    /// `gci list`, …). The returned paths are the tool's own echoed forms (which
    /// may be path-cleaned, e.g. a leading `./` stripped); the caller maps them
    /// back to the original file paths.
    ///
    /// Returns `None` when this formatter has no batch mode, the batch spawn
    /// failed / a chunk exited non-zero (e.g. a parse error), or the configured
    /// options require per-file post-processing a list mode can't capture. The
    /// caller then falls back to per-file [`format`](Self::format) checks with
    /// identical behavior.
    fn list_unformatted(&self, _files: &[&std::path::Path]) -> Option<Vec<std::path::PathBuf>> {
        None
    }

    /// [`format`](Self::format) for check mode, or `None` to put the file off:
    /// the answer needs an external tool, and one invocation over every such
    /// file is cheaper than one each. The caller collects the files it got
    /// `None` for and passes them to [`format_deferred`](Self::format_deferred).
    /// An answer comes with its [`Basis`]; that of a file put off is the module.
    fn format_or_defer(
        &self,
        filename: &str,
        src: &[u8],
    ) -> Result<Option<(Vec<u8>, Basis)>, FormatError> {
        self.format(filename, src).map(|out| Some((out, Basis::Source)))
    }

    /// Whether an answer equal to the source means that plain gofmt leaves the
    /// source alone too. `gofmt -s` qualifies: had it simplified anything, its
    /// answer would parse to another tree than the source.
    fn vouches_for_gofmt(&self) -> bool {
        false
    }

    /// [`format_or_defer`](Self::format_or_defer) for a `src` that is known to
    /// be what gofmt prints for it. The answer must be the same; a formatter
    /// that ends in gofmt can leave that step out when it has changed nothing.
    fn format_gofmted_or_defer(
        &self,
        filename: &str,
        src: &[u8],
    ) -> Result<Option<(Vec<u8>, Basis)>, FormatError> {
        self.format_or_defer(filename, src)
    }

    /// Formats the `(filename, src)` pairs [`format_or_defer`] put off, in
    /// order, each with the result [`format`](Self::format) would give.
    ///
    /// [`format_or_defer`]: Self::format_or_defer
    fn format_deferred(&self, files: &[(&str, &[u8])]) -> Vec<Result<Vec<u8>, FormatError>> {
        use rayon::prelude::*;
        files.par_iter().map(|(name, src)| self.format(name, src)).collect()
    }

    /// Native options for B-10 shared skip-object parse, when this formatter
    /// participates as gci, gofumpt or goimports. Default: not participating.
    fn native_shared_skip_object(
        &self,
        _filename: &str,
    ) -> Option<native::SharedSkipObject> {
        None
    }
}
