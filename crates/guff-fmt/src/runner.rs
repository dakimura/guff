//! File-tree walker that applies a [`MetaFormatter`] (golangci `pkg/goformat`).

use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use rayon::prelude::*;

use crate::context::{Basis, Contexts};
use crate::fmt_cache::FormatRecord;
use crate::generated::{is_generated, GeneratedMode};
use crate::meta::{Formatted, MetaFormatter};
use crate::native::goimports::SiblingMemo;
use crate::Formatter;

/// Errors from formatting / walking.
#[derive(Debug)]
pub enum FormatError {
    Io {
        formatter: String,
        path: String,
        source: io::Error,
    },
    Message {
        formatter: String,
        path: String,
        message: String,
    },
    InvalidFormatter(String),
    /// Formatter name is known but not yet implemented in guff.
    Deferred(String),
    Walk(io::Error),
}

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io {
                formatter,
                path,
                source,
            } => write!(f, "{formatter}: {path}: {source}"),
            Self::Message {
                formatter,
                path,
                message,
            } => write!(f, "{formatter}: {path}: {message}"),
            Self::InvalidFormatter(name) => write!(f, "invalid formatter {name:?}"),
            Self::Deferred(name) => {
                write!(
                    f,
                    "formatter {name:?} is not implemented yet (DEFERRED → R15)"
                )
            }
            Self::Walk(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for FormatError {}

/// `formatters.exclusions.paths`, compiled: whether a file is not formatted.
///
/// A function rather than a list of patterns because what they are matched
/// against — the path relative to `run.relative-path-mode`'s directory — is
/// the business of the caller, which has the same rule for the linters.
#[derive(Clone)]
pub struct PathExclusion(Arc<dyn Fn(&Path) -> bool + Send + Sync>);

impl PathExclusion {
    pub fn new(excludes: impl Fn(&Path) -> bool + Send + Sync + 'static) -> Self {
        Self(Arc::new(excludes))
    }

    fn excludes(&self, path: &Path) -> bool {
        (self.0)(path)
    }
}

impl std::fmt::Debug for PathExclusion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PathExclusion(..)")
    }
}

/// Options for [`Runner`].
#[derive(Debug, Clone)]
pub struct RunnerOptions {
    /// Print unified diffs instead of rewriting files.
    pub diff: bool,
    /// Read one file from stdin; write formatted result to stdout.
    pub stdin: bool,
    /// Files left alone. Stdin is never one of them.
    pub exclude: Option<PathExclusion>,
    /// `formatters.exclusions.generated` (`lax` default, matching golangci fmt).
    pub generated: GeneratedMode,
    /// Colorize `--diff` output with ANSI codes (default: off).
    pub color: bool,
    /// Persistent format-check cache of [`check_files_multi`]. `None` → every
    /// file is formatted.
    pub format_cache: Option<crate::FormatCheckCache>,
    /// Include `*_test.go` (golangci `run.tests`; default **true**).
    ///
    /// When false, test files are skipped during `guff run` format diagnostics
    /// (matching `golangci-lint run` with `run.tests: false`).
    pub include_tests: bool,
    /// Extra build tags from `run.build-tags` (merged into [`guff_build::Context`]).
    pub build_tags: Vec<String>,
    /// When true, skip files whose `//go:build` lines are not satisfied
    /// (golangci `run` format analyzers via package loader). `guff fmt` keeps
    /// this false so inactive-tag files are still rewritten.
    pub filter_build_constraints: bool,
    /// Handed the bytes of every file [`check_files_multi`] read, once the
    /// check is done with them. `guff run` passes them on to the package
    /// load's source stash, so the issue cache does not read the root files
    /// a second time to key them (PERF V9-83).
    pub on_read: Option<fn(PathBuf, Vec<u8>)>,
}

impl Default for RunnerOptions {
    fn default() -> Self {
        Self {
            diff: false,
            stdin: false,
            exclude: None,
            generated: GeneratedMode::default(),
            color: false,
            format_cache: None,
            include_tests: true,
            build_tags: Vec::new(),
            filter_build_constraints: false,
            on_read: None,
        }
    }
}

impl RunnerOptions {
    fn excludes(&self, path: &Path) -> bool {
        self.exclude.as_ref().is_some_and(|e| e.excludes(path))
    }

    /// Build context used to filter format-eligible files.
    fn build_context(&self) -> guff_build::Context {
        guff_build::DEFAULT.clone().with_build_tags(self.build_tags.iter())
    }
}

/// A single formatting difference found by [`Runner::check`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatFinding {
    /// File that is not properly formatted.
    pub file: String,
    /// 1-based line number of the change (start of the first differing hunk).
    pub line: i64,
}

/// [`FormatFinding`] tagged with the formatter that produced it (B-10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttributedFinding {
    pub formatter: String,
    pub file: String,
    pub line: i64,
}

/// Summary of a format run.
#[derive(Debug, Clone, Default)]
pub struct RunStats {
    pub rewritten: usize,
    pub unchanged: usize,
    pub skipped: usize,
    /// Non-zero when `--diff` found differences (golangci exit 1).
    pub exit_code: i32,
}

/// Applies a meta-formatter across paths.
pub struct Runner {
    meta: MetaFormatter,
    opts: RunnerOptions,
    siblings: Arc<SiblingMemo>,
}

impl Runner {
    pub fn new(meta: MetaFormatter, opts: RunnerOptions) -> Self {
        Self { meta, opts, siblings: Default::default() }
    }

    pub fn run(&self, paths: &[PathBuf], stdout: &mut dyn Write) -> Result<RunStats, FormatError> {
        let mut stats = RunStats::default();
        crate::native::goimports::forget();
        self.siblings.clear();

        if self.opts.stdin {
            let mut input = Vec::new();
            io::stdin()
                .read_to_end(&mut input)
                .map_err(FormatError::Walk)?;
            // `formatters.exclusions.generated` applies on stdin too. Upstream
            // (`goformat.Runner.formatStdIn`) writes the input straight back on
            // a match, with the comment "the input should be written to the
            // stdout to avoid emptied the file" — a formatted generated file is
            // still the wrong answer, and here it is the *only* answer the
            // caller gets. Both file paths below already skip these; this one
            // did not, so `guff fmt --stdin` reformatted files
            // `guff fmt <dir>` correctly left alone.
            if is_generated(&input, self.opts.generated) {
                stdout.write_all(&input).map_err(FormatError::Walk)?;
                return Ok(stats);
            }
            let (output, _) = self.meta.format_to_write("<standard input>", &input)?;
            stdout.write_all(&output).map_err(FormatError::Walk)?;
            return Ok(stats);
        }

        let roots: Vec<PathBuf> = if paths.is_empty() {
            vec![PathBuf::from(".")]
        } else {
            paths.to_vec()
        };

        // A walk that fails has the files before that point formatted.
        let mut files = Vec::new();
        let walked = roots.iter().try_for_each(|root| walk(root, &mut files));
        self.process_all(&files, stdout, &mut stats)?;
        walked?;

        Ok(stats)
    }

    /// Report files that are not properly formatted, without rewriting anything.
    ///
    /// Used by `guff run` to surface formatter diagnostics. Honors the same
    /// generated-file and path exclusions as [`run`](Self::run).
    ///
    /// Each file is formatted independently (gofumpt/goimports/… spawn a
    /// subprocess per file), so the per-file checks run in parallel across the
    /// rayon pool — on large trees this dominated wall time when serial. Paths
    /// are gathered first, then checked concurrently and the findings sorted by
    /// `(file, line)` for a deterministic result regardless of scheduling.
    pub fn check(&self, paths: &[PathBuf]) -> Result<Vec<FormatFinding>, FormatError> {
        self.check_files(&Self::collect_paths(paths)?)
    }

    /// Collect `.go` files under `paths` (same discovery as [`Self::check`]).
    /// Shared by `guff run` format checks so multiple formatters share one walk.
    pub fn collect_paths(paths: &[PathBuf]) -> Result<Vec<PathBuf>, FormatError> {
        let roots: Vec<PathBuf> = if paths.is_empty() {
            vec![PathBuf::from(".")]
        } else {
            paths.to_vec()
        };
        let mut files = Vec::new();
        for root in &roots {
            collect_go_files(root, true, &mut files)?;
        }
        Ok(files)
    }

    /// The `.go` files `go list` may load for a package pattern: those under
    /// `root` (`root/...`), or with `recursive` unset those directly in it.
    /// A guess made before the packages are known; see `guff run`.
    pub fn collect_package_files(root: &Path, recursive: bool) -> Result<Vec<PathBuf>, FormatError> {
        let mut files = Vec::new();
        collect_go_files(root, recursive, &mut files)?;
        Ok(files)
    }

    /// Like [`Self::check`], but with a pre-collected file list (skips the walk).
    pub fn check_files(&self, files: &[PathBuf]) -> Result<Vec<FormatFinding>, FormatError> {
        crate::native::goimports::forget();
        self.siblings.clear();
        // Subprocess fast path: when a single formatter exposes batch "list
        // unformatted" (`gofmt -l`, `gci list`, …), one invocation flags the
        // (usually small) subset whose formatting differs, and we run the
        // per-file diff only on those. Native formatters return `None` here so
        // we format each file once in `check_file` (a list pre-pass would
        // re-format every flagged file). Generated / excluded filtering stays
        // inside `check_file`.
        let targets: Vec<PathBuf> = match self.meta.batch_list_unformatted(files) {
            Some(flagged) => map_flagged(files, &flagged).unwrap_or_else(|| files.to_vec()),
            None => files.to_vec(),
        };

        let mut findings: Vec<FormatFinding> = targets
            .par_iter()
            .map(|path| self.check_file(path))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect();
        findings.sort_by(|a, b| a.file.cmp(&b.file).then(a.line.cmp(&b.line)));
        Ok(findings)
    }

    fn check_file(&self, path: &Path) -> Result<Vec<FormatFinding>, FormatError> {
        let path_str = path.to_string_lossy();
        if self.opts.excludes(path) {
            return Ok(Vec::new());
        }
        if !self.opts.include_tests && is_test_go_path(path) {
            return Ok(Vec::new());
        }
        let input = fs::read(path).map_err(|e| FormatError::Io {
            formatter: "guff-fmt".into(),
            path: path_str.to_string(),
            source: e,
        })?;
        if is_generated(&input, self.opts.generated) {
            return Ok(Vec::new());
        }
        if !self.file_matches_build(path, &input) {
            return Ok(Vec::new());
        }
        let output = self.siblings.with(|| self.meta.format(&path_str, &input))?;
        if output == input {
            return Ok(Vec::new());
        }
        Ok(first_changed_lines(&input, &output)
            .into_iter()
            .map(|line| FormatFinding {
                file: path_str.to_string(),
                line,
            })
            .collect())
    }

    /// Formats `files` with the result of doing so one after another, as
    /// upstream does: the output, the warnings and the writes are in that
    /// order, and end at the first file that fails.
    ///
    /// The formatting itself is done in parallel, ahead of its turn. When
    /// nothing is written that is all there is to it. A write can change what
    /// a later file is formatted to: the file itself, if that is another name
    /// for the one written, or what goimports reads of the files around it.
    /// Such a file is formatted again when its turn comes.
    fn process_all(
        &self,
        files: &[PathBuf],
        stdout: &mut dyn Write,
        stats: &mut RunStats,
    ) -> Result<(), FormatError> {
        // Bounds what is held back in memory, and the work in vain when a file
        // fails.
        const BATCH: usize = 1024;

        // The external gci is given a copy of the file, next to it, where an
        // external goimports would come across it.
        let tools = std::env::var_os("GUFF_NATIVE_FMT").is_some_and(|v| v == "0");
        let threads = if tools { 1 } else { std::thread::available_parallelism().map_or(1, usize::from) };
        let threads = threads.min(files.len());
        let pool = (threads > 1)
            .then(|| {
                rayon::ThreadPoolBuilder::new()
                    .num_threads(threads)
                    // The parser and the printer recurse. Running out of stack
                    // ends the process, and with it what other files were
                    // about to be given, so this is more than a main thread
                    // has; only what is used of it takes memory.
                    .stack_size(64 * 1024 * 1024)
                    .thread_name(|i| format!("guff-fmt-{i}"))
                    .build()
                    .ok()
            })
            .flatten();
        let Some(pool) = pool else {
            return files.iter().try_for_each(|path| self.finish(path, self.prepare(path)?, stdout, stats));
        };
        for batch in files.chunks(BATCH) {
            let ahead: Vec<Option<Result<Prepared, FormatError>>> =
                pool.install(|| batch.par_iter().map(|path| self.prepare_ahead(path)).collect());
            let mut written = false;
            for (path, ahead) in batch.iter().zip(ahead) {
                let prepared = match ahead {
                    Some(Ok(p)) if !written || p.stands(path) => p,
                    Some(Err(e)) if !written => return Err(e),
                    _ => self.prepare(path)?,
                };
                written |= matches!(prepared.result, FileResult::Rewritten(_)) && !self.opts.diff;
                self.finish(path, prepared, stdout, stats)?;
            }
        }
        Ok(())
    }

    /// Everything about a file but its effects.
    fn prepare(&self, path: &Path) -> Result<Prepared, FormatError> {
        let prepared = self.prepare_with(path, |name, input| {
            Some(self.meta.format_now(name, input, !self.opts.diff))
        })?;
        Ok(prepared.expect("nothing is put off"))
    }

    /// [`prepare`](Self::prepare) before the turn of the file. `None` if that
    /// is better left until then: each external goimports scans the module
    /// cache, which is a lot to do in vain.
    fn prepare_ahead(&self, path: &Path) -> Option<Result<Prepared, FormatError>> {
        if self.opts.diff {
            return Some(self.prepare(path));
        }
        self.prepare_with(path, |name, input| self.meta.format_or_defer(name, input, true))
            .transpose()
    }

    fn prepare_with(
        &self,
        path: &Path,
        format: impl FnOnce(&str, &[u8]) -> Option<Formatted>,
    ) -> Result<Option<Prepared>, FormatError> {
        let path_str = path.to_string_lossy();
        if self.opts.excludes(path) || (!self.opts.include_tests && is_test_go_path(path)) {
            return Ok(Some(Prepared::skipped(None)));
        }

        let input = fs::read(path).map_err(|e| FormatError::Io {
            formatter: "guff-fmt".into(),
            path: path_str.to_string(),
            source: e,
        })?;

        // Skip generated files (`formatters.exclusions.generated`).
        if is_generated(&input, self.opts.generated) || !self.file_matches_build(path, &input) {
            return Ok(Some(Prepared::skipped(Some(input))));
        }

        let Some(formatted) = self.siblings.with(|| format(&path_str, &input)) else {
            return Ok(None);
        };
        let Formatted { out, warnings, basis, .. } = formatted;
        let result = if out == input {
            FileResult::Unchanged
        } else if self.opts.diff {
            // `goformat.Runner.process`: `rpdiff.Diff(name+".orig", input,
            // name, output)` with `name = filepath.ToSlash(path)`.
            let display = path_str.replace('\\', "/");
            let patch = crate::godiff::diff(&format!("{display}.orig"), &input, &display, &out);
            FileResult::Rewritten(if self.opts.color {
                crate::highlight::diff(&patch).into_bytes()
            } else {
                // The bytes as they are: a file need not be UTF-8.
                patch
            })
        } else {
            FileResult::Rewritten(out)
        };
        // With `--diff` nothing is written, and so nothing compared with it.
        let input = (!self.opts.diff).then_some(input);
        Ok(Some(Prepared { input, warnings, basis, result }))
    }

    /// Carries out what was [`prepare`](Self::prepare)d.
    fn finish(
        &self,
        path: &Path,
        prepared: Prepared,
        stdout: &mut dyn Write,
        stats: &mut RunStats,
    ) -> Result<(), FormatError> {
        for warning in &prepared.warnings {
            eprintln!("{warning}");
        }
        match prepared.result {
            FileResult::Skipped => stats.skipped += 1,
            FileResult::Unchanged => stats.unchanged += 1,
            FileResult::Rewritten(patch) if self.opts.diff => {
                stdout.write_all(&patch).map_err(FormatError::Walk)?;
                stats.exit_code = 1;
                stats.rewritten += 1;
            }
            FileResult::Rewritten(output) => {
                let written = fs::write(path, &output);
                self.siblings.clear();
                crate::native::goimports::forget_names();
                written.map_err(|e| FormatError::Io {
                    formatter: "guff-fmt".into(),
                    path: path.to_string_lossy().to_string(),
                    source: e,
                })?;
                stats.rewritten += 1;
            }
        }
        Ok(())
    }

    /// Whether `path`/`src` satisfies `run.build-tags` (and GOOS/GOARCH).
    fn file_matches_build(&self, path: &Path, src: &[u8]) -> bool {
        if !self.opts.filter_build_constraints {
            return true;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file.go");
        match self.opts.build_context().match_file(name, src) {
            Ok(ok) => ok,
            // Malformed build lines: still format (golangci loads what it can).
            Err(_) => true,
        }
    }
}

/// `goformat.Runner.walk`: `filepath.Walk` with `skipDir` and
/// `isGoFile`, nothing else.
///
/// The order and the spelling of each path are both observable — they are
/// the order of the `--diff` patches and the names in their headers — so
/// this follows `filepath.Walk` exactly: `Lstat` (symlinks are not
/// followed), entries in lexical order, and children named by
/// `filepath.Join`, which is how `.` yields `a.go` and not `./a.go`.
///
/// It does not stop at a nested module. `guff run` does
/// ([`collect_go_files`]), because there golangci-lint's formatters see
/// only what `go list ./...` loaded; `golangci-lint fmt` walks the tree
/// and formats `nested/n.go` too.
fn walk(root: &Path, files: &mut Vec<PathBuf>) -> Result<(), FormatError> {
    let meta = fs::symlink_metadata(root).map_err(FormatError::Walk)?;
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| root.to_string_lossy().into_owned());
    if meta.is_dir() {
        if skip_dir(&name) {
            return Ok(());
        }
        let mut names: Vec<String> = fs::read_dir(root)
            .map_err(FormatError::Walk)?
            .map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned()))
            .collect::<Result<_, _>>()
            .map_err(FormatError::Walk)?;
        names.sort();
        for child in names {
            walk(&go_join(root, &child), files)?;
        }
        return Ok(());
    }
    // isGoFile
    if !name.starts_with('.') && name.ends_with(".go") {
        files.push(root.to_path_buf());
    }
    Ok(())
}

/// A file that is formatted but not written or printed yet.
struct Prepared {
    /// What was read of it; `None` if nothing was, and with `--diff`.
    input: Option<Vec<u8>>,
    warnings: Vec<String>,
    basis: Basis,
    result: FileResult,
}

enum FileResult {
    Skipped,
    Unchanged,
    /// The new content, or with `--diff` the patch.
    Rewritten(Vec<u8>),
}

impl Prepared {
    fn skipped(input: Option<Vec<u8>>) -> Self {
        Self { input, warnings: Vec::new(), basis: Basis::Source, result: FileResult::Skipped }
    }

    /// Whether this still is the answer for `path` after other files have been
    /// written.
    fn stands(&self, path: &Path) -> bool {
        self.basis == Basis::Source
            && self.input.as_ref().is_none_or(|input| fs::read(path).is_ok_and(|now| now == *input))
    }
}

/// Check-mode multi-formatter pass (B-10): one `fs::read` per file, then each
/// formatter's `format` independently. Findings are grouped by formatter in
/// `formatters` order (same attribution as the old per-formatter `check_files`
/// loop). Does not touch `--fix` chaining.
///
/// When `opts.format_cache` is set, content is hashed once per file, and one
/// record answers for all formatters (PERF V9-67): a warm run opens one cache
/// file per source file, or none (V9-86). Changing one formatter's settings
/// re-checks the others once.
pub fn check_files_multi(
    formatters: &[Box<dyn Formatter>],
    files: &[PathBuf],
    opts: &RunnerOptions,
) -> Result<Vec<AttributedFinding>, FormatError> {
    let mut checked = check_files_multi_each(formatters, files, opts);
    if checked.errors.is_empty() {
        Ok(checked.findings)
    } else {
        Err(checked.errors.swap_remove(0).1)
    }
}

/// What [`check_files_multi_each`] found out about its files.
#[derive(Debug, Default)]
pub struct FilesCheck {
    /// As [`check_files_multi`] returns them, without the files in `errors`.
    pub findings: Vec<AttributedFinding>,
    /// The files that could not be read or formatted, in the order given.
    pub errors: Vec<(PathBuf, FormatError)>,
    /// The files left alone because of their build constraints
    /// ([`RunnerOptions::filter_build_constraints`]).
    pub constrained: Vec<PathBuf>,
}

/// [`check_files_multi`] for a caller that does not know yet which of the
/// files matter: one that fails leaves the others' results alone.
pub fn check_files_multi_each(
    formatters: &[Box<dyn Formatter>],
    files: &[PathBuf],
    opts: &RunnerOptions,
) -> FilesCheck {
    let mut out = FilesCheck::default();
    if formatters.is_empty() {
        return out;
    }
    crate::native::goimports::forget();

    let fingerprints: Vec<(&str, String)> = formatters
        .iter()
        .map(|f| (f.name(), f.options_fingerprint()))
        .collect();
    let cache = opts.format_cache.as_ref().map(|cache| Cache {
        records: cache,
        pack: cache.pack(&fingerprints),
        fingerprints: &fingerprints,
    });

    let siblings = Arc::new(SiblingMemo::default());
    let checked: Vec<Checked> = files
        .par_iter()
        .map(|path| siblings.with(|| check_file_multi(path, formatters, opts, cache.as_ref())))
        .collect();
    out.constrained = files
        .iter()
        .zip(&checked)
        .filter(|(_, c)| matches!(c.result, Ok(FileCheck::Constrained)))
        .map(|(path, _)| path.clone())
        .collect();
    let per_file = finish_pending(files, checked, formatters, cache.as_ref(), &siblings);
    if let Some(cache) = cache {
        cache.pack.finish();
    }

    // Preserve legacy issue order: all findings for formatter[0] (sorted by
    // file, line), then formatter[1], …
    let mut by_fmt: Vec<Vec<AttributedFinding>> =
        (0..formatters.len()).map(|_| Vec::new()).collect();
    for (path, res) in files.iter().zip(per_file) {
        let res = match res {
            Ok(res) => res,
            Err(e) => {
                out.errors.push((path.clone(), e));
                continue;
            }
        };
        let path_str = path.to_string_lossy().to_string();
        for (fmt_idx, lines) in res {
            let name = formatters[fmt_idx].name();
            // One finding per change of the diff, as golangci-lint's formatter
            // analyzers report (`ExtractDiagnosticFromPatch`). Its "once per
            // file" is a processor, `MaxPerFileFromLinter`, which only runs
            // after nolint, the exclusions, the diff filter and `uniq-by-line`
            // have seen them all: see `IssueFilter::apply_with_fixer` in guff-lint.
            by_fmt[fmt_idx].extend(lines.into_iter().map(|line| AttributedFinding {
                formatter: name.to_string(),
                file: path_str.clone(),
                line,
            }));
        }
    }
    for mut group in by_fmt {
        group.sort_by(|a, b| a.file.cmp(&b.file).then(a.line.cmp(&b.line)));
        out.findings.append(&mut group);
    }
    out
}

/// One file's result per formatter; `None` where the formatter put the file
/// off ([`Formatter::format_or_defer`]).
type PartialLines = Vec<(usize, Option<Vec<i64>>)>;

/// What [`check_file_multi`] found out about one file.
struct Checked {
    /// The hash of its content, when that was needed.
    hash: Option<String>,
    result: Result<FileCheck, FormatError>,
}

enum FileCheck {
    Done(Vec<(usize, Vec<i64>)>),
    /// Not checked: its build constraints exclude it.
    Constrained,
    /// For [`finish_pending`] to complete.
    Pending(Pending),
}

/// A file whose answer takes, or whose cache key covers, more than the file.
enum Pending {
    /// The cache holds no more than [`FormatRecord::More`] for the source.
    Lookup,
    /// Formatted, but some formatter may have put the file off. Nothing is
    /// cached for the file yet.
    ///
    /// [`FormatRecord::More`]: crate::FormatRecord::More
    Formatted { src: Vec<u8>, lines: PartialLines, basis: Basis },
}

/// The format-check cache as one call of [`check_files_multi_each`] uses it.
struct Cache<'a> {
    records: &'a crate::FormatCheckCache,
    /// One read answers every file a previous run in this directory checked
    /// (PERF V9-86); `records` stay the fallback.
    pack: crate::fmt_cache::FormatCheckPack,
    fingerprints: &'a [(&'a str, String)],
}

impl Cache<'_> {
    fn get(&self, key: &str) -> Option<FormatRecord> {
        if let Some(record) = self.pack.get(key) {
            return Some(record);
        }
        let record = self.records.get(self.fingerprints, key)?;
        self.pack.add(key, record.clone());
        Some(record)
    }

    fn put(&self, key: &str, record: FormatRecord) {
        self.records.put(self.fingerprints, key, &record);
        self.pack.add(key, record);
    }

    /// Record `lines` for the file at `path`, whose content hash is `hash`,
    /// under the key that covers `basis`, and in each key before that one that
    /// it takes more.
    fn put_answer(
        &self,
        contexts: &Contexts,
        path: &Path,
        hash: &str,
        basis: Basis,
        lines: &[(usize, Vec<i64>)],
    ) {
        let answer = answer_record(lines);
        if basis == Basis::Source {
            return self.put(hash, answer);
        }
        self.put(hash, FormatRecord::More);
        let package_key = contexts.package_key(path, hash);
        if basis == Basis::Package {
            return self.put(&package_key, answer);
        }
        self.put(&package_key, FormatRecord::More);
        self.put(&contexts.module_key(path, hash), answer);
    }

    /// The answer for a file whose source does not decide it.
    fn get_in_context(
        &self,
        contexts: &Contexts,
        path: &Path,
        hash: &str,
    ) -> Option<Vec<(usize, Vec<i64>)>> {
        let record = match self.get(&contexts.package_key(path, hash))? {
            FormatRecord::More => self.get(&contexts.module_key(path, hash))?,
            done => done,
        };
        match record {
            FormatRecord::Done(vals) => Some(cached_answer(vals)),
            FormatRecord::More => None,
        }
    }
}

fn answer_record(lines: &[(usize, Vec<i64>)]) -> FormatRecord {
    debug_assert!(lines.iter().enumerate().all(|(k, (i, _))| k == *i));
    FormatRecord::Done(lines.iter().map(|(_, l)| cached_check(l)).collect())
}

fn cached_answer(vals: Vec<crate::CachedCheck>) -> Vec<(usize, Vec<i64>)> {
    vals.into_iter().map(cached_lines).enumerate().collect()
}

/// The lines of a [`PartialLines`] with nothing put off.
fn all_done(lines: PartialLines) -> Result<Vec<(usize, Vec<i64>)>, PartialLines> {
    if lines.iter().any(|(_, l)| l.is_none()) {
        return Err(lines);
    }
    Ok(lines.into_iter().map(|(i, l)| (i, l.unwrap_or_default())).collect())
}

fn cached_check(lines: &[i64]) -> crate::CachedCheck {
    if lines.is_empty() {
        crate::CachedCheck::Clean
    } else {
        crate::CachedCheck::Lines(lines.to_vec())
    }
}

fn cached_lines(check: crate::CachedCheck) -> Vec<i64> {
    match check {
        crate::CachedCheck::Clean => Vec::new(),
        crate::CachedCheck::Lines(lines) => lines,
    }
}

/// Completes the files that [`check_file_multi`] could not finish on their own
/// and records them in the cache.
///
/// They wait for the others because their keys are made of the hashes of the
/// files around them, which by then are known, and because one process of an
/// external tool can take all the files put off ([`Formatter::format_deferred`]).
fn finish_pending(
    files: &[PathBuf],
    checked: Vec<Checked>,
    formatters: &[Box<dyn Formatter>],
    cache: Option<&Cache>,
    siblings: &Arc<SiblingMemo>,
) -> Vec<Result<Vec<(usize, Vec<i64>)>, FormatError>> {
    let mut hashes: Vec<Option<String>> = Vec::with_capacity(checked.len());
    let mut out: Vec<Result<Vec<(usize, Vec<i64>)>, FormatError>> =
        Vec::with_capacity(checked.len());
    let mut pending: Vec<(usize, Pending)> = Vec::new();
    for (k, c) in checked.into_iter().enumerate() {
        hashes.push(c.hash);
        out.push(match c.result {
            Ok(FileCheck::Done(lines)) => Ok(lines),
            Ok(FileCheck::Constrained) => Ok(Vec::new()),
            Ok(FileCheck::Pending(p)) => {
                pending.push((k, p));
                Ok(Vec::new())
            }
            Err(e) => Err(e),
        });
    }
    if pending.is_empty() {
        return out;
    }

    let contexts = cache.map(|_| {
        let known = files
            .iter()
            .zip(&hashes)
            .filter_map(|(path, hash)| Some((path.clone(), hash.as_deref()?)))
            .collect();
        Contexts::new(known, || {
            let outside: Vec<String> = formatters.iter().map(|f| f.outside()).collect();
            outside.join("\0")
        })
    });

    let results: Vec<(usize, Result<Answer, FormatError>)> = pending
        .into_par_iter()
        .map(|(k, p)| {
            let hash = hashes[k].as_deref();
            (k, siblings.with(|| complete(&files[k], hash, p, formatters, cache, contexts.as_ref())))
        })
        .collect();
    let mut formatted: Vec<Unrecorded> = Vec::new();
    for (k, res) in results {
        match res {
            Ok(Answer::Cached(lines)) => out[k] = Ok(lines),
            Ok(Answer::Formatted { src, lines, basis, hash_stands }) => {
                formatted.push(Unrecorded { index: k, src, lines, basis, hash_stands });
            }
            Err(e) => out[k] = Err(e),
        }
    }

    format_deferred(files, &mut formatted, formatters, &mut out);

    let answers: Vec<(usize, Vec<(usize, Vec<i64>)>)> = formatted
        .into_par_iter()
        .filter_map(|f| {
            // One that is not done has its error in `out`.
            let lines = all_done(f.lines).ok()?;
            if let (Some(cache), Some(contexts), Some(hash), true) =
                (cache, &contexts, &hashes[f.index], f.hash_stands)
            {
                cache.put_answer(contexts, &files[f.index], hash, f.basis, &lines);
            }
            Some((f.index, lines))
        })
        .collect();
    for (k, lines) in answers {
        out[k] = Ok(lines);
    }
    out
}

enum Answer {
    Cached(Vec<(usize, Vec<i64>)>),
    Formatted {
        src: Vec<u8>,
        lines: PartialLines,
        basis: Basis,
        /// The file still is what its hash was made from.
        hash_stands: bool,
    },
}

struct Unrecorded {
    index: usize,
    src: Vec<u8>,
    lines: PartialLines,
    basis: Basis,
    hash_stands: bool,
}

/// Looks a [`Pending::Lookup`] up under the keys that cover more than the
/// source, and formats the file when they do not have it either.
fn complete(
    path: &Path,
    hash: Option<&str>,
    pending: Pending,
    formatters: &[Box<dyn Formatter>],
    cache: Option<&Cache>,
    contexts: Option<&Contexts>,
) -> Result<Answer, FormatError> {
    use crate::timing::{self, Stage};

    if let Pending::Formatted { src, lines, basis } = pending {
        return Ok(Answer::Formatted { src, lines, basis, hash_stands: true });
    }
    let found = match (cache, contexts, hash) {
        (Some(cache), Some(contexts), Some(hash)) => cache.get_in_context(contexts, path, hash),
        _ => None,
    };
    timing::add_cache(found.is_some());
    if let Some(lines) = found {
        return Ok(Answer::Cached(lines));
    }
    let path_str = path.to_string_lossy();
    let src = timing::timed(Stage::Read, || fs::read(path)).map_err(|e| FormatError::Io {
        formatter: "guff-fmt".into(),
        path: path_str.to_string(),
        source: e,
    })?;
    let hash_stands = hash.is_some_and(|hash| crate::content_hash(&src) == hash);
    let (lines, basis) = format_src(&path_str, &src, formatters)?;
    Ok(Answer::Formatted { src, lines, basis, hash_stands })
}

/// Runs each formatter over all the files it put off.
fn format_deferred(
    files: &[PathBuf],
    formatted: &mut [Unrecorded],
    formatters: &[Box<dyn Formatter>],
    out: &mut [Result<Vec<(usize, Vec<i64>)>, FormatError>],
) {
    use crate::timing::{self, Stage};

    for (i, formatter) in formatters.iter().enumerate() {
        let mut todo: Vec<&mut Unrecorded> =
            formatted.iter_mut().filter(|f| f.lines[i].1.is_none()).collect();
        if todo.is_empty() {
            continue;
        }
        let names: Vec<String> =
            todo.iter().map(|f| files[f.index].to_string_lossy().into_owned()).collect();
        let input: Vec<(&str, &[u8])> =
            names.iter().zip(&todo).map(|(name, f)| (name.as_str(), f.src.as_slice())).collect();
        let results = timing::timed(Stage::Format, || formatter.format_deferred(&input));
        debug_assert_eq!(results.len(), todo.len());
        for (f, res) in todo.iter_mut().zip(results) {
            match res {
                Ok(new) => {
                    f.lines[i].1 =
                        Some(timing::timed(Stage::Diff, || formatter.changed_lines(&f.src, &new)));
                }
                Err(e) => {
                    // The first formatter's error stands, as it would have
                    // ended a one-go check of this file.
                    if out[f.index].is_ok() {
                        out[f.index] = Err(e);
                    }
                }
            }
        }
    }
}

fn check_file_multi(
    path: &Path,
    formatters: &[Box<dyn Formatter>],
    opts: &RunnerOptions,
    cache: Option<&Cache>,
) -> Checked {
    let mut hash = None;
    let result = check_file_alone(path, formatters, opts, cache, &mut hash);
    Checked { hash, result }
}

/// As far as [`check_file_multi`] gets with nothing but the file.
fn check_file_alone(
    path: &Path,
    formatters: &[Box<dyn Formatter>],
    opts: &RunnerOptions,
    cache: Option<&Cache>,
    hash: &mut Option<String>,
) -> Result<FileCheck, FormatError> {
    use crate::timing::{self, Stage};

    // One `Read` measurement covers the whole "can this file be skipped, and
    // what are its bytes" step: the three pre-filters read the same bytes the
    // formatters do, and splitting them would time three things nobody can act
    // on separately.
    //
    // `skipped` is the answer for a file that was read but is not checked
    // (generated, or excluded by its build constraints): its bytes still go
    // to `on_read`, since the package load may compile it all the same.
    let Some((path_str, src, skipped)) = timing::timed(Stage::Read, || -> Result<_, FormatError> {
        if opts.excludes(path) {
            return Ok(None);
        }
        if !opts.include_tests && is_test_go_path(path) {
            return Ok(None);
        }
        let path_str = path.to_string_lossy();
        let src = fs::read(path).map_err(|e| FormatError::Io {
            formatter: "guff-fmt".into(),
            path: path_str.to_string(),
            source: e,
        })?;
        timing::add_bytes(src.len() as u64);
        if is_generated(&src, opts.generated) {
            return Ok(Some((path_str, src, Some(FileCheck::Done(Vec::new())))));
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file.go");
        if opts.filter_build_constraints {
            match opts.build_context().match_file(name, &src) {
                Ok(false) => return Ok(Some((path_str, src, Some(FileCheck::Constrained)))),
                Ok(true) => {}
                // Malformed build lines: still format (golangci loads what it can).
                Err(_) => {}
            }
        }
        Ok(Some((path_str, src, None)))
    })?
    else {
        return Ok(FileCheck::Done(Vec::new()));
    };
    let out = match skipped {
        Some(skipped) => skipped,
        None => {
            *hash = cache.map(|_| crate::content_hash(&src));
            check_src_multi(&path_str, &src, formatters, cache.zip(hash.as_deref()))?
        }
    };
    if let Some(on_read) = opts.on_read {
        on_read(path.to_path_buf(), src);
    }
    Ok(out)
}

/// [`check_file_alone`] for a file that was read and is to be checked.
/// `cache` comes with the hash of `src`.
fn check_src_multi(
    path_str: &str,
    src: &[u8],
    formatters: &[Box<dyn Formatter>],
    cache: Option<(&Cache, &str)>,
) -> Result<FileCheck, FormatError> {
    match cache.and_then(|(cache, hash)| cache.get(hash)) {
        Some(FormatRecord::Done(vals)) => {
            crate::timing::add_cache(true);
            return Ok(FileCheck::Done(cached_answer(vals)));
        }
        Some(FormatRecord::More) => return Ok(FileCheck::Pending(Pending::Lookup)),
        None => crate::timing::add_cache(false),
    }
    let (lines, basis) = format_src(path_str, src, formatters)?;
    let lines = match all_done(lines) {
        Ok(lines) if cache.is_none() || basis == Basis::Source => {
            if let Some((cache, hash)) = cache {
                cache.put(hash, answer_record(&lines));
            }
            return Ok(FileCheck::Done(lines));
        }
        Ok(lines) => lines.into_iter().map(|(i, l)| (i, Some(l))).collect(),
        Err(lines) => lines,
    };
    Ok(FileCheck::Pending(Pending::Formatted { src: src.to_vec(), lines, basis }))
}

/// Runs the formatters over one source, each on its own. Returns the most that
/// any of the answers was made from.
fn format_src(
    path_str: &str,
    src: &[u8],
    formatters: &[Box<dyn Formatter>],
) -> Result<(PartialLines, Basis), FormatError> {
    use crate::timing::{self, Stage};

    // gofmt goes first when it is in the set. Most files are as it prints them,
    // and for those gci and goimports need not print the file again only to
    // find the same (PERF_TASKS_V9 §V9-153). An error waits for its turn: the
    // one of the first formatter of the list is the one to report.
    let mut gofmt = formatters.iter().position(|f| f.vouches_for_gofmt()).map(|i| {
        let out = timing::timed(Stage::Format, || formatters[i].format_or_defer(path_str, src));
        (i, out)
    });
    let gofmted = matches!(&gofmt, Some((_, Ok(Some((out, _))))) if out == src);

    // Prefer a shared skip-object parse when two or more of native gci,
    // gofumpt and goimports are in the set (B-10 parse share, V9-94). Other formatters still run on `src`. Its
    // stages time themselves from inside (`Stage::SharedParse` / `Gci` /
    // `Gofumpt`), so there is no wrapper timer here to nest with them.
    let shared = try_shared_gci_gofumpt(formatters, path_str, src, gofmted);

    let mut out = Vec::with_capacity(formatters.len());
    let mut all = Basis::Source;
    for (i, formatter) in formatters.iter().enumerate() {
        if let Some((lines, basis)) = shared.as_ref().and_then(|s| s[i].clone()) {
            out.push((i, Some(lines)));
            all = all.max(basis);
            continue;
        }
        let formatted = match gofmt.take_if(|(k, _)| *k == i) {
            Some((_, formatted)) => formatted,
            None => timing::timed(Stage::Format, || {
                if gofmted {
                    formatter.format_gofmted_or_defer(path_str, src)
                } else {
                    formatter.format_or_defer(path_str, src)
                }
            }),
        }?;
        let Some((formatted, basis)) = formatted else {
            out.push((i, None));
            all = Basis::Module;
            continue;
        };
        let lines = timing::timed(Stage::Diff, || formatter.changed_lines(src, &formatted));
        out.push((i, Some(lines)));
        all = all.max(basis);
    }
    Ok((out, all))
}

/// When two or more of native `gci`, `gofumpt` and `goimports` are present,
/// parse once and format all of them (B-10; goimports since PERF_TASKS_V9
/// §V9-94). Returns `Some(per_formatter)` where `per_formatter[i] =
/// Some(lines)` if that index was handled, `None` if the caller should format
/// it normally. `None` for the whole result means the shared path was not
/// applicable.
fn try_shared_gci_gofumpt(
    formatters: &[Box<dyn Formatter>],
    path_str: &str,
    src: &[u8],
    gofmted: bool,
) -> Option<Vec<Option<(Vec<i64>, Basis)>>> {
    use crate::native::SharedSkipObject;

    if std::env::var_os("GUFF_NATIVE_FMT").is_some_and(|v| v == "0") {
        return None;
    }
    // (index, options) per role.
    let (mut gci, mut gofumpt, mut goimports) = (None, None, None);
    for (i, f) in formatters.iter().enumerate() {
        match f.native_shared_skip_object(path_str) {
            Some(SharedSkipObject::Gci(o)) if gci.is_none() => gci = Some((i, o)),
            Some(SharedSkipObject::Gofumpt(o)) if gofumpt.is_none() => gofumpt = Some((i, o)),
            Some(SharedSkipObject::Goimports(o)) if goimports.is_none() => goimports = Some((i, o)),
            _ => {}
        }
    }
    let participants = [&gci, &gofumpt, &goimports].into_iter().flatten().count();
    if participants < 2 {
        return None;
    }
    for (_, o) in [&mut gci, &mut gofumpt, &mut goimports].into_iter().flatten() {
        o.gofmted = gofmted;
    }
    let out = crate::native::format_shared(
        src,
        path_str,
        gci.as_ref().map(|(_, o)| o),
        gofumpt.as_ref().map(|(_, o)| o),
        goimports.as_ref().map(|(_, o)| o),
    )?;
    let mut slots = vec![None; formatters.len()];
    let from_source = |bytes| (bytes, Basis::Source);
    for (role, answer) in [
        (&gci, out.gci.map(from_source)),
        (&gofumpt, out.gofumpt.map(from_source)),
        (&goimports, out.goimports),
    ] {
        let (Some((i, _)), Some((bytes, basis))) = (role, answer) else {
            continue;
        };
        let lines =
            if bytes.as_slice() == src { Vec::new() } else { first_changed_lines(src, &bytes) };
        slots[*i] = Some((lines, basis));
    }
    Some(slots)
}

/// Gather formatter-eligible `.go` files under `root` (only directly in it
/// unless `recursive`), applying the same directory skips as the in-place
/// [`walk`], and go's own: a name that starts with `_` is not
/// part of any package. Per-file exclusion / generated checks stay in
/// [`Runner::check_file`].
fn collect_go_files(root: &Path, recursive: bool, out: &mut Vec<PathBuf>) -> Result<(), FormatError> {
    let meta = fs::metadata(root).map_err(FormatError::Walk)?;
    if meta.is_file() {
        if is_go_path(root) {
            out.push(root.to_path_buf());
        }
        return Ok(());
    }
    let entries = fs::read_dir(root).map_err(FormatError::Walk)?;
    for entry in entries {
        let entry = entry.map_err(FormatError::Walk)?;
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let ft = entry.file_type().map_err(FormatError::Walk)?;
        if ft.is_dir() {
            if !recursive || skip_dir(&name) || name.starts_with('_') || is_nested_module(&path) {
                continue;
            }
            collect_go_files(&path, true, out)?;
        } else if ft.is_file() && is_go_path(&path) && !name.starts_with('_') {
            out.push(path);
        }
    }
    Ok(())
}

/// Run a formatter's batch "list unformatted files" mode over `files`,
/// returning the union of the paths it lists.
///
/// Files are split into roughly one chunk per rayon worker and the per-chunk
/// tool invocations run concurrently: some list tools (notably `goimports`) are
/// single-threaded internally, so fanning chunks across processes recovers the
/// cores (goimports over the prometheus tree: ~1.4s in one process → ~0.35s in
/// eight). Tools that already parallelize internally (`gofumpt`, `gci`) are
/// unaffected. The chunk size is also capped so a huge tree stays under ARG_MAX.
///
/// Returns `None` if any spawn fails or a chunk exits non-zero (e.g. a file
/// fails to parse) so the caller falls back to the per-file path, preserving
/// the per-file error behavior exactly. `configure` builds a fresh command with
/// the list subcommand/flags set; the file paths are appended per chunk.
pub(crate) fn batch_list(
    files: &[&Path],
    configure: impl Fn() -> Command + Sync,
) -> Option<Vec<PathBuf>> {
    if files.is_empty() {
        return Some(Vec::new());
    }
    let nthreads = rayon::current_num_threads().max(1);
    let chunk_size = files.len().div_ceil(nthreads).clamp(1, 400);
    let chunks: Vec<&[&Path]> = files.chunks(chunk_size).collect();
    let per: Option<Vec<Vec<PathBuf>>> = chunks
        .par_iter()
        .map(|chunk| run_list_chunk(chunk, &configure))
        .collect();
    per.map(|v| v.into_iter().flatten().collect())
}

/// One chunked invocation for [`batch_list`]. `None` = spawn failed or the tool
/// exited non-zero (caller falls back to per-file).
fn run_list_chunk(chunk: &[&Path], configure: &(impl Fn() -> Command + ?Sized)) -> Option<Vec<PathBuf>> {
    let mut cmd = configure();
    for f in chunk {
        cmd.arg(f);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let mut out = Vec::new();
    for line in output.stdout.split(|&b| b == b'\n') {
        let s = String::from_utf8_lossy(line);
        let t = s.trim();
        if !t.is_empty() {
            out.push(PathBuf::from(t));
        }
    }
    Some(out)
}

/// Normalize a path for matching a tool's (possibly path-cleaned) echoed output
/// against the original file list: forward slashes, drop a single leading `./`.
fn path_match_key(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    s.strip_prefix("./").unwrap_or(&s).to_string()
}

/// Map each tool-flagged path back to the matching original `PathBuf` so the
/// reported finding path stays byte-identical to the per-file path. Returns
/// `None` if any flagged path can't be matched (caller falls back to per-file).
fn map_flagged(files: &[PathBuf], flagged: &[PathBuf]) -> Option<Vec<PathBuf>> {
    let mut by_key: HashMap<String, &PathBuf> = HashMap::with_capacity(files.len());
    for f in files {
        by_key.insert(path_match_key(f), f);
    }
    let mut out = Vec::with_capacity(flagged.len());
    for f in flagged {
        out.push((*by_key.get(&path_match_key(f))?).clone());
    }
    Some(out)
}

fn skip_dir(name: &str) -> bool {
    matches!(name, "vendor" | "testdata" | "node_modules")
        || (name.starts_with('.') && name != ".")
}

/// A subdirectory that carries its own `go.mod` is a different module, and
/// `./...` does not reach into one.
///
/// The linters get this for free — they analyse what `go list` returned. The
/// formatters walk the tree themselves, so they got it wrong on their own:
/// argo-cd vendors `gitops-engine` as a nested module, and guff reported
/// `gitops-engine/pkg/diff/diff.go` unformatted where golangci-lint reports
/// nothing anywhere under it. The walk root itself is never tested, so running
/// inside the nested module still formats it.
fn is_nested_module(dir: &Path) -> bool {
    dir.join("go.mod").is_file()
}

fn is_go_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with(".go") && !n.starts_with('.'))
}

/// `filepath.Join(dir, name)` for a clean `dir` and a single-element `name`.
fn go_join(dir: &Path, name: &str) -> PathBuf {
    let d = dir.to_string_lossy();
    match d.as_ref() {
        "." => PathBuf::from(name),
        _ if d.ends_with('/') => PathBuf::from(format!("{d}{name}")),
        _ => PathBuf::from(format!("{d}/{name}")),
    }
}

/// `filepath.Clean` (Unix): the shortest lexically equivalent path.
pub fn go_clean(path: &str) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let rooted = path.starts_with('/');
    let mut out: Vec<&str> = Vec::new();
    for elem in path.split('/') {
        match elem {
            "" | "." => {}
            ".." => {
                if out.last().is_some_and(|&e| e != "..") {
                    out.pop();
                } else if !rooted {
                    out.push("..");
                }
            }
            e => out.push(e),
        }
    }
    let joined = out.join("/");
    match (rooted, joined.is_empty()) {
        (true, _) => format!("/{joined}"),
        (false, true) => ".".to_string(),
        (false, false) => joined,
    }
}

/// `golangci-lint fmt`'s `cleanArgs`: no arguments means `.`; otherwise every
/// `...` is deleted and the result cleaned, so `./...` is `.` and
/// `sub/...deep` is `sub/deep`.
pub fn clean_args(args: &[String]) -> Vec<PathBuf> {
    if args.is_empty() {
        return vec![PathBuf::from(".")];
    }
    args.iter()
        .map(|a| PathBuf::from(go_clean(&a.replace("...", ""))))
        .collect()
}

fn is_test_go_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with("_test.go"))
}

/// 1-based original-file line numbers where golangci-lint reports each change:
/// the `From` of every `Change` its formatter linters parse out of the
/// anchored diff ([`crate::godiff::changes`]).
///
/// This was a Myers diff (`similar`) with `hunkChangesParser`'s anchoring
/// rules applied to its change groups. The rules were right; the groups were
/// not always the same ones — a minimal-edit diff may pair a repeated line
/// (a blank, a `}`) that the anchored diff leaves alone.
pub(crate) fn first_changed_lines(old: &[u8], new: &[u8]) -> Vec<i64> {
    crate::godiff::changes(old, new).into_iter().map(|c| c.from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gofmt::GofmtOptions;
    use crate::gofumpt::GofumptOptions;
    use crate::meta::MetaFormatter;
    use std::io::Cursor;
    use std::process::Command;

    /// The shared parse (B-10, V9-94) answers every participant exactly as
    /// that formatter does on its own — for each set of two or more of gci,
    /// gofumpt and goimports, across the branches each one takes: clean,
    /// body-only, unsorted, ungrouped, duplicate, multiple decls, a missing
    /// stdlib or sibling import, an unused import, a gci-only reorder, no
    /// imports at all. And goimports is really on the shared path for them.
    #[test]
    fn shared_parse_matches_each_formatter_alone() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
        fs::create_dir_all(dir.path().join("q")).unwrap();
        fs::write(dir.path().join("q/q.go"), "package q\n\nvar Q = 1\n").unwrap();
        fs::create_dir_all(dir.path().join("p")).unwrap();
        let shapes: &[(&str, &str)] = &[
            ("clean.go", "package p\n\nimport (\n\t\"fmt\"\n\t\"os\"\n\n\t\"example.com/m/q\"\n)\n\nfunc A() { fmt.Println(os.Args, q.Q) }\n"),
            ("body.go", "package p\n\nimport (\n\t\"fmt\"\n\t\"os\"\n)\n\ntype T struct {\n\tA int // a\n\tLongName string // b\n}\n\nfunc B() { fmt.Println(os.Args)\n}\n"),
            ("unsorted.go", "package p\n\nimport (\n\t\"strings\"\n\t\"fmt\"\n)\n\nfunc C() { fmt.Println(strings.ToUpper(\"x\")) }\n"),
            ("grouping.go", "package p\n\nimport (\n\t\"fmt\"\n\t\"example.com/m/q\"\n\t\"os\"\n)\n\nfunc D() { fmt.Println(q.Q, os.Args) }\n"),
            ("dup.go", "package p\n\nimport (\n\t\"fmt\"\n\t\"fmt\"\n)\n\nfunc E() { fmt.Println() }\n"),
            ("multi.go", "package p\n\nimport \"fmt\"\nimport \"os\"\n\nfunc F() { fmt.Println(os.Args) }\n"),
            ("missing.go", "package p\n\nfunc G() { fmt.Println(\"x\") }\n"),
            ("sibling.go", "package p\n\nfunc H() { _ = q.Q }\n"),
            ("unused.go", "package p\n\nimport (\n\t\"fmt\"\n\t\"os\"\n)\n\nfunc I() { fmt.Println() }\n"),
            ("gcionly.go", "package p\n\nimport (\n\t\"example.com/m/q\"\n\t\"fmt\"\n)\n\nfunc J() { fmt.Println(q.Q) }\n"),
            ("single.go", "package p\n\nimport \"fmt\"\n\nfunc K()  { fmt.Println( 1 ) }\n"),
            ("noimports.go", "package p\n\nfunc L()   {\n  var x  = 1\n  _ = x\n}\n"),
            // The `//` is without a space, and a path without a dot stands in the
            // group below.
            ("comment.go", "package p\n\nimport (\n\t\"fmt\"\n\t\"os\" //needed for args\n\n\t\"corp/lib\"\n)\n\nfunc O() { fmt.Println(os.Args, lib.X) }\n"),
            ("simplify.go", "package p\n\nimport (\n\t\"fmt\"\n\t\"os\"\n)\n\nfunc N() { fmt.Println([][]int{[]int{1}}, os.Args) }\n"),
            ("fumpt.go", "package p\n\nimport (\n\t\"fmt\"\n)\n\nfunc M() {\n\n\tvar (\n\t\ta = 1\n\t)\n\tfmt.Println(a)\n}\n"),
        ];
        let gci = || -> Box<dyn Formatter> {
            Box::new(crate::gci::Gci::new(crate::gci::GciOptions {
                sections: vec!["standard".into(), "default".into(), "prefix(example.com/m)".into()],
                ..Default::default()
            }))
        };
        let gofumpt = || -> Box<dyn Formatter> { Box::new(crate::gofumpt::Gofumpt::new(GofumptOptions::default())) };
        let goimports = || -> Box<dyn Formatter> {
            Box::new(crate::goimports::Goimports::new(crate::goimports::GoimportsOptions {
                local_prefixes: vec!["example.com/m".into()],
            }))
        };
        let gofmt = || -> Box<dyn Formatter> { Box::new(crate::Gofmt::default()) };
        let sets: Vec<Vec<Box<dyn Formatter>>> = vec![
            vec![gci(), gofumpt(), goimports()],
            vec![goimports(), gci()],
            vec![gofumpt(), goimports()],
            vec![gci(), gofumpt()],
            vec![gci(), gofmt()],
            vec![gofmt(), goimports()],
            vec![gci(), gofmt(), gofumpt(), goimports()],
        ];
        for (name, src) in shapes {
            let path = dir.path().join("p").join(name);
            fs::write(&path, src).unwrap();
            let path_str = path.to_str().unwrap();
            for set in &sets {
                let fps: Vec<(&str, String)> =
                    set.iter().map(|f| (f.name(), f.options_fingerprint())).collect();
                let (got, _) = format_src(path_str, src.as_bytes(), set).unwrap();
                for (i, f) in set.iter().enumerate() {
                    let alone = f.format(path_str, src.as_bytes()).unwrap();
                    let want = if alone == src.as_bytes() {
                        Vec::new()
                    } else {
                        first_changed_lines(src.as_bytes(), &alone)
                    };
                    assert_eq!(got[i], (i, Some(want)), "{name}: {} in {:?}", f.name(), fps);
                }
            }
            let out = crate::native::format_shared(
                src.as_bytes(),
                path_str,
                None,
                None,
                Some(&crate::native::NativeOptions {
                    local_prefixes: vec!["example.com/m".into()],
                    filename: path_str.to_string(),
                    ..Default::default()
                }),
            )
            .unwrap();
            assert!(out.goimports.is_some(), "{name}: goimports left the shared path");
        }
    }

    /// Files the standalone goimports defers to the system binary (here for a
    /// package that nothing says where to find) come back from the shared path
    /// as `None`, so the caller runs that fallback. A cgo file does not.
    #[test]
    fn shared_parse_hands_unresolved_files_back_to_goimports() {
        let src = "package p\n\n// #include <stdio.h>\nimport \"C\"\n\nimport \"fmt\"\n\nfunc A() { fmt.Println(nosuchpkg.CString(nil)) }\n";
        let opts = crate::native::NativeOptions::default();
        let shared = |src: &str| {
            crate::native::format_shared(src.as_bytes(), "c.go", Some(&opts), Some(&opts), Some(&opts))
        };
        let out = shared(src).unwrap();
        assert!(out.goimports.is_none());
        assert!(out.gci.is_some() && out.gofumpt.is_some());
        assert!(shared(&src.replace("nosuchpkg", "C")).unwrap().goimports.is_some());
        // And a file that does not parse is no shared result at all.
        assert!(shared("package p\nfunc (").is_none());
    }

    fn meta_gofmt() -> MetaFormatter {
        MetaFormatter::new(
            &["gofmt".into()],
            GofmtOptions::default(),
            GofumptOptions::default(),
            crate::goimports::GoimportsOptions::default(),
            crate::gci::GciOptions::default(),
            crate::golines::GolinesOptions::default(),
        )
        .unwrap()
    }

    /// Counts `format` calls; `rewrite` turns `x  :=` into `x :=` (a finding on
    /// every line that has it), otherwise the source comes back unchanged.
    struct CountingFormatter {
        name: &'static str,
        fp: &'static str,
        rewrite: bool,
        calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl Formatter for CountingFormatter {
        fn name(&self) -> &str {
            self.name
        }
        fn format(&self, _filename: &str, src: &[u8]) -> Result<Vec<u8>, FormatError> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if !self.rewrite {
                return Ok(src.to_vec());
            }
            Ok(String::from_utf8_lossy(src).replace("x  :=", "x :=").into_bytes())
        }
        fn options_fingerprint(&self) -> String {
            self.fp.to_string()
        }
    }

    /// `on_read` gets the bytes of every file the check read — formatted,
    /// served from the cache, generated, or excluded by build constraints —
    /// and none of a file it skipped by name.
    #[test]
    fn multi_check_hands_every_read_file_to_on_read() {
        use std::sync::atomic::AtomicUsize;
        use std::sync::{Arc, Mutex};
        static SEEN: Mutex<Vec<(PathBuf, Vec<u8>)>> = Mutex::new(Vec::new());
        fn record(path: PathBuf, bytes: Vec<u8>) {
            SEEN.lock().unwrap().push((path, bytes));
        }

        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("a.go");
        let generated = dir.path().join("gen.go");
        let tagged = dir.path().join("tagged.go");
        let test = dir.path().join("a_test.go");
        let files: [(&PathBuf, &str); 4] = [
            (&plain, "package p\n\nfunc f() {\n\tx  := 1\n\t_ = x\n}\n"),
            (&generated, "// Code generated by hand. DO NOT EDIT.\n\npackage p\n"),
            (&tagged, "//go:build never\n\npackage p\n"),
            (&test, "package p\n"),
        ];
        for (path, src) in files {
            fs::write(path, src).unwrap();
        }
        let opts = RunnerOptions {
            format_cache: Some(crate::FormatCheckCache::open(dir.path().join("cache")).unwrap()),
            include_tests: false,
            filter_build_constraints: true,
            on_read: Some(record),
            ..RunnerOptions::default()
        };
        let calls = Arc::new(AtomicUsize::new(0));
        let formatters: Vec<Box<dyn Formatter>> = vec![
            Box::new(CountingFormatter { name: "f0", fp: "p0", rewrite: true, calls: calls.clone() }),
            Box::new(CountingFormatter { name: "f1", fp: "p1", rewrite: false, calls: calls.clone() }),
        ];
        let all: Vec<PathBuf> = files.iter().map(|(p, _)| (*p).clone()).collect();
        let seen = || {
            let mut v = std::mem::take(&mut *SEEN.lock().unwrap());
            v.sort();
            v
        };
        let want: Vec<(PathBuf, Vec<u8>)> = {
            let mut v: Vec<_> = files[..3]
                .iter()
                .map(|(p, src)| ((*p).clone(), src.as_bytes().to_vec()))
                .collect();
            v.sort();
            v
        };

        // Cold: only the plain file is formatted ...
        let cold = check_files_multi(&formatters, &all, &opts).unwrap();
        assert_eq!(cold.len(), 1);
        assert_eq!(calls.swap(0, std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(seen(), want);
        // ... and warm it is served from the cache, the bytes handed on all the same.
        let warm = check_files_multi(&formatters, &all, &opts).unwrap();
        assert_eq!(warm.len(), 1);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert_eq!(seen(), want);
    }

    #[test]
    fn multi_check_warm_run_serves_every_formatter_from_one_record() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.go");
        let b = dir.path().join("b.go");
        fs::write(&a, "package p\n\nfunc f() {\n\tx  := 1\n\t_ = x\n}\n").unwrap();
        fs::write(&b, "package p\n").unwrap();
        let files = vec![a.clone(), b.clone()];
        let cache_dir = dir.path().join("cache");
        let opts = RunnerOptions {
            format_cache: Some(crate::FormatCheckCache::open(&cache_dir).unwrap()),
            ..RunnerOptions::default()
        };
        let calls: Vec<Arc<AtomicUsize>> = (0..3).map(|_| Arc::new(AtomicUsize::new(0))).collect();
        let set = |fp1: &'static str| -> Vec<Box<dyn Formatter>> {
            vec![
                Box::new(CountingFormatter { name: "f0", fp: "p0", rewrite: false, calls: calls[0].clone() }),
                Box::new(CountingFormatter { name: "f1", fp: fp1, rewrite: true, calls: calls[1].clone() }),
                Box::new(CountingFormatter { name: "f2", fp: "p2", rewrite: true, calls: calls[2].clone() }),
            ]
        };
        let take = || -> Vec<usize> { calls.iter().map(|c| c.swap(0, Ordering::SeqCst)).collect() };
        let render = |v: Vec<AttributedFinding>| -> Vec<String> {
            v.into_iter()
                .map(|f| format!("{} {} {}", f.formatter, Path::new(&f.file).file_name().unwrap().to_string_lossy(), f.line))
                .collect()
        };
        let want = vec!["f1 a.go 4".to_string(), "f2 a.go 4".to_string()];

        let cold = render(check_files_multi(&set("p1"), &files, &opts).unwrap());
        assert_eq!(cold, want);
        assert_eq!(take(), vec![2, 2, 2]);

        // Warm: nothing is formatted, the findings are the same, and each
        // file's answer came from one combined record.
        let warm = render(check_files_multi(&set("p1"), &files, &opts).unwrap());
        assert_eq!(warm, want);
        assert_eq!(take(), vec![0, 0, 0]);
        let warm_set = set("p1");
        let fps: Vec<(&str, String)> =
            warm_set.iter().map(|f| (f.name(), f.options_fingerprint())).collect();
        let ch = crate::content_hash(&fs::read(&a).unwrap());
        assert_eq!(
            opts.format_cache.as_ref().unwrap().get(&fps, &ch),
            Some(FormatRecord::Done(vec![
                crate::CachedCheck::Clean,
                crate::CachedCheck::Lines(vec![4]),
                crate::CachedCheck::Lines(vec![4]),
            ]))
        );

        // Changing one formatter's options misses the combined record, and
        // the set is checked again as a whole (no per-formatter records).
        let changed = render(check_files_multi(&set("p1-changed"), &files, &opts).unwrap());
        assert_eq!(changed, want);
        assert_eq!(take(), vec![2, 2, 2]);
        let again = render(check_files_multi(&set("p1-changed"), &files, &opts).unwrap());
        assert_eq!(again, want);
        assert_eq!(take(), vec![0, 0, 0]);

        // Editing a file misses only that file.
        fs::write(&b, "package p\n\nvar x  := 2\n").unwrap();
        let edited = render(check_files_multi(&set("p1-changed"), &files, &opts).unwrap());
        assert_eq!(edited, vec!["f1 a.go 4", "f1 b.go 3", "f2 a.go 4", "f2 b.go 3"]);
        assert_eq!(take(), vec![1, 1, 1]);

        // The pack answers a warm run by itself: with every per-file record
        // gone, nothing is formatted and the findings are the same.
        for entry in fs::read_dir(cache_dir.join("fmt_check").join(crate::FMT_CHECK_SCHEMA)).unwrap() {
            let entry = entry.unwrap();
            if entry.file_name() != "pack" {
                fs::remove_dir_all(entry.path()).unwrap();
            }
        }
        let packed = render(check_files_multi(&set("p1-changed"), &files, &opts).unwrap());
        assert_eq!(packed, vec!["f1 a.go 4", "f1 b.go 3", "f2 a.go 4", "f2 b.go 3"]);
        assert_eq!(take(), vec![0, 0, 0]);
    }

    /// After each edit, a run with the cache of the runs before it finds what a
    /// run without one does, although the file with the finding is the same.
    #[test]
    fn an_answer_does_not_outlive_the_files_it_was_made_from() {
        if std::env::var_os("GUFF_NATIVE_FMT").is_some_and(|v| v == "0") {
            return;
        }
        let bytes = "package p\n\nfunc F() any { return bytes.Buffer }\n";
        let named = "package p\n\nimport (\n\t\"example.com/m/log/def\"\n)\n\nfunc F() { log.P() }\n";
        let var = "package p\n\nvar bytes = struct{ Buffer int }{1}\n";
        // (edit, findings after it)
        let steps: &[(&str, &str, &[&str])] = &[
            ("p/a.go", bytes, &["p/a.go 2"]),
            // The package has a `bytes` of its own, and loses it again.
            ("p/b.go", var, &[]),
            ("p/b.go", "package p\n", &["p/a.go 2"]),
            // Of a test only another test knows.
            ("p/b_test.go", var, &["p/a.go 2"]),
            ("p/a_test.go", bytes, &["p/a.go 2"]),
            // The same source where nothing of the kind is declared.
            ("q/a.go", bytes, &["p/a.go 2", "q/a.go 2"]),
            // The name of an imported package. When it is not the one used, there
            // is nobody to ask what is, and the imports are left as they are.
            ("log/def/d.go", "package log\n", &["p/a.go 2", "q/a.go 2"]),
            ("p/a.go", named, &["p/a.go 4", "q/a.go 2"]),
            ("log/def/d.go", "package other\n", &["q/a.go 2"]),
            ("log/def/d.go", "package log\n", &["p/a.go 4", "q/a.go 2"]),
            ("go.mod", "module example.com/other\n", &["q/a.go 2"]),
        ];
        for several in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let write = |name: &str, text: &str| {
                let path = dir.path().join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            };
            write("go.mod", "module example.com/m\n");
            let cache = crate::FormatCheckCache::open(dir.path().join("cache")).unwrap();
            let check = |format_cache| {
                // Without a binary to ask, whatever this machine has.
                let goimports = crate::Goimports::new(Default::default()).with_binary("no/such/tool");
                let mut set: Vec<Box<dyn Formatter>> = vec![Box::new(goimports)];
                if several {
                    set.push(Box::new(crate::Gofumpt::new(Default::default())));
                }
                let mut files = Vec::new();
                collect_go_files(dir.path(), true, &mut files).unwrap();
                let opts = RunnerOptions { format_cache, ..RunnerOptions::default() };
                check_files_multi(&set, &files, &opts)
                    .unwrap()
                    .iter()
                    .filter(|f| f.formatter == "goimports")
                    .map(|f| {
                        let name = Path::new(&f.file).strip_prefix(dir.path()).unwrap();
                        format!("{} {}", name.to_string_lossy().replace('\\', "/"), f.line)
                    })
                    .collect::<Vec<_>>()
            };
            for (name, text, want) in steps {
                write(name, text);
                assert_eq!(check(None), *want, "{name}: {text}");
                assert_eq!(check(Some(cache.clone())), *want, "cached, {name}: {text}");
                assert_eq!(check(Some(cache.clone())), *want, "cached twice, {name}: {text}");
            }
        }
    }

    /// Answers with the basis its source names, and counts how often.
    struct BasisFormatter {
        calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        outside: &'static str,
    }

    impl Formatter for BasisFormatter {
        fn name(&self) -> &str {
            "basis"
        }
        fn outside(&self) -> String {
            self.outside.into()
        }
        fn format(&self, _: &str, src: &[u8]) -> Result<Vec<u8>, FormatError> {
            Ok(src.to_vec())
        }
        fn format_or_defer(
            &self,
            _: &str,
            src: &[u8],
        ) -> Result<Option<(Vec<u8>, Basis)>, FormatError> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let basis = match src {
                b"package source\n" => Basis::Source,
                b"package package\n" => Basis::Package,
                b"package module\n" => Basis::Module,
                _ => return Ok(None),
            };
            Ok(Some((src.to_vec(), basis)))
        }
    }

    /// Each answer is served from the cache until something it was made from
    /// changes, and no longer: files of every basis stay cached side by side.
    #[test]
    fn every_basis_is_cached_until_what_it_covers_changes() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| fs::write(dir.path().join(name), text).unwrap();
        write("go.mod", "module m\n");
        write("a.go", "package source\n");
        write("b.go", "package package\n");
        write("c.go", "package module\n");
        write("d.go", "package deferred\n");
        let files: Vec<PathBuf> =
            ["a.go", "b.go", "c.go", "d.go"].iter().map(|n| dir.path().join(n)).collect();
        let cache_dir = dir.path().join("cache");
        let calls = std::sync::Arc::new(AtomicUsize::new(0));
        let formatted = |outside| {
            let set: Vec<Box<dyn Formatter>> =
                vec![Box::new(BasisFormatter { calls: calls.clone(), outside })];
            let opts = RunnerOptions {
                format_cache: Some(crate::FormatCheckCache::open(&cache_dir).unwrap()),
                ..RunnerOptions::default()
            };
            assert!(check_files_multi(&set, &files, &opts).unwrap().is_empty());
            calls.swap(0, Ordering::SeqCst)
        };
        assert_eq!(formatted("1"), 4);
        assert_eq!(formatted("1"), 0);
        // The tool: the module's answer and the one put off.
        assert_eq!(formatted("2"), 2);
        assert_eq!(formatted("2"), 0);
        assert_eq!(formatted("1"), 0);
        write("go.mod", "module other\n");
        assert_eq!(formatted("1"), 2);
        // A file next to them that is not checked itself.
        write("e.go", "package e\n");
        assert_eq!(formatted("1"), 3);
        assert_eq!(formatted("1"), 0);
        write("a.go", "package source \n");
        // It is of no basis the test knows, so it is put off, too.
        assert_eq!(formatted("1"), 4);
        assert_eq!(formatted("1"), 0);
    }

    #[test]
    fn collect_go_files_stops_at_a_nested_module() {
        let dir = std::env::temp_dir().join(format!(
            "guff-fmt-nested-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("pkg")).unwrap();
        fs::create_dir_all(dir.join("nested/pkg")).unwrap();
        fs::write(dir.join("go.mod"), "module example.com/outer\n").unwrap();
        fs::write(dir.join("pkg/a.go"), "package pkg\n").unwrap();
        fs::write(dir.join("nested/go.mod"), "module example.com/nested\n").unwrap();
        fs::write(dir.join("nested/pkg/b.go"), "package pkg\n").unwrap();

        let mut files = Vec::new();
        collect_go_files(&dir, true, &mut files).unwrap();
        let names: Vec<String> = files
            .iter()
            .map(|p| {
                p.strip_prefix(&dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/")
            })
            .collect();

        // `./...` does not reach into a module of its own, so neither does the
        // formatter walk — argo-cd's vendored `gitops-engine`.
        assert_eq!(names, vec!["pkg/a.go".to_string()], "{names:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    /// Where golangci-lint anchors each kind of change.
    ///
    /// `pkg/goformatters/internal/diff.go`'s `hunkChangesParser` builds one
    /// `Change{From, To}` per group and `toDiagnostic` reports at `From`:
    ///
    /// * deletions (with or without additions after them) —
    ///   `handleDeletedLines` uses the **first deleted** line;
    /// * additions with no deletion in front of them —
    ///   `handleAddedOnlyLines` *merges them into the last original line*, so
    ///   the report lands **above** the insertion;
    /// * additions before any original line — `replacementLinesToPrepend` holds
    ///   them until the next original or deleted line, so line 1.
    ///
    /// guff reported every insertion at the line below it, which is right only
    /// for the third case. beats' `x-pack/osquerybeat/.../artifact_test.go`
    /// wants a blank line between the third-party and the `local-prefixes`
    /// import group: golangci-lint reports the `semver` line above it, guff
    /// reported the `config` line below.
    fn changed_lines(old: &str, new: &str) -> Vec<i64> {
        first_changed_lines(old.as_bytes(), new.as_bytes())
    }

    #[test]
    fn clean_args_follows_golangci_fmt() {
        let c = |a: &[&str]| -> Vec<String> {
            clean_args(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(c(&[]), vec!["."]);
        assert_eq!(c(&["./..."]), vec!["."]);
        assert_eq!(c(&["./sub/..."]), vec!["sub"]);
        assert_eq!(c(&["sub/...deep"]), vec!["sub/deep"]);
        assert_eq!(c(&["./sub/../a.go"]), vec!["a.go"]);
        assert_eq!(go_clean("/.."), "/");
        assert_eq!(go_clean("a/../.."), "..");
        assert_eq!(go_clean(""), ".");
    }

    /// What `fmt` writes to one file counts for those after it, and a runner
    /// that is used again sees what has changed since.
    #[test]
    fn goimports_sees_what_became_of_the_other_files() {
        let tmp = tempfile::tempdir().unwrap();
        // The walk skips a directory with a dot in front, as `tmp` has.
        let dir = tmp.path().join("p");
        fs::create_dir(&dir).unwrap();
        let write = |name: &str, src: &str| fs::write(dir.join(name), src).unwrap();
        // Has the siblings read. Nothing is missing, given y.go.
        write("0.go", "package p\n\nvar _ = Conf.X\n");
        // Of the two that `mrand` may be, this is the first, but it is unused
        // and is removed.
        write("a.go", "package p\n\nimport mrand \"math/rand\"\n");
        write("t.go", "package p\n\nvar _ = mrand.Int\n");
        write("y.go", "package p\n\nimport \"math/rand\"\n\nvar Conf = struct{ X any }{rand.Int}\n");
        write("z.go", "package p\n\nimport mrand \"crypto/rand\"\n\nvar _ = mrand.Int\n");
        let run = |runner: &Runner| {
            let mut out = Vec::new();
            runner.run(&[dir.clone()], &mut out).unwrap();
            String::from_utf8(out).unwrap()
        };
        let runner = |diff| {
            let meta = MetaFormatter::new(&["goimports".to_string()], Default::default(), Default::default(),
                Default::default(), Default::default(), Default::default()).unwrap();
            Runner::new(meta, RunnerOptions { diff, ..Default::default() })
        };

        let diff = runner(true);
        assert!(run(&diff).contains("+import mrand \"math/rand\""));
        run(&runner(false));
        let t = fs::read_to_string(dir.join("t.go")).unwrap();
        assert!(t.contains("import mrand \"crypto/rand\""), "{t}");
        assert_eq!(run(&diff), "");
    }

    /// Adds a line with the number of lines so far, so that its answer for its
    /// own answer is another one.
    struct Appender;

    impl Formatter for Appender {
        fn name(&self) -> &str {
            "gofmt"
        }
        fn format(&self, _filename: &str, src: &[u8]) -> Result<Vec<u8>, FormatError> {
            let src = String::from_utf8_lossy(src);
            Ok(format!("{src}// {}\n", src.lines().count()).into_bytes())
        }
    }

    /// Files are formatted ahead of their turn, but one that an earlier write
    /// has changed is formatted as it is by then.
    #[test]
    fn fmt_formats_a_file_named_twice_twice() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a.go"), tmp.path().join("b.go"));
        fs::write(&a, "package a\n").unwrap();
        fs::write(&b, "package b\n").unwrap();
        let runner = Runner::new(MetaFormatter::of(vec![Box::new(Appender)]), RunnerOptions::default());
        let stats = runner.run(&[a.clone(), b.clone(), a.clone()], &mut Vec::new()).unwrap();
        assert_eq!(stats.rewritten, 3);
        assert_eq!(fs::read_to_string(&a).unwrap(), "package a\n// 1\n// 2\n");
        assert_eq!(fs::read_to_string(&b).unwrap(), "package b\n// 1\n");
    }

    /// A file that cannot be read, or a root that is not there, ends the run
    /// where it stands: what comes before is done, what comes after is not.
    #[test]
    fn fmt_ends_at_the_first_file_that_fails() {
        for diff in [false, true] {
            for missing in ["link.go", "none"] {
                let tmp = tempfile::tempdir().unwrap();
                let path = |name: &str| tmp.path().join(name);
                for name in ["a.go", "b.go", "c.go"] {
                    fs::write(path(name), "package p\n").unwrap();
                }
                // The walk takes it for a file. Elsewhere it is not there.
                #[cfg(unix)]
                std::os::unix::fs::symlink("nowhere", path("link.go")).unwrap();
                let runner = Runner::new(
                    MetaFormatter::of(vec![Box::new(Appender)]),
                    RunnerOptions { diff, ..Default::default() },
                );
                let mut out = Vec::new();
                let roots = ["a.go", "b.go", missing, "c.go"].map(path);
                assert!(runner.run(&roots, &mut out).is_err());
                let out = String::from_utf8(out).unwrap();
                let formatted = |name: &str| match diff {
                    true => out.contains(&format!("{name}.orig")),
                    false => fs::read_to_string(path(name)).unwrap().contains("// 1"),
                };
                let done = ["a.go", "b.go", "c.go"].map(formatted);
                assert_eq!(done, [true, true, false], "diff: {diff}, {missing}");
            }
        }
    }

    /// The patches come in the order of the walk, over more than one batch.
    #[test]
    fn fmt_diff_keeps_the_order_over_many_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("p");
        fs::create_dir(&dir).unwrap();
        for i in 0..1500 {
            fs::write(dir.join(format!("f{i:04}.go")), "package p\n").unwrap();
        }
        let runner = Runner::new(
            MetaFormatter::of(vec![Box::new(Appender)]),
            RunnerOptions { diff: true, ..Default::default() },
        );
        let mut out = Vec::new();
        assert_eq!(runner.run(&[dir], &mut out).unwrap().rewritten, 1500);
        let out = String::from_utf8(out).unwrap();
        let headers: Vec<&str> = out.lines().filter(|l| l.starts_with("diff ")).collect();
        assert_eq!(headers.len(), 1500);
        assert!(headers.is_sorted());
    }

    #[test]
    fn fmt_walk_is_lexical_joins_like_go_and_enters_nested_modules() {
        let dir = std::env::temp_dir().join(format!("guff-fmt-walk-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for (p, body) in [
            ("a.go", "package a\nvar  x = 1\n"),
            ("sub/b.go", "package b\nvar  y = 1\n"),
            ("sub/deep/c.go", "package c\nvar  z = 1\n"),
            ("nested/go.mod", "module n\n"),
            ("nested/n.go", "package n\nvar  n = 1\n"),
            ("testdata/t.go", "package t\nvar  t = 1\n"),
        ] {
            let f = dir.join(p);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, body).unwrap();
        }
        let runner = Runner::new(
            MetaFormatter::new(&["gofmt".to_string()], Default::default(), Default::default(),
                Default::default(), Default::default(), Default::default()).unwrap(),
            RunnerOptions { diff: true, ..Default::default() },
        );
        let mut out = Vec::new();
        runner.run(&[dir.clone()], &mut out).unwrap();
        // Walked from an absolute root so the test does not touch the process
        // cwd; the prefix is the root, joined the way `filepath.Join` does.
        let prefix = format!("{}/", dir.to_string_lossy().replace('\\', "/"));
        let headers: Vec<String> = String::from_utf8_lossy(&out)
            .lines()
            .filter(|l| l.starts_with("diff "))
            .map(|l| l.replace(&prefix, ""))
            .collect();
        assert_eq!(
            headers,
            vec![
                "diff a.go.orig a.go",
                "diff nested/n.go.orig nested/n.go",
                "diff sub/b.go.orig sub/b.go",
                "diff sub/deep/c.go.orig sub/deep/c.go",
            ]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn formatter_change_lines_follow_golangci_anchoring() {
        // Insertion between two original lines: the line *above* it.
        assert_eq!(changed_lines("a\nb\nc\n", "a\nb\nX\nc\n"), vec![2]);
        // Insertion before anything: line 1.
        assert_eq!(changed_lines("a\nb\n", "X\na\nb\n"), vec![1]);
        // Deletion: the first deleted line.
        assert_eq!(changed_lines("a\nb\nc\n", "a\nc\n"), vec![2]);
        // Deletion plus addition is one change, at the first deleted line.
        assert_eq!(changed_lines("a\nb\nc\n", "a\nX\nY\nc\n"), vec![2]);
        // Two groups, each anchored on its own.
        assert_eq!(
            changed_lines("a\nb\nc\nd\ne\n", "a\nb\nX\nc\nd\nY\ne\n"),
            vec![2, 4]
        );
        // An insertion at the end of the file still anchors above itself.
        assert_eq!(changed_lines("a\nb\n", "a\nb\nX\n"), vec![2]);
    }

    fn gofumpt_available() -> bool {
        Command::new("gofumpt")
            .arg("-version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    fn goimports_available() -> bool {
        Command::new("goimports")
            .arg("-h")
            .output()
            .map(|o| o.status.success() || !o.stderr.is_empty())
            .unwrap_or(false)
    }

    #[test]
    fn rewrites_file_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.go");
        fs::write(&path, "package main\nfunc main(  ) {\n}\n").unwrap();

        let runner = Runner::new(meta_gofmt(), RunnerOptions::default());
        let mut out = Cursor::new(Vec::new());
        let stats = runner.run(&[path.clone()], &mut out).unwrap();
        assert_eq!(stats.rewritten, 1);

        let got = fs::read_to_string(&path).unwrap();
        assert!(got.contains("func main() {"));
    }

    #[test]
    fn diff_mode_does_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.go");
        let original = "package main\nfunc main(  ) {\n}\n";
        fs::write(&path, original).unwrap();

        let runner = Runner::new(
            meta_gofmt(),
            RunnerOptions {
                diff: true,
                ..Default::default()
            },
        );
        let mut out = Cursor::new(Vec::new());
        let stats = runner.run(&[path.clone()], &mut out).unwrap();
        assert_eq!(stats.exit_code, 1);
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        let diff = String::from_utf8(out.into_inner()).unwrap();
        assert!(diff.contains("func main()"), "diff:\n{diff}");
    }

    #[test]
    fn skips_generated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gen.go");
        fs::write(
            &path,
            "// Code generated by tool. DO NOT EDIT.\npackage p\nfunc f(  ) {}\n",
        )
        .unwrap();

        let runner = Runner::new(meta_gofmt(), RunnerOptions::default());
        let mut out = Cursor::new(Vec::new());
        let stats = runner.run(&[path.clone()], &mut out).unwrap();
        assert_eq!(stats.skipped, 1);
        assert_eq!(stats.rewritten, 0);
    }

    #[test]
    fn check_reports_unformatted_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.go");
        let original = "package main\nfunc main(  ) {\n}\n";
        fs::write(&path, original).unwrap();

        let runner = Runner::new(meta_gofmt(), RunnerOptions::default());
        let findings = runner.check(&[path.clone()]).unwrap();
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].file, path.to_string_lossy());
        assert_eq!(findings[0].line, 2);
        // check() must not rewrite.
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn check_reports_nothing_for_formatted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.go");
        fs::write(&path, "package main\n\nfunc main() {}\n").unwrap();
        let runner = Runner::new(meta_gofmt(), RunnerOptions::default());
        let findings = runner.check(&[path.clone()]).unwrap();
        assert!(findings.is_empty(), "unexpected findings: {findings:?}");
    }

    #[test]
    fn generated_disable_formats_generated_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gen.go");
        fs::write(
            &path,
            "// Code generated by tool. DO NOT EDIT.\npackage p\nfunc f(  ) {}\n",
        )
        .unwrap();

        let runner = Runner::new(
            meta_gofmt(),
            RunnerOptions {
                generated: GeneratedMode::Disable,
                ..Default::default()
            },
        );
        let mut out = Cursor::new(Vec::new());
        let stats = runner.run(&[path.clone()], &mut out).unwrap();
        assert_eq!(stats.skipped, 0);
        assert_eq!(stats.rewritten, 1);
        let got = fs::read_to_string(&path).unwrap();
        assert!(got.contains("func f() {}"), "got:\n{got}");
    }

    #[test]
    fn generated_strict_does_not_skip_lax_only_marker() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gen.go");
        // Lax marker only (missing trailing period → not strict).
        fs::write(
            &path,
            "// DO NOT EDIT\npackage p\nfunc f(  ) {}\n",
        )
        .unwrap();

        let runner = Runner::new(
            meta_gofmt(),
            RunnerOptions {
                generated: GeneratedMode::Strict,
                ..Default::default()
            },
        );
        let mut out = Cursor::new(Vec::new());
        let stats = runner.run(&[path.clone()], &mut out).unwrap();
        assert_eq!(stats.skipped, 0);
        assert_eq!(stats.rewritten, 1);
    }

    #[test]
    fn generated_lax_skips_do_not_edit_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gen.go");
        fs::write(
            &path,
            "// DO NOT EDIT\npackage p\nfunc f(  ) {}\n",
        )
        .unwrap();

        let runner = Runner::new(
            meta_gofmt(),
            RunnerOptions {
                generated: GeneratedMode::Lax,
                ..Default::default()
            },
        );
        let mut out = Cursor::new(Vec::new());
        let stats = runner.run(&[path.clone()], &mut out).unwrap();
        assert_eq!(stats.skipped, 1);
        assert_eq!(stats.rewritten, 0);
    }

    #[test]
    fn gofumpt_rewrites_empty_line_at_block_start() {
        if !gofumpt_available() {
            eprintln!("skip: gofumpt not on PATH");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.go");
        fs::write(&path, "package p\n\nfunc f() {\n\n\tx := 1\n\tprintln(x)\n}\n").unwrap();

        let meta = MetaFormatter::new(
            &["gofumpt".into()],
            GofmtOptions::default(),
            GofumptOptions::default(),
            crate::goimports::GoimportsOptions::default(),
            crate::gci::GciOptions::default(),
            crate::golines::GolinesOptions::default(),
        )
        .unwrap();
        let runner = Runner::new(meta, RunnerOptions::default());
        let mut out = Cursor::new(Vec::new());
        let stats = runner.run(&[path.clone()], &mut out).unwrap();
        assert_eq!(stats.rewritten, 1);
        let got = fs::read_to_string(&path).unwrap();
        assert!(
            got.contains("func f() {\n\tx := 1"),
            "expected gofumpt rewrite, got:\n{got}"
        );
    }

    #[test]
    fn goimports_sorts_imports_in_place() {
        if !goimports_available() {
            eprintln!("skip: goimports not on PATH");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.go");
        fs::write(
            &path,
            "package p\n\nimport (\n\t\"github.com/foo/bar\"\n\t\"fmt\"\n)\n\nfunc f() {\n\tfmt.Println()\n\t_ = bar.X\n}\n",
        )
        .unwrap();

        let meta = MetaFormatter::new(
            &["goimports".into()],
            GofmtOptions::default(),
            GofumptOptions::default(),
            crate::goimports::GoimportsOptions::default(),
            crate::gci::GciOptions::default(),
            crate::golines::GolinesOptions::default(),
        )
        .unwrap();
        let runner = Runner::new(meta, RunnerOptions::default());
        let mut out = Cursor::new(Vec::new());
        let stats = runner.run(&[path.clone()], &mut out).unwrap();
        assert_eq!(stats.rewritten, 1);
        let got = fs::read_to_string(&path).unwrap();
        let fmt_pos = got.find("\"fmt\"").expect("fmt");
        let bar_pos = got.find("\"github.com/foo/bar\"").expect("bar");
        assert!(
            fmt_pos < bar_pos,
            "expected stdlib before third-party, got:\n{got}"
        );
    }

    fn gci_available() -> bool {
        Command::new("gci")
            .arg("print")
            .arg("--help")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    #[test]
    fn gci_sorts_imports_in_place() {
        if !gci_available() {
            eprintln!("skip: gci not on PATH");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.go");
        fs::write(
            &path,
            "package p\n\nimport (\n\t\"github.com/foo/bar\"\n\t\"fmt\"\n)\n\nfunc f() {\n\tfmt.Println()\n\t_ = bar.X\n}\n",
        )
        .unwrap();

        let meta = MetaFormatter::new(
            &["gci".into()],
            GofmtOptions::default(),
            GofumptOptions::default(),
            crate::goimports::GoimportsOptions::default(),
            crate::gci::GciOptions::default(),
            crate::golines::GolinesOptions::default(),
        )
        .unwrap();
        let runner = Runner::new(meta, RunnerOptions::default());
        let mut out = Cursor::new(Vec::new());
        let stats = runner.run(&[path.clone()], &mut out).unwrap();
        assert_eq!(stats.rewritten, 1);
        let got = fs::read_to_string(&path).unwrap();
        let fmt_pos = got.find("\"fmt\"").expect("fmt");
        let bar_pos = got.find("\"github.com/foo/bar\"").expect("bar");
        assert!(
            fmt_pos < bar_pos,
            "expected stdlib before third-party, got:\n{got}"
        );
    }

    #[test]
    fn golines_shortens_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.go");
        fs::write(
            &path,
            "package p\n\nfunc f() {\n\tfoo(aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa, bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb)\n}\n",
        )
        .unwrap();

        let meta = MetaFormatter::new(
            &["golines".into()],
            GofmtOptions::default(),
            GofumptOptions::default(),
            crate::goimports::GoimportsOptions::default(),
            crate::gci::GciOptions::default(),
            crate::golines::GolinesOptions {
                max_len: 60,
                ..Default::default()
            },
        )
        .unwrap();
        let runner = Runner::new(meta, RunnerOptions::default());
        let mut out = Cursor::new(Vec::new());
        let stats = runner.run(&[path.clone()], &mut out).unwrap();
        assert_eq!(stats.rewritten, 1);
        let got = fs::read_to_string(&path).unwrap();
        assert!(
            got.contains("foo(\n\t\taaaa"),
            "expected golines wrap, got:\n{got}"
        );
    }
}
