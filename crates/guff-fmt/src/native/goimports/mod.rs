//! Native `goimports` — PERF_TASKS Task 1d.
//!
//! Implements `golang.org/x/tools/internal/imports.Process` for the common
//! path: delete unused imports, add from sibling files / stdlib, then
//! merge/group/sort + gofmt.
//!
//! Layout mirrors goimports precisely: specs are grouped into **runs** (blocks
//! the user separated with blank lines — `sortImports`), each run is sorted
//! independently and never merged with its neighbours, blank lines *between*
//! runs are preserved from the source, and blank lines are (re)inserted only at
//! import-group boundaries *within* a run (`astutil.Imports` +
//! `addImportSpaces`). Multiple import decls fold into the first
//! (`mergeImports`); adds are placed with `astutil.AddNamedImport`'s
//! longest-shared-prefix heuristic. Existing lines keep their original source
//! bytes (comments, blank `_` imports, aliases); only added specs are synthetic.
//!
//! Three cases defer to the system `goimports` binary via
//! [`FormatOutcome::NeedsResolver`]: unresolved third-party imports (no
//! module-cache resolver), cgo files (`import "C"`, whose preamble layout is
//! not reproduced) and imports that have to move past a comment
//! ([`can_reconstruct`]). The known differences from goimports in what is not
//! deferred are listed in docs/COMPAT-HARDENING.md.

mod fix;

use std::cmp::Ordering;
use std::sync::Arc;

use guff::ast::{Decl, Spec};
use guff::format::{self as go_format, FormatError as AstFormatError};
use guff::parser::{Mode as ParserMode, ALL_ERRORS, PARSE_COMMENTS, SKIP_OBJECT_RESOLUTION, SKIP_STAMP_NODE_IDS};
use guff::parser_interface;
use guff::parser_resolver;
use guff::token::Token;
use guff::{FileSet, Pos, NO_POS};

use crate::native::{gofmt_again, gofmt_twice, NativeOptions};
use crate::runner::FormatError;

pub use fix::{FormatOutcome, ImportFix, ImportFixType, ImportInfo};

/// Parse with comments, skip full object resolution and node-id stamping.
/// After parse, [`parser_resolver::resolve_file_names_only`] fills `Ident.obj`
/// without cloning declaring AST nodes — enough for
/// [`fix::collect_references`] to skip local `x.y` while still seeing
/// unresolved package selectors (matching `x/tools/imports.Process`).
/// `ALL_ERRORS` disables the parser's Bailout panic after 10 errors (which
/// races under rayon and otherwise aborts format_checks workers).
const PARSER_MODE: ParserMode = ParserMode(
    PARSE_COMMENTS.0 | ALL_ERRORS.0 | SKIP_OBJECT_RESOLUTION.0 | SKIP_STAMP_NODE_IDS.0,
);

const C_IMPORT: &str = "\"C\"";

/// Format `src` like full `goimports -local …`.
///
/// Returns [`FormatError`] when the result is [`FormatOutcome::NeedsResolver`]
/// (CLI / harness path). Prefer [`format_outcome`] when a subprocess fallback
/// is available.
pub fn format(src: &[u8], opts: &NativeOptions) -> Result<Vec<u8>, FormatError> {
    match format_outcome(src, opts)? {
        FormatOutcome::Formatted(out) => Ok(out),
        FormatOutcome::NeedsResolver => Err(FormatError::Message {
            formatter: "native-goimports".into(),
            path: path_label(opts),
            message: "native goimports needs module resolver (unresolved imports)".into(),
        }),
    }
}

/// Like [`format`], but exposes unresolved third-party imports as
/// [`FormatOutcome::NeedsResolver`] instead of an error.
pub fn format_outcome(src: &[u8], opts: &NativeOptions) -> Result<FormatOutcome, FormatError> {
    match format_inner(src, opts) {
        Ok(o) => Ok(o),
        Err(AstFormatError::Parse(e)) => Err(FormatError::Message {
            formatter: "native-goimports".into(),
            path: path_label(opts),
            message: e.to_string(),
        }),
        Err(AstFormatError::Io(e)) => Err(FormatError::Io {
            formatter: "native-goimports".into(),
            path: path_label(opts),
            source: e,
        }),
    }
}

fn path_label(opts: &NativeOptions) -> String {
    if opts.filename.is_empty() {
        "<standard input>".into()
    } else {
        opts.filename.clone()
    }
}

fn format_inner(src: &[u8], opts: &NativeOptions) -> Result<FormatOutcome, AstFormatError> {
    // Bailout and other parser panics must not kill rayon workers. Degrade to
    // format-only (group/sort, no add/remove) which uses SkipObjectResolution
    // and matches full goimports on already-correct files.
    install_bailout_silencer();
    let _silence = BailoutSilence::new();
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| format_inner_impl(src, opts))) {
        Ok(r) => r,
        Err(_) => format_only_outcome(src, opts),
    }
}

thread_local! {
    /// While set on the current thread, the installed panic hook suppresses the
    /// default panic output. Set *only* for the duration of our own
    /// `catch_unwind` around the parser (via [`BailoutSilence`]), so the
    /// parser's internally-caught `Bailout` (deep-nesting / >10 errors) does
    /// not spam stderr under rayon — while genuine panics anywhere else in the
    /// process, and on other threads, still report normally.
    static SILENCE_PANIC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// RAII guard: sets the thread-local silence flag on construction and restores
/// the previous value on drop (so nesting is safe).
struct BailoutSilence(bool);

impl BailoutSilence {
    fn new() -> Self {
        BailoutSilence(SILENCE_PANIC.with(|s| s.replace(true)))
    }
}

impl Drop for BailoutSilence {
    fn drop(&mut self) {
        SILENCE_PANIC.with(|s| s.set(self.0));
    }
}

/// Install (once, process-wide) a panic hook that suppresses output *only*
/// while [`SILENCE_PANIC`] is set on the panicking thread; all other panics are
/// forwarded to the previously-installed hook. This is far narrower than
/// matching on the panic's source location: real bugs — including ones in
/// `parser.rs` outside our guarded parse windows — keep printing.
fn install_bailout_silencer() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if SILENCE_PANIC.with(std::cell::Cell::get) {
                return;
            }
            default(info);
        }));
    });
}

/// Group/sort imports + gofmt without add/remove (`goimports -format-only`).
///
/// This is what is left when there is no system binary to ask, so imports that
/// [`format_only_inner`] cannot move stay as written: findings about this
/// file's imports are lost, where an error would end the whole run.
pub fn format_only(src: &[u8], opts: &NativeOptions) -> Result<Vec<u8>, FormatError> {
    install_bailout_silencer();
    let _silence = BailoutSilence::new();
    match format_only_inner(src, opts).and_then(|out| match out {
        Some(out) => Ok(out),
        None => gofmt_twice(src),
    }) {
        Ok(out) => Ok(out),
        Err(AstFormatError::Parse(e)) => Err(FormatError::Message {
            formatter: "native-goimports".into(),
            path: path_label(opts),
            message: e.to_string(),
        }),
        Err(AstFormatError::Io(e)) => Err(FormatError::Io {
            formatter: "native-goimports".into(),
            path: path_label(opts),
            source: e,
        }),
    }
}

fn format_only_outcome(src: &[u8], opts: &NativeOptions) -> Result<FormatOutcome, AstFormatError> {
    Ok(match format_only_inner(src, opts)? {
        Some(out) => FormatOutcome::Formatted(out),
        None => FormatOutcome::NeedsResolver,
    })
}

/// `None` when imports have to move and [`reconstruct`] cannot move them.
fn format_only_inner(
    src: &[u8],
    opts: &NativeOptions,
) -> Result<Option<Vec<u8>>, AstFormatError> {
    let local = opts.local_prefixes.join(",");
    let filename = if opts.filename.is_empty() {
        "goimports.go"
    } else {
        opts.filename.as_str()
    };
    let fset = Arc::new(FileSet::new());
    // format-only: skip object resolution + stamp (no add/remove; layout + gofmt).
    const MODE: ParserMode = ParserMode(
        PARSE_COMMENTS.0 | SKIP_OBJECT_RESOLUTION.0 | SKIP_STAMP_NODE_IDS.0 | ALL_ERRORS.0,
    );
    let file = match parser_interface::parse_file(&fset, filename, Some(src), MODE) {
        Ok(f) => f,
        Err(_) => return gofmt_twice(src).map(Some),
    };
    let region = import_region(&fset, &file, src)?;
    let imps = collect_imps(&fset, &file, src)?;
    if imports_stay(&file, &imps, &local) {
        // No imports to rewrite — but the body still has to be gofmt'd, since
        // goimports is gofmt plus import fixing. See `format_inner_impl`.
        return gofmt_twice(src).map(Some);
    }
    if !can_reconstruct(&file, false) {
        return Ok(None);
    }
    let dist = reconstruct(src, &region, &imps, &local);
    let dist = strip_cr(&dist);
    // `src` parsed, so a parse error here is `reconstruct`'s.
    Ok(gofmt_twice(&dist).ok())
}

fn format_inner_impl(src: &[u8], opts: &NativeOptions) -> Result<FormatOutcome, AstFormatError> {
    let filename = if opts.filename.is_empty() {
        "goimports.go"
    } else {
        opts.filename.as_str()
    };

    let fset = Arc::new(FileSet::new());
    let mut file = match parser_interface::parse_file(&fset, filename, Some(src), PARSER_MODE) {
        Ok(f) => f,
        // Unparseable / too many errors: try format-only, else leave bytes.
        Err(_) => {
            return format_only_outcome(src, opts);
        }
    };
    Ok(match analyze_parsed(&fset, &file, src, opts)? {
        ParsedOutcome::NeedsResolver => FormatOutcome::NeedsResolver,
        ParsedOutcome::Gofmt => {
            FormatOutcome::Formatted(gofmt_again(src, gofmt_parsed(&fset, &mut file)?)?)
        },
        // `src` parsed, so a parse error here is `reconstruct`'s.
        ParsedOutcome::Rewritten(dist) => {
            gofmt_twice(&dist).map_or(FormatOutcome::NeedsResolver, FormatOutcome::Formatted)
        },
    })
}

/// What goimports does to a file, decided from its parse without mutating it.
pub(crate) enum ParsedOutcome {
    /// Defer to the system binary (see [`FormatOutcome::NeedsResolver`]).
    NeedsResolver,
    /// The import block stays as written: goimports' answer is
    /// `gofmt(gofmt(src))` ([`gofmt_again`]), and the first of the two is
    /// [`go_format::source_parsed`] of the same parse.
    Gofmt,
    /// The rewritten source, still to be gofmt'd ([`gofmt_twice`]).
    Rewritten(Vec<u8>),
}

/// The part of [`format_inner_impl`] after the parse. Reads `file` against
/// `src` but does not rewrite it, so it can run on an AST shared with gci and
/// gofumpt (PERF_TASKS_V9 §V9-94) — provided it runs before anything
/// import-sorts that AST in place, since the import layout is read through
/// `file`'s positions.
///
/// `file` may come from a parse without `ALL_ERRORS` and with a different
/// file name or `FileSet` base: neither changes the tree of a file that parsed
/// cleanly, and every position here is looked up through `fset.file(..)`.
fn analyze_parsed(
    fset: &Arc<FileSet>,
    file: &guff::ast::File,
    src: &[u8],
    opts: &NativeOptions,
) -> Result<ParsedOutcome, AstFormatError> {
    let local = opts.local_prefixes.join(",");
    let filename = if opts.filename.is_empty() {
        "goimports.go"
    } else {
        opts.filename.as_str()
    };
    // Cheap names-only resolve: sets Ident.obj for locals without ObjDecl AST clones.
    parser_resolver::resolve_file_names_only(file);

    // cgo files (`import "C"`) carry a preamble comment bound to the C import
    // that goimports lays out specially; our textual reconstruction does not
    // reproduce it byte-for-byte. They are rare, so defer to the real binary
    // rather than risk a spurious "needs formatting" finding.
    if file.imports.iter().any(|i| i.path.value == C_IMPORT) {
        return Ok(ParsedOutcome::NeedsResolver);
    }

    let fixes = match fix::get_fixes(fset, file, filename, src)? {
        fix::FixesResult::Fixes(f) => f,
        // Third-party resolution not ported — signal Formatter to subprocess.
        fix::FixesResult::NeedsResolver => return Ok(ParsedOutcome::NeedsResolver),
    };

    let region = import_region(fset, file, src)?;
    let imps = arrange(collect_imps(fset, file, src)?, &fixes);

    if imps.is_empty() && !region.saw_import && region.c_chunks.is_empty() {
        // No imports to arrange — but goimports still *formats*, so the body
        // has to go through gofmt before we can call the file clean.
        return Ok(ParsedOutcome::Gofmt);
    }

    // No add/delete/rename: only rewrite when in-run sort order actually
    // changes, or multiple import decls still need merging. Otherwise keep
    // the source bytes (blank lines, orphan `#nosec` comments, etc.) —
    // matching system goimports when the import set is already correct.
    if fixes.is_empty() && imports_stay(file, &imps, &local) {
        return Ok(ParsedOutcome::Gofmt);
    }
    let adds = fixes.iter().any(|f| f.fix_type == ImportFixType::AddImport);
    if !can_reconstruct(file, adds) {
        return Ok(ParsedOutcome::NeedsResolver);
    }

    let dist = reconstruct(src, &region, &imps, &local);
    let dist = strip_cr(&dist);
    // The import rewrite may be a no-op, but `goimports` is `gofmt` plus
    // import fixing: a body that still needs gofmt makes the file unformatted
    // *for goimports too*, and upstream reports it under both names.
    //
    // This used to return `src` here and in the two exits above, on the
    // reasoning that "gofmt or gofumpt in the same run catches the body". They
    // do not always: with only `goimports` enabled the finding disappeared
    // entirely, and with both enabled golangci-lint still reports two — one per
    // formatter — which `issues.uniq-by-line: false` (what the compat tiers
    // set) makes visible. tailscale's `feature/acme/cert.go` is the shape: its
    // imports are already correct and one struct's comment column is not.
    //
    // The exits were a real saving (print/Source was about half of native
    // goimports CPU on prometheus), so the cost is measured in the PR rather
    // than assumed away.
    Ok(ParsedOutcome::Rewritten(dist))
}

/// [`analyze_parsed`] for the shared-parse path: `None` whenever the
/// standalone [`format_outcome`] would take a path other than a clean
/// analysis — an error, a parser bailout, or deferring to the system binary —
/// so the caller can run the standalone formatter and get exactly its answer.
pub(crate) fn analyze_shared(
    fset: &Arc<FileSet>,
    file: &guff::ast::File,
    src: &[u8],
    opts: &NativeOptions,
) -> Option<ParsedOutcome> {
    install_bailout_silencer();
    let _silence = BailoutSilence::new();
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        analyze_parsed(fset, file, src, opts)
    })) {
        Ok(Ok(ParsedOutcome::NeedsResolver)) | Ok(Err(_)) | Err(_) => None,
        Ok(Ok(o)) => Some(o),
    }
}

/// `go_format::source(src)` for the `src` that `file` was parsed from, without
/// parsing it a second time (PERF_TASKS_V9 §V9-36).
///
/// The two exits that leave the bytes alone used to hand `src` back to
/// `go_format::source`, which re-parses it and prints. `file` is already that
/// parse: [`PARSER_MODE`] differs from gofmt's only by `ALL_ERRORS`, which
/// changes how errors are *reported*, not the tree of a file that parsed
/// cleanly (`file` exists only if it did), and by `resolve_file_names_only`,
/// which sets `Ident.obj` — something neither `sort_imports` nor the printer
/// reads. The sibling files `fix::get_fixes` may have added to `fset` occupy
/// their own position ranges. The file name differs (`""` there, the real
/// name here), but gofmt's printer mode has no `SOURCE_POS` and looks
/// positions up without `//line` adjustment, so the name never reaches the
/// output. The re-parse was about 1.2% of the CPU of
/// prometheus `./...` with goimports enabled.
///
/// `file` is import-sorted in place; nothing reads it afterwards.
fn gofmt_parsed(fset: &Arc<FileSet>, file: &mut guff::ast::File) -> Result<Vec<u8>, AstFormatError> {
    Ok(go_format::source_parsed(fset, file)?)
}

/// Whether goimports leaves the import declarations as written, given that it
/// adds, deletes and renames nothing. It removes an empty `import ()`.
fn imports_stay(file: &guff::ast::File, imps: &[Imp], local: &str) -> bool {
    import_decls(file).all(|g| !g.specs.is_empty())
        && !import_runs_need_sort(imps, local)
        && !import_runs_need_group_blanks(imps, local)
        && !needs_import_decl_merge(file)
}

/// True when any blank-line run's specs are not already in goimports sort order.
fn import_runs_need_sort(imps: &[Imp], local: &str) -> bool {
    for &(s, e) in &detect_runs(imps) {
        let slice = &imps[s..e];
        // Adjacent out-of-order pair ⇒ needs sort (no allocation).
        if slice
            .windows(2)
            .any(|w| cmp_imp(local, &w[0], &w[1]) == Ordering::Greater)
        {
            return true;
        }
    }
    false
}

/// True when a run contains an import-group boundary, which `addImportSpaces`
/// would separate with a blank line.
///
/// A run is by definition a maximal span with no blank line in it, so a group
/// boundary inside one is always missing its separator. Without this the
/// "nothing to do" exit above fires on a block that is correctly *sorted* but
/// not correctly *spaced* — `"fmt"`, `"os"`, `"github.com/x/y"` in one block
/// came back unchanged, where goimports blanks before the third.
///
/// There is no converse to check: a blank line between two imports of the same
/// group is a run boundary the user wrote, and goimports preserves it rather
/// than closing it up — verified against the real binary, and already guarded
/// by `preserves_user_blank_line_within_group`. Writing this predicate
/// symmetrically would break that test.
fn import_runs_need_group_blanks(imps: &[Imp], local: &str) -> bool {
    detect_runs(imps).iter().any(|&(s, e)| {
        imps[s..e]
            .windows(2)
            .any(|w| import_group(local, &w[0].path) != import_group(local, &w[1].path))
    })
}

fn is_c_import_decl(gen: &guff::ast::GenDecl) -> bool {
    gen.specs
        .iter()
        .any(|s| matches!(s, Spec::ImportSpec(i) if i.path.value == C_IMPORT))
}

/// The file's leading `import` declarations.
fn import_decls(file: &guff::ast::File) -> impl Iterator<Item = &guff::ast::GenDecl> {
    file.decls.iter().map_while(|d| match d {
        Decl::GenDecl(g) if g.tok == Some(Token::IMPORT) => Some(g),
        _ => None,
    })
}

/// Whether [`reconstruct`] can rewrite the import declarations; if not, the
/// file is left to the system binary. `adds`: an import is to be added.
///
/// goimports moves the imports in the tree and go/printer then places the
/// comments by position. [`reconstruct`] works on text. It keeps what is above
/// the first declaration and what its specs carry, and copies an `import "C"`
/// along with its preamble, but it
/// - loses a comment that stands between declarations, or between `import` and
///   what is imported;
/// - keeps a comment above the first `import` above the whole block, which is
///   wrong when an `import` without parentheses gains company;
/// - writes the `"C"` declarations first, where goimports leaves them in place;
/// - repeats the other imports of a declaration that contains `"C"`.
///
/// Comments inside the parentheses that belong to no import are not checked.
fn can_reconstruct(file: &guff::ast::File, adds: bool) -> bool {
    let decls: Vec<&guff::ast::GenDecl> = import_decls(file).collect();
    let (Some(first), Some(last)) = (decls.first(), decls.last()) else {
        return true;
    };
    if decls.iter().any(|g| is_c_import_decl(g) && g.specs.len() > 1)
        || decls.iter().skip_while(|g| is_c_import_decl(g)).any(|g| is_c_import_decl(g))
    {
        return false;
    }
    if first.doc.is_some()
        && !first.lparen.is_valid()
        && !is_c_import_decl(first)
        && (adds || decls.len() > 1)
    {
        return false;
    }
    let decl_end = |g: &guff::ast::GenDecl| match g.specs.last() {
        _ if g.lparen.is_valid() => g.rparen,
        Some(Spec::ImportSpec(i)) => i.path.end(),
        _ => g.tok_pos,
    };
    let carried = |pos: Pos| {
        decls.iter().any(|g| {
            let doc = g.doc.as_ref().is_some_and(|d| d.pos() == pos);
            let trailing = g.specs.iter().any(|s| {
                matches!(s, Spec::ImportSpec(i) if i.comment.as_ref().is_some_and(|c| c.pos() == pos))
            });
            if is_c_import_decl(g) {
                return doc || trailing || (g.tok_pos < pos && pos < decl_end(g));
            }
            trailing || (!g.specs.is_empty() && g.lparen.is_valid() && g.lparen < pos && pos < g.rparen)
        })
    };
    file.comments
        .iter()
        .map(|c| c.pos())
        .filter(|&pos| first.tok_pos < pos && pos < decl_end(last))
        .all(carried)
}

/// goimports folds every non-C `import` decl into one parenthesized block.
fn needs_import_decl_merge(file: &guff::ast::File) -> bool {
    import_decls(file).filter(|g| !is_c_import_decl(g)).nth(1).is_some()
}

fn strip_cr(s: &[u8]) -> Vec<u8> {
    if !s.contains(&b'\r') {
        return s.to_vec();
    }
    s.iter().copied().filter(|&b| b != b'\r').collect()
}

fn bytes_eq_strip_cr(a: &[u8], b: &[u8]) -> bool {
    if a == b {
        return true;
    }
    if !a.contains(&b'\r') && !b.contains(&b'\r') {
        return false;
    }
    strip_cr(a) == strip_cr(b)
}

#[derive(Debug, Clone)]
struct Imp {
    name: String,
    path: String,
    /// Original source slice `[doc .. trailing-comment]`; `None` for synthetic
    /// adds. Used verbatim on emit so comments/aliases ride with the spec.
    src_range: Option<(usize, usize)>,
    /// Offset of the import path's end; `None` for synthetic adds. Used to
    /// detect blank lines *between* runs in the original source.
    end_off: Option<usize>,
    /// Line of the path start / path end (goimports run detection). For
    /// synthetic adds these are copied from the neighbour so the add joins the
    /// same run (mirrors `astutil.AddNamedImport` reusing the previous pos).
    pos_line: i64,
    end_line: i64,
    /// Offsets of the spec's head (its name, else its path) and of its path,
    /// for splicing a new name into `src_range`; `None` for synthetic adds.
    head_off: Option<(usize, usize)>,
    /// `name` was changed by a SetImportName fix and must replace the source
    /// spelling between `head_off.0` and `head_off.1`.
    renamed: bool,
}

/// Apply the computed fixes to `imps` (source order) and return the arranged
/// list, mirroring `golang.org/x/tools/internal/imports` apply order: deletes
/// first, then adds placed via `astutil.AddNamedImport`. Run detection and
/// per-run sorting happen later in [`reconstruct`].
fn arrange(mut imps: Vec<Imp>, fixes: &[ImportFix]) -> Vec<Imp> {
    for fix in fixes {
        match fix.fix_type {
            ImportFixType::DeleteImport => {
                imps.retain(|imp| {
                    // Blank/dot imports are never in fix lists; match named ones.
                    !(imp.path == fix.stmt.import_path && imp.name == fix.stmt.name)
                });
            }
            ImportFixType::SetImportName => {
                // Produced by `ensure_embed_import` (an unused `"embed"` kept
                // as `_`). Upstream's `apply` only swaps `spec.Name`, so the
                // spec's doc and trailing comment survive: keep `src_range`
                // and splice the new name in at emit time (`imp_bytes`).
                for imp in imps.iter_mut() {
                    if imp.path == fix.stmt.import_path {
                        imp.name = fix.stmt.name.clone();
                        if imp.head_off.is_some() {
                            imp.renamed = true;
                        } else {
                            imp.src_range = None;
                            imp.end_off = None;
                        }
                    }
                }
            }
            ImportFixType::AddImport => {}
        }
    }
    for fix in fixes {
        if fix.fix_type != ImportFixType::AddImport {
            continue;
        }
        let (name, path) = (fix.stmt.name.clone(), fix.stmt.import_path.clone());
        if imps.iter().any(|i| i.path == path && i.name == name) {
            continue;
        }
        place_import(&mut imps, name, path);
    }
    imps
}

/// Port of `astutil.AddNamedImport`'s insertion heuristic: insert after the
/// import with the longest shared path prefix and adopt its line so the sorter
/// treats the new spec as part of the same run/block.
fn place_import(v: &mut Vec<Imp>, name: String, path: String) {
    let is_third_party = path.contains('.');
    let mut best: i64 = -1;
    let mut imp_index: i64 = -1;
    let mut seen_third_party = false;
    for (j, s) in v.iter().enumerate() {
        let n = match_len(&s.path, &path) as i64;
        if n > best || (best == 0 && !seen_third_party && is_third_party) {
            best = n;
            imp_index = j as i64;
        }
        seen_third_party = seen_third_party || s.path.contains('.');
    }
    let insert_at = if imp_index >= 0 {
        imp_index as usize + 1
    } else {
        0
    };
    let (pos_line, end_line) = if v.is_empty() {
        (1, 1)
    } else {
        let refi = insert_at.saturating_sub(1);
        (v[refi].pos_line, v[refi].pos_line)
    };
    v.insert(
        insert_at,
        Imp {
            name,
            path,
            src_range: None,
            end_off: None,
            pos_line,
            end_line,
            head_off: None,
            renamed: false,
        },
    );
}

/// `astutil.matchLen`: number of shared path segments (counted by `/`) in the
/// common byte prefix of `x` and `y`.
fn match_len(x: &str, y: &str) -> usize {
    let (xb, yb) = (x.as_bytes(), y.as_bytes());
    let mut n = 0;
    let mut i = 0;
    while i < xb.len() && i < yb.len() && xb[i] == yb[i] {
        if xb[i] == b'/' {
            n += 1;
        }
        i += 1;
    }
    n
}

/// True if `s` contains a blank line (a newline followed by only whitespace and
/// then another newline). Used to decide whether an inter-run separator in the
/// source was a real blank line (preserved) or just a comment (rides with its
/// spec).
fn has_blank_line(s: &[u8]) -> bool {
    let mut newlines = 0;
    for &b in s {
        match b {
            b'\n' => {
                newlines += 1;
                if newlines >= 2 {
                    return true;
                }
            }
            b' ' | b'\t' | b'\r' => {}
            _ => newlines = 0,
        }
    }
    false
}

#[derive(Debug)]
struct ImportRegion {
    head_end: usize,
    tail_start: usize,
    c_chunks: Vec<(usize, usize)>,
    saw_import: bool,
    /// True if any non-C import GenDecl used parentheses (keep even for 1 spec).
    had_paren: bool,
}

fn import_region(
    fset: &FileSet,
    file: &guff::ast::File,
    src: &[u8],
) -> Result<ImportRegion, AstFormatError> {
    let f = fset
        .file(file.package)
        .ok_or_else(|| io_err("missing file in FileSet".into()))?;

    let mut head_end = 0usize;
    let mut tail_start = 0usize;
    let mut c_chunks = Vec::new();
    let mut saw_import = false;
    let mut had_paren = false;

    for decl in &file.decls {
        let Decl::GenDecl(gen) = decl else {
            break;
        };
        if gen.tok != Some(Token::IMPORT) {
            break;
        }
        saw_import = true;

        let is_c = gen
            .specs
            .iter()
            .any(|s| matches!(s, Spec::ImportSpec(i) if i.path.value == C_IMPORT));

        if gen.lparen != NO_POS {
            // Parentheses around non-C imports (or mixed); track for emit.
            if !is_c || gen.specs.len() > 1 {
                had_paren = true;
            }
        }

        if head_end == 0 {
            if is_c {
                if let Some(doc) = &gen.doc {
                    head_end = pos_start(&f, doc.pos());
                } else {
                    head_end = pos_start(&f, gen.tok_pos);
                }
            } else {
                head_end = pos_start(&f, gen.tok_pos);
            }
        }
        // For a non-parenthesized import, `decl.end()` stops at the path and
        // excludes a trailing line comment (`import _ "x" // note`). The paren
        // form's rparen already covers it. Extend past that comment so it is
        // not duplicated between the emitted spec bytes and the copied tail.
        let mut decl_end = decl.end();
        if let Some(Spec::ImportSpec(last)) = gen.specs.last() {
            if let Some(cg) = &last.comment {
                if f.offset(cg.end()) > f.offset(decl_end) {
                    decl_end = cg.end();
                }
            }
        }
        tail_start = pos_gci_end(&f, decl_end, src.len());

        if is_c {
            let start = if let Some(doc) = &gen.doc {
                pos_start(&f, doc.pos())
            } else {
                pos_start(&f, gen.tok_pos)
            };
            let end = pos_gci_end(&f, decl_end, src.len());
            c_chunks.push((start, end));
        }
    }

    if !saw_import {
        head_end = pos_gci_end(&f, file.name.end(), src.len());
        if head_end < src.len() && src[head_end] == b'\n' {
            head_end += 1;
        }
        tail_start = head_end;
        while tail_start < src.len() && (src[tail_start] == b'\n' || src[tail_start] == b'\r') {
            tail_start += 1;
        }
    }

    Ok(ImportRegion {
        head_end,
        tail_start,
        c_chunks,
        saw_import,
        had_paren,
    })
}

fn collect_imps(
    fset: &FileSet,
    file: &guff::ast::File,
    src: &[u8],
) -> Result<Vec<Imp>, AstFormatError> {
    let f = fset
        .file(file.package)
        .ok_or_else(|| io_err("missing file in FileSet".into()))?;

    // `mergeImports` folds every non-C import decl into the first one,
    // repositioning the moved specs onto the first decl's line. That collapses
    // their original blank-line runs — only the first decl's runs survive. Find
    // that first decl so merged specs adopt its line for run detection.
    let mut first_decl_idx: Option<usize> = None;
    let mut merge_line: i64 = 1;
    for (di, decl) in file.decls.iter().enumerate() {
        let Decl::GenDecl(gen) = decl else { break };
        if gen.tok != Some(Token::IMPORT) {
            break;
        }
        let is_c = gen
            .specs
            .iter()
            .any(|s| matches!(s, Spec::ImportSpec(i) if i.path.value == C_IMPORT));
        if !is_c {
            first_decl_idx = Some(di);
            merge_line = f.line(gen.tok_pos);
            break;
        }
    }

    let mut imps = Vec::new();
    // Per spec: how far orphan comments may be absorbed — the decl's `)`.
    let mut decl_ends = Vec::new();
    for (di, decl) in file.decls.iter().enumerate() {
        let Decl::GenDecl(gen) = decl else {
            break;
        };
        if gen.tok != Some(Token::IMPORT) {
            break;
        }
        for spec in &gen.specs {
            let Spec::ImportSpec(imp) = spec else {
                continue;
            };
            if imp.path.value == C_IMPORT {
                continue;
            }
            let (start, end, name) = import_range(&f, imp, src.len());
            // A parenthesized block owns everything up to its `)`. The *last*
            // unparenthesized `import "x"` owns nothing past its own line: the
            // next `//` line after it belongs to whatever follows (a
            // `//go:embed`, a declaration's doc) and stays in the tail, so
            // absorbing it duplicated that comment into the rewritten import
            // block. An unparenthesized decl followed by another import decl
            // keeps absorbing up to the next spec — that gap is not copied by
            // anything else, and goimports keeps the comment.
            decl_ends.push((
                di,
                if gen.lparen != NO_POS {
                    pos_start(&f, gen.rparen)
                } else {
                    end
                },
            ));
            // Run detection uses the path line (matches both sortImports' Pos/End
            // and astutil.Imports' ValuePos gaps). Specs merged from a later decl
            // adopt the first decl's line so they never open a spurious run.
            let (pos_line, end_line) = if Some(di) == first_decl_idx {
                (f.line(imp.path.value_pos), f.line(imp.path.end()))
            } else {
                (merge_line, merge_line)
            };
            imps.push(Imp {
                name,
                path: trim_quotes(&imp.path.value),
                src_range: Some((start, end)),
                end_off: Some(f.offset(imp.path.end()) as usize),
                pos_line,
                end_line,
                head_off: Some((
                    imp.name.as_ref().map_or_else(
                        || pos_start(&f, imp.path.value_pos),
                        |n| pos_start(&f, n.pos()),
                    ),
                    pos_start(&f, imp.path.value_pos),
                )),
                renamed: false,
            });
        }
    }
    let last_decl = decl_ends.last().map(|&(di, _)| di);
    let decl_ends: Vec<usize> = decl_ends
        .into_iter()
        .map(|(di, end)| if Some(di) == last_decl { end } else { usize::MAX })
        .collect();
    absorb_orphan_line_comments(src, &mut imps, &decl_ends);
    Ok(imps)
}

/// Fold free-floating `//` comments that sit on the lines after an import
/// spec (before the next spec / blank-line gap) into that spec's `src_range`.
///
/// go/parser leaves these on `File.comments` rather than `ImportSpec.comment`
/// when they are not same-line. System goimports keeps them; without this,
/// reconstruct drops grafana-style `#nosec` notes inside the import block.
fn absorb_orphan_line_comments(src: &[u8], imps: &mut [Imp], decl_ends: &[usize]) {
    for i in 0..imps.len() {
        let Some((start, mut end)) = imps[i].src_range else {
            continue;
        };
        let limit = imps
            .get(i + 1)
            .and_then(|n| n.src_range.map(|(s, _)| s))
            .unwrap_or(src.len())
            .min(decl_ends.get(i).copied().unwrap_or(src.len()));
        end = extend_through_line_comments(src, end, limit);
        imps[i].src_range = Some((start, end));
    }
}

fn extend_through_line_comments(src: &[u8], mut end: usize, limit: usize) -> usize {
    let limit = limit.min(src.len());
    while end < limit {
        // Skip spaces/tabs on the current line remainder.
        while end < limit && (src[end] == b' ' || src[end] == b'\t') {
            end += 1;
        }
        if end >= limit {
            break;
        }
        if src[end] == b'\r' {
            end += 1;
            continue;
        }
        if src[end] == b'\n' {
            // Peek whether the next non-empty content is a line comment.
            let mut j = end + 1;
            while j < limit && (src[j] == b' ' || src[j] == b'\t') {
                j += 1;
            }
            if j + 1 < limit && src[j] == b'/' && src[j + 1] == b'/' {
                // Absorb newline + comment through end-of-line.
                end = j + 2;
                while end < limit && src[end] != b'\n' {
                    if src[end] == b'\r' {
                        end += 1;
                        continue;
                    }
                    end += 1;
                }
                continue;
            }
            // Blank line or next spec — stop (keep `end` before this newline
            // so inter-run blank detection still sees the gap).
            break;
        }
        if end + 1 < limit && src[end] == b'/' && src[end + 1] == b'/' {
            end += 2;
            while end < limit && src[end] != b'\n' {
                if src[end] == b'\r' {
                    end += 1;
                    continue;
                }
                end += 1;
            }
            continue;
        }
        break;
    }
    end
}

fn import_range(
    file: &guff::File,
    imp: &guff::ast::ImportSpec,
    src_len: usize,
) -> (usize, usize, String) {
    let start = if let Some(doc) = &imp.doc {
        pos_start(file, doc.pos())
    } else if let Some(name) = &imp.name {
        pos_start(file, name.pos())
    } else {
        pos_start(file, imp.path.value_pos)
    };
    let name = imp
        .name
        .as_ref()
        .map(|n| n.name.clone())
        .unwrap_or_default();
    let end = if let Some(cg) = &imp.comment {
        pos_gci_end(file, cg.end(), src_len)
    } else {
        pos_gci_end(file, imp.path.end(), src_len)
    };
    (start, end, name)
}

fn io_err(msg: String) -> AstFormatError {
    AstFormatError::Io(std::io::Error::new(std::io::ErrorKind::InvalidInput, msg))
}

fn trim_quotes(v: &str) -> String {
    v.trim_matches('"').to_string()
}

fn pos_start(file: &guff::File, pos: Pos) -> usize {
    file.offset(pos) as usize
}

fn pos_gci_end(file: &guff::File, pos: Pos, src_len: usize) -> usize {
    (file.offset(pos) as usize + 1).min(src_len)
}

/// Port of `golang.org/x/tools/internal/imports.importGroup`.
pub(crate) fn import_group(local_prefix: &str, import_path: &str) -> i32 {
    if !local_prefix.is_empty() {
        for p in local_prefix.split(',') {
            // As upstream: a blank after the comma is part of the prefix, and
            // the empty one in `a,` is a prefix of everything.
            if import_path.starts_with(p) || p.trim_end_matches('/') == import_path {
                return 3;
            }
        }
    }
    if import_path.starts_with("appengine") {
        return 2;
    }
    let first = import_path.split('/').next().unwrap_or("");
    if first.contains('.') {
        return 1;
    }
    0
}

fn cmp_imp(local: &str, a: &Imp, b: &Imp) -> Ordering {
    // Blank imports sort with their path group; Go keeps them in the block.
    let ga = import_group(local, &a.path);
    let gb = import_group(local, &b.path);
    match ga.cmp(&gb) {
        Ordering::Equal => {}
        o => return o,
    }
    match a.path.cmp(&b.path) {
        Ordering::Equal => {}
        o => return o,
    }
    a.name.cmp(&b.name)
}

/// Contiguous source-order specs with no blank-line gap between them —
/// goimports' unit of sorting (`sortImports`) and of group-blank insertion
/// (`astutil.Imports` + `addImportSpaces`). Blank lines *between* runs are the
/// user's and are preserved verbatim; blanks *within* a run are removed and
/// re-inserted at import-group boundaries.
fn detect_runs(imps: &[Imp]) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    if imps.is_empty() {
        return runs;
    }
    let mut start = 0;
    for j in 1..imps.len() {
        if imps[j].pos_line > 1 + imps[j - 1].end_line {
            runs.push((start, j));
            start = j;
        }
    }
    runs.push((start, imps.len()));
    runs
}

/// Source byte span `[min start .. max path-end]` of a run's *real* specs
/// (synthetic adds contribute nothing). Order-independent, so it survives the
/// in-run sort. Used to inspect the original inter-run separator.
fn run_span(src_ranges: &[Imp], run: (usize, usize)) -> (Option<usize>, Option<usize>) {
    let mut start: Option<usize> = None;
    let mut end: Option<usize> = None;
    for imp in &src_ranges[run.0..run.1] {
        if let Some((s, _)) = imp.src_range {
            start = Some(start.map_or(s, |v: usize| v.min(s)));
        }
        if let Some(e) = imp.end_off {
            end = Some(end.map_or(e, |v: usize| v.max(e)));
        }
    }
    (start, end)
}

fn reconstruct(src: &[u8], region: &ImportRegion, imps: &[Imp], local: &str) -> Vec<u8> {
    // Detect runs on source order, then sort *within* each run only.
    let runs = detect_runs(imps);
    let mut ordered: Vec<Imp> = imps.to_vec();
    for &(s, e) in &runs {
        ordered[s..e].sort_by(|a, b| cmp_imp(local, a, b));
    }

    let mut head = src[..region.head_end.min(src.len())].to_vec();

    for &(cs, ce) in &region.c_chunks {
        let cs = cs.min(src.len());
        let ce = ce.min(src.len()).max(cs);
        if cs >= region.head_end {
            head.extend_from_slice(&src[cs..ce]);
            if !head.ends_with(b"\n") {
                head.push(b'\n');
            }
            // The printer keeps a blank line between two imports.
            let gap = src[ce..].iter().take_while(|b| b.is_ascii_whitespace());
            let newlines = gap.filter(|&&b| b == b'\n').count();
            if newlines + usize::from(src[cs..ce].ends_with(b"\n")) > 1 {
                head.push(b'\n');
            }
        }
    }

    let use_paren = ordered.len() > 1 || (ordered.len() == 1 && region.had_paren);

    let mut body: Vec<u8> = Vec::new();
    if !ordered.is_empty() {
        // When imports already existed, `head` ends at the original `import`
        // keyword — keep whatever spacing/comments preceded it. Only when we
        // are inserting a brand-new import block after `package` do we force
        // a blank line.
        if !region.saw_import {
            ensure_blank_line_before_import(&mut head);
        } else if !head.ends_with(b"\n") {
            head.push(b'\n');
        }
        if use_paren {
            head.extend_from_slice(b"import (");
            head.push(b'\n');
            for (ri, &run) in runs.iter().enumerate() {
                if ri > 0 {
                    // Inter-run separator: emit a blank line only if the source
                    // had one (a bare comment between runs rides with its spec
                    // and needs no synthesized blank).
                    let prev = runs[ri - 1];
                    let (_, prev_end) = run_span(&ordered, prev);
                    let (cur_start, _) = run_span(&ordered, run);
                    let blank = match (prev_end, cur_start) {
                        (Some(pe), Some(cs)) if cs >= pe => {
                            has_blank_line(&src[pe..cs.min(src.len())])
                        }
                        // Synthetic edge (no real spec): fall back to group.
                        _ => {
                            import_group(local, &ordered[prev.1 - 1].path)
                                != import_group(local, &ordered[run.0].path)
                        }
                    };
                    if blank {
                        body.push(b'\n');
                    }
                }
                // Within a run: sort order set above; insert a blank at each
                // import-group change (addImportSpaces).
                let mut first = true;
                let mut last_group = -1i32;
                for imp in &ordered[run.0..run.1] {
                    let g = import_group(local, &imp.path);
                    if !first && g != last_group {
                        body.push(b'\n');
                    }
                    body.push(b'\t');
                    body.extend_from_slice(&imp_bytes(src, imp));
                    body.push(b'\n');
                    first = false;
                    last_group = g;
                }
            }
            body.push(b')');
            body.push(b'\n');
        } else {
            head.extend_from_slice(b"import ");
            body.extend_from_slice(&imp_bytes(src, &ordered[0]));
            body.push(b'\n');
        }
    }

    let imps = &ordered;
    let tail_start = region.tail_start.min(src.len());
    let mut dist = Vec::with_capacity(head.len() + body.len() + src.len() - tail_start + 2);
    dist.extend_from_slice(&head);
    dist.extend_from_slice(&body);
    if !imps.is_empty() && !body.is_empty() {
        let tail = &src[tail_start..];
        if !tail.is_empty() && !tail.starts_with(b"\n") && !dist.ends_with(b"\n\n") {
            dist.push(b'\n');
        }
    }
    dist.extend_from_slice(&src[tail_start..]);
    dist
}

fn ensure_blank_line_before_import(head: &mut Vec<u8>) {
    if !head.ends_with(b"\n") {
        head.push(b'\n');
    }
    if head.len() < 2 || head[head.len() - 2] != b'\n' {
        head.push(b'\n');
    }
}

fn imp_bytes(src: &[u8], imp: &Imp) -> Vec<u8> {
    if let Some((start, end)) = imp.src_range {
        let start = start.min(src.len());
        let end = end.min(src.len()).max(start);
        // import_range end often lands past the trailing newline; strip so the
        // caller can emit a single `\n` without creating blank lines.
        //
        // The tab matters as much as the newline. A spec that is not the last
        // one in its block records a range ending `"fmt"\n\t` — the newline
        // plus the *next* line's indentation. Stopping at `\n`/`\r` alone left
        // the loop looking at the tab on its first step, so it never removed
        // the newline either, and the caller's own `\n` then closed a line
        // holding one tab. go/printer trims that to empty, which is why the
        // symptom was a blank line appearing between two imports of the same
        // group (compat/fmt goimports cases).
        let mut slice = &src[start..end];
        while matches!(slice.last(), Some(b'\n' | b'\r' | b'\t' | b' ')) {
            slice = &slice[..slice.len() - 1];
        }
        if let (true, Some((head, path))) = (imp.renamed, imp.head_off) {
            if start <= head && head <= path && path <= start + slice.len() {
                let mut out = slice[..head - start].to_vec();
                if !imp.name.is_empty() {
                    out.extend_from_slice(imp.name.as_bytes());
                    out.push(b' ');
                }
                out.extend_from_slice(&slice[path - start..]);
                return out;
            }
        }
        return slice.to_vec();
    }
    let mut out = Vec::new();
    if !imp.name.is_empty() {
        out.extend_from_slice(imp.name.as_bytes());
        out.push(b' ');
    }
    out.push(b'"');
    out.extend_from_slice(imp.path.as_bytes());
    out.push(b'"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(local: &str, filename: &str) -> NativeOptions {
        NativeOptions {
            local_prefixes: if local.is_empty() {
                vec![]
            } else {
                vec![local.into()]
            },
            filename: filename.into(),
            ..Default::default()
        }
    }

    #[test]
    fn groups_local_after_third_party() {
        let src = br#"package p

import (
	"github.com/org/project/pkg"
	"github.com/foo/bar"
	"fmt"
)

func f() {
	fmt.Println()
	_ = bar.X
	_ = pkg.Y
}
"#;
        let out = format(src, &opts("github.com/org/project", "p.go")).unwrap();
        let s = String::from_utf8(out).unwrap();
        let fmt_pos = s.find("\"fmt\"").unwrap();
        let bar_pos = s.find("\"github.com/foo/bar\"").unwrap();
        let pkg_pos = s.find("\"github.com/org/project/pkg\"").unwrap();
        assert!(fmt_pos < bar_pos && bar_pos < pkg_pos, "got:\n{s}");
    }

    /// Helper: the import block of the formatted output, with tabs kept so a
    /// stray blank line is visible.
    fn import_block(src: &[u8], local: &str) -> String {
        let out = format(src, &opts(local, "p.go")).unwrap();
        let s = String::from_utf8(out).unwrap();
        let start = s.find("import (").expect("paren import block");
        let end = s[start..].find("\n)").expect("block close") + start + 2;
        s[start..end].to_string()
    }

    /// goimports is **gofmt plus import fixing**, so a file whose imports are
    /// already correct is still unformatted when its body is.
    ///
    /// guff used to return the source bytes unchanged from three exits — no
    /// imports at all, nothing to sort, and an import rewrite that came out
    /// byte-identical — on the reasoning that "gofmt or gofumpt in the same run
    /// reports the body". They do not always: with only `goimports` enabled the
    /// finding vanished, and with both enabled golangci-lint reports **two**,
    /// one per formatter, which `issues.uniq-by-line: false` makes visible.
    /// tailscale's `feature/acme/cert.go` is the shape — correct imports, one
    /// struct whose comment column is a space short.
    #[test]
    fn a_body_that_needs_gofmt_is_unformatted_for_goimports_too() {
        // Imports already correct and sorted; the struct's comments are not
        // aligned to the widest field.
        let src = br#"package p

import "strings"

type args struct {
	cs   string            // one
	opts []strings.Builder // two
	n    int              // three
}
"#;
        let out = format(src, &opts("", "p.go")).unwrap();
        assert_ne!(
            out.as_slice(),
            src.as_slice(),
            "a body needing gofmt must not come back unchanged"
        );
        assert!(
            String::from_utf8(out).unwrap().contains("n    int               // three"),
            "the comment column should be widened to the longest field"
        );

        // A file with no imports at all takes a different exit, and must
        // behave the same way.
        let noimports = br#"package p

type args struct {
	cs   string // one
	opts int    // two
	n    int   // three
}
"#;
        let out = format(noimports, &opts("", "p.go")).unwrap();
        assert_ne!(out.as_slice(), noimports.as_slice(), "no-import exit");

        // And an already-formatted file is still returned unchanged.
        let clean = br#"package p

import "strings"

var _ = strings.TrimSpace
"#;
        assert_eq!(
            format(clean, &opts("", "p.go")).unwrap().as_slice(),
            clean.as_slice(),
            "a clean file must stay byte-identical"
        );
    }

    /// The two exits that keep the import block print the AST `format_inner_impl`
    /// already parsed (`gofmt_parsed`) instead of re-parsing `src`, and then
    /// format once more. The output must be `go_format::source` applied twice
    /// across the shapes where a second parse could differ: CRLF line endings,
    /// `//line` directives, comments in and around the import block, a file
    /// with no imports, a cgo-free `import ()`, and bodies that need gofmt.
    #[test]
    fn unchanged_import_exits_print_like_go_format_source_twice() {
        let cases: &[&[u8]] = &[
            // Imports correct, body needs gofmt.
            b"package p\n\nimport \"strings\"\n\ntype a struct {\n\tx  int // one\n\tyy strings.Builder // two\n}\n",
            // No imports, body needs gofmt.
            b"package p\n\nfunc f( ) {\nx:=1\n_ = x\n}\n",
            // CRLF everywhere, including inside comments.
            b"package p\r\n\r\n// doc\r\nimport \"strings\"\r\n\r\n/* block\r\n comment */\r\nvar _ = strings.TrimSpace\r\n",
            // `//line` directives move reported positions, not the printed ones.
            b"package p\n\nimport \"strings\"\n\n//line other.go:100\nvar _ = strings.TrimSpace\n\n//line :7:3\nfunc f() {   }\n",
            // Comments in the import block and a grouped, sorted block.
            b"package p\n\nimport (\n\t// c1\n\t\"fmt\"    // trailing\n\t\"strings\"\n)\n\nvar _ = fmt.Sprint\nvar _ = strings.TrimSpace\n",
            // The second print differs from the first.
            b"package p\n\nvar x = [ // c\n]int{1, 2}\n",
            // Already gofmt-clean.
            b"package p\n\nimport \"strings\"\n\nvar _ = strings.TrimSpace\n",
        ];
        for (i, src) in cases.iter().enumerate() {
            let want = go_format::source(&go_format::source(src).unwrap()).unwrap();
            let got = format(src, &opts("", "p.go")).unwrap();
            assert_eq!(
                String::from_utf8_lossy(&got),
                String::from_utf8_lossy(&want),
                "case {i}"
            );
        }
    }

    /// A comment between import declarations, or above a lone `import`, stays
    /// where it is when goimports moves the import, which only the system binary
    /// reproduces. Rewriting the text natively deleted such a comment or moved it
    /// along.
    #[test]
    fn comment_between_imports_is_left_to_the_system_binary() {
        let merged = "package a\n\n// one\nimport _ \"image/png\"\n\n/* two */\nimport _ \"image/gif\"\n";
        let added = "package a\n\n// doc\nimport \"os\"\n\nvar _ = fmt.Sprint(os.Args)\n";
        let block = "package a\n\nimport (\n\t_ \"image/png\"\n)\n\n// two\nimport (\n\t_ \"image/gif\"\n)\n";
        let detached = block.replace("// two\n", "// two\n\n");
        let after = block.replace("\n// two\n", "// two\n");
        let inside = "package a\n\nimport \"os\"\nimport /* c */ \"fmt\"\n\nvar _ = fmt.Sprint(os.Args)\n";
        // With no system binary the imports stay as written; an error here would
        // end the whole run.
        for src in [merged, added, block, &detached, &after] {
            let got = format_only(src.as_bytes(), &opts("", "p.go")).unwrap();
            assert_eq!(got, go_format::source(src.as_bytes()).unwrap());
        }
        for src in [merged, added, block, &detached, &after, inside] {
            let got = format_outcome(src.as_bytes(), &opts("", "p.go")).unwrap();
            assert!(matches!(got, FormatOutcome::NeedsResolver), "{src}");
        }
        // Nothing to move: the comment is printed where it stands.
        let kept = "package a\n\n// doc\nimport \"os\"\n\nvar _ = os.Args\n";
        assert_eq!(format(kept.as_bytes(), &opts("", "p.go")).unwrap(), kept.as_bytes());
    }

    /// A change to a lone import that leaves it alone in its place keeps the
    /// comment above it, so it needs no binary.
    #[test]
    fn documented_lone_import_is_renamed_or_removed_natively() {
        for (src, want) in [
            (
                "package p\n\n// doc\nimport \"embed\"\n\n//go:embed x.txt\nvar s string\n",
                "package p\n\n// doc\nimport _ \"embed\"\n\n//go:embed x.txt\nvar s string\n",
            ),
            ("package p\n\n// doc\nimport \"os\"\n\nvar x = 1\n", "package p\n\n// doc\n\nvar x = 1\n"),
        ] {
            let got = format(src.as_bytes(), &opts("", "p.go")).unwrap();
            assert_eq!(String::from_utf8_lossy(&got), want);
        }
    }

    #[test]
    fn empty_import_declaration_is_removed() {
        let src = b"package p\n\nimport ()\n\nvar x = 1\n";
        let want = "package p\n\nvar x = 1\n";
        assert_eq!(String::from_utf8_lossy(&format(src, &opts("", "p.go")).unwrap()), want);
        assert_eq!(String::from_utf8_lossy(&format_only(src, &opts("", "p.go")).unwrap()), want);
    }

    /// `format_only` is what a cgo file gets when there is no `goimports`
    /// binary. The preamble is a comment above an `import` without parentheses,
    /// but goimports never moves that import. Expected output measured with
    /// `imports.Process` and `FormatOnly`, except where noted.
    #[test]
    fn format_only_keeps_cgo_imports() {
        let c = "/*\n#include <stdlib.h>\n*/\nimport \"C\"\n";
        let unchanged = [
            format!("package a\n\n{c}\nfunc F() {{ C.free(nil) }}\n"),
            format!("package a\n\n{c}\nimport \"os\"\n\nvar _ = os.Args\n"),
            // The "C" declaration stays below an import that precedes it.
            format!("package a\n\nimport \"os\"\n\n{c}\nvar _ = os.Args\n"),
            format!("package a\n\nimport (\n\t\"fmt\"\n\t\"os\"\n)\n\n{c}\nvar _ = fmt.Sprint(os.Args)\n"),
            // goimports puts a blank line between these two; here they stay.
            format!("package a\n\nimport (\n\t\"fmt\"\n\t\"golang.org/x/y\"\n)\n\n{c}\nvar _ = fmt.Sprint(y.Z)\n"),
        ];
        for src in &unchanged {
            let got = format_only(src.as_bytes(), &opts("", "p.go")).unwrap();
            assert_eq!(String::from_utf8_lossy(&got), *src);
        }
        // A declaration that contains "C" is not written twice, and a comment
        // whose text the scanner shortened (CRLF) does not become an error.
        let block = "package a\n\nimport (\n\t\"C\"\n\n\t\"fmt\"\n\n\t\"golang.org/x/y\"\n)\n\nvar _ = fmt.Sprint(y.Z)\n";
        let got = format_only(block.as_bytes(), &opts("", "p.go")).unwrap();
        assert_eq!(String::from_utf8_lossy(&got), block);
        let crlf = "package a\r\n\r\nimport \"C\" /* a\r\n b\r\n c */\r\n\r\nimport (\r\n\t\"fmt\"\r\n\t\"golang.org/x/y\"\r\n)\r\n";
        assert!(format_only(crlf.as_bytes(), &opts("", "p.go")).is_ok());
        let src = format!("package a\n\n{c}\nimport (\n\t\"fmt\"\n\t\"golang.org/x/y\"\n)\n\nvar _ = fmt.Sprint(y.Z)\n");
        let got = format_only(src.as_bytes(), &opts("", "p.go")).unwrap();
        let want = src.replace("\t\"golang.org", "\n\t\"golang.org");
        assert_eq!(String::from_utf8_lossy(&got), want);
    }

    /// `addImportSpaces`: goimports always separates import groups, even when
    /// the specs are already in sort order. guff used to short-circuit on
    /// "already sorted" and skip the rewrite, leaving no blank line at all.
    #[test]
    fn group_blank_is_added_to_an_already_sorted_block() {
        let src = br#"package p

import (
	"fmt"
	"os"
	"github.com/x/y"
)

func f() { fmt.Println(os.Args, y.Z) }
"#;
        assert_eq!(
            import_block(src, ""),
            "import (\n\t\"fmt\"\n\t\"os\"\n\n\t\"github.com/x/y\"\n)"
        );
    }

    /// The same, with only two specs — the smallest shape that needs a
    /// separator but no reordering.
    #[test]
    fn group_blank_is_added_between_two_sorted_specs() {
        let src = br#"package p

import (
	"fmt"
	"github.com/x/y"
)

func f() { fmt.Println(y.Z) }
"#;
        assert_eq!(
            import_block(src, ""),
            "import (\n\t\"fmt\"\n\n\t\"github.com/x/y\"\n)"
        );
    }

    /// Three standard-library imports, one block, out of order. Every one of
    /// them is `import_group` 0, so no separator belongs anywhere — the blank
    /// line guff used to emit here came from a spec's recorded range carrying
    /// its own `\n\t`, not from the group logic.
    #[test]
    fn sorting_three_same_group_specs_adds_no_blank() {
        let src = br#"package p

import (
	"fmt"
	"os"
	"bytes"
)

func f() { fmt.Println(os.Args, bytes.MinRead) }
"#;
        assert_eq!(
            import_block(src, ""),
            "import (\n\t\"bytes\"\n\t\"fmt\"\n\t\"os\"\n)"
        );
    }

    /// The same defect with a reorder that also crosses a group boundary: one
    /// separator, before the third-party import, and nothing between `fmt`
    /// and `os`.
    #[test]
    fn sorting_across_a_group_boundary_adds_exactly_one_blank() {
        let src = br#"package p

import (
	"fmt"
	"github.com/x/y"
	"os"
)

func f() { fmt.Println(os.Args, y.Z) }
"#;
        assert_eq!(
            import_block(src, ""),
            "import (\n\t\"fmt\"\n\t\"os\"\n\n\t\"github.com/x/y\"\n)"
        );
    }

    /// Already correct: sorted and separated. This is the shape every corpus
    /// on disk is in, which is why `regress/fmt_diff.py --formatter goimports`
    /// was green through both defects above.
    #[test]
    fn an_already_grouped_block_is_left_alone() {
        let src = br#"package p

import (
	"fmt"
	"os"

	"github.com/x/y"
)

func f() { fmt.Println(os.Args, y.Z) }
"#;
        assert_eq!(
            import_block(src, ""),
            "import (\n\t\"fmt\"\n\t\"os\"\n\n\t\"github.com/x/y\"\n)"
        );
    }

    #[test]
    fn deletes_unused_import_keeps_paren() {
        let src = br#"package pkg

import (
	"fmt"
	"os"
)

func F() {
	fmt.Println("hi")
}
"#;
        let out = format(src, &opts("", "a.go")).unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(s.contains("import (\n\t\"fmt\"\n)"), "got:\n{s}");
        assert!(!s.contains("\"os\""), "got:\n{s}");
    }

    #[test]
    fn adds_stdlib_import() {
        let src = br#"package pkg

func F() {
	fmt.Println("hi")
}
"#;
        let out = format(src, &opts("", "a.go")).unwrap();
        let s = String::from_utf8(out).unwrap();
        assert_eq!(
            s,
            "package pkg\n\nimport \"fmt\"\n\nfunc F() {\n\tfmt.Println(\"hi\")\n}\n"
        );
    }

    #[test]
    fn keeps_blank_imports() {
        let src = br#"package pkg

import (
	"fmt"
	_ "os"
)

func F() {
	fmt.Println("hi")
}
"#;
        let out = format(src, &opts("", "a.go")).unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(s.contains("_ \"os\""), "got:\n{s}");
        assert!(s.contains("\"fmt\""), "got:\n{s}");
    }

    #[test]
    fn preserves_user_blank_line_within_group() {
        // Two stdlib runs the user split by hand: goimports keeps both blocks
        // (sorts within, never merges). Regression for the flatten-regroup bug.
        let src = b"package p\n\nimport (\n\t\"os\"\n\n\t\"fmt\"\n)\n\nfunc f() { fmt.Println(os.Args) }\n";
        let out = format(src, &opts("", "p.go")).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), String::from_utf8(src.to_vec()).unwrap());
    }

    #[test]
    fn local_selector_not_treated_as_package() {
        // Shadowing `fmt` must not spuriously add/keep a fmt import.
        let src = br#"package pkg

func F() {
	fmt := struct{ Println func(string) }{Println: func(string) {}}
	fmt.Println("hi")
}
"#;
        let out = format(src, &opts("", "a.go")).unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(
            !s.contains("import"),
            "local fmt.Println must not add import:\n{s}"
        );
    }

    #[test]
    fn merges_multiple_import_decls_into_one_run() {
        // `import x "fmt"` + a following block: mergeImports collapses them onto
        // one line, so the result is a single group-sorted run (goyacc output).
        let src = b"package p\n\nimport a \"fmt\"\n\nimport (\n\t\"os\"\n)\n\nfunc f() { a.Println(os.Args) }\n";
        let out = format(src, &opts("", "p.go")).unwrap();
        let s = String::from_utf8(out).unwrap();
        // Both fold into a single paren block with no blank between them.
        assert!(s.contains("import (\n\ta \"fmt\"\n\t\"os\"\n)"), "got:\n{s}");
    }

    #[test]
    fn linkname_trailing_comment_not_duplicated() {
        // `import _ "unsafe" // for linkname`: the trailing comment must appear
        // exactly once (tail must not re-copy it).
        let src = b"package p\n\nimport _ \"unsafe\" // for linkname\n\nvar x int\n";
        let out = format(src, &opts("", "p.go")).unwrap();
        let s = String::from_utf8(out).unwrap();
        assert_eq!(s.matches("for linkname").count(), 1, "got:\n{s}");
        assert_eq!(s, String::from_utf8(src.to_vec()).unwrap(), "got:\n{s}");
    }

    #[test]
    fn cgo_defers_to_resolver() {
        // Files importing "C" defer to the subprocess rather than risk a wrong
        // cgo-preamble layout.
        let src = b"package p\n\n// #include <stdlib.h>\nimport \"C\"\n\nfunc f() { C.free(nil) }\n";
        match format_outcome(src, &opts("", "p.go")).unwrap() {
            FormatOutcome::NeedsResolver => {}
            FormatOutcome::Formatted(_) => panic!("cgo file should defer to resolver"),
        }
    }

    #[test]
    fn nosec_comment_in_import_block_stable() {
        // Blank line after a dangling #nosec comment inside the import block
        // (grafana externalservices_test.go). System goimports leaves this
        // layout alone; native must too when imports are all used.
        let src = br#"package database

import (
	"context"
	// #nosec G505 Used only for generating a 160 bit hash, it's not used for security purposes

	"errors"
	"testing"
)

func f(ctx context.Context, t *testing.T) error {
	_ = ctx
	_ = t
	return errors.New("x")
}
"#;
        let out = format(src, &opts("", "externalservices_test.go")).unwrap();
        let got = String::from_utf8(out).unwrap();
        let want = String::from_utf8(src.to_vec()).unwrap();
        assert_eq!(got, want, "native goimports must leave #nosec-in-import layout alone\ngot:\n{got}");
    }

    // Expected outputs below are golangci-lint 2.15.0 `--fix` (x/tools v0.52
    // `ensureEmbedImport`); the golden case `goimports-embed` measures them.
    fn fmt_str(src: &str) -> String {
        String::from_utf8(format(src.as_bytes(), &opts("", "p.go")).unwrap()).unwrap()
    }

    #[test]
    fn embed_directive_adds_blank_embed_import() {
        let out = fmt_str("package p\n\n//go:embed data.txt\nvar s string\n");
        assert_eq!(out, "package p\n\nimport _ \"embed\"\n\n//go:embed data.txt\nvar s string\n");
        // A tab separates the patterns too.
        let out = fmt_str("package p\n\n//go:embed\tdata.txt\nvar s string\n");
        assert!(out.contains("import _ \"embed\"\n"), "{out}");
    }

    #[test]
    fn embed_lookalikes_add_nothing() {
        for src in [
            "package p\n\n//go:embedded data.txt\nvar s string\n",
            "package p\n\n//go:embed\nvar s string\n",
            "package p\n\n/*go:embed data.txt*/\nvar s string\n",
            "package p\n\nimport _ \"embed\"\n\n//go:embed data.txt\nvar s string\n",
        ] {
            assert_eq!(fmt_str(src), src);
        }
    }

    #[test]
    fn embed_joins_existing_single_import() {
        let out = fmt_str(
            "package p\n\nimport \"fmt\"\n\n//go:embed data.txt\nvar s string\n\nfunc F() { fmt.Println(s) }\n",
        );
        assert_eq!(
            out,
            "package p\n\nimport (\n\t_ \"embed\"\n\t\"fmt\"\n)\n\n//go:embed data.txt\nvar s string\n\nfunc F() { fmt.Println(s) }\n"
        );
    }

    #[test]
    fn unused_embed_import_becomes_blank_keeping_comments() {
        let out = fmt_str("package p\n\nimport \"embed\"\n\n//go:embed data.txt\nvar s string\n");
        assert_eq!(out, "package p\n\nimport _ \"embed\"\n\n//go:embed data.txt\nvar s string\n");
        let out = fmt_str("package p\n\nimport e \"embed\"\n\n//go:embed data.txt\nvar s string\n");
        assert_eq!(out, "package p\n\nimport _ \"embed\"\n\n//go:embed data.txt\nvar s string\n");
        let out = fmt_str(
            "package p\n\nimport (\n\t// doc\n\t\"embed\" // why\n\t\"os\"\n)\n\n//go:embed data.txt\nvar s string\n\nvar _ = os.Args\n",
        );
        assert!(out.contains("\t// doc\n\t_ \"embed\" // why\n\t\"os\"\n"), "{out}");
        // No directive: still deleted as unused.
        let out = fmt_str("package p\n\nimport \"embed\"\n\n//go:embedded x\nvar s string\n");
        assert_eq!(out, "package p\n\n//go:embedded x\nvar s string\n");
    }

    #[test]
    fn comment_after_unparenthesized_import_is_not_absorbed() {
        let out = fmt_str("package p\n\nimport \"fmt\"\n\n// F does things.\nfunc F() { fmt.Println(os.Args) }\n");
        assert_eq!(
            out,
            "package p\n\nimport (\n\t\"fmt\"\n\t\"os\"\n)\n\n// F does things.\nfunc F() { fmt.Println(os.Args) }\n"
        );
    }
}
