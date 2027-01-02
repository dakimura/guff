//! Native `goimports` — PERF_TASKS Task 1d.
//!
//! Implements `golang.org/x/tools/internal/imports.Process`: delete unused
//! imports, add from sibling files / stdlib ([`fix`]), then change the tree and
//! print it as upstream does ([`apply`]).
//!
//! What needs a module resolver, which is not ported, defers to the system
//! `goimports` binary via [`FormatOutcome::NeedsResolver`]:
//! - a missing name that a package outside the tree may have ([`absent`] tells
//!   when none does, [`search`] when one in the tree is nearer than any other);
//! - imports to add and to delete at once, or a cgo file that uses an exported
//!   C name (`C.CString`), when that hangs on the name of a package that is not
//!   where go.mod says.
//!
//! Without that binary the answer is [`format_alone`]'s.

mod absent;
mod apply;
mod fix;
pub(crate) mod names;
mod search;
mod siblings;
pub(crate) mod workspace;

use std::sync::Arc;

use guff::format::{self as go_format, FormatError as AstFormatError};
use guff::parser::{Mode as ParserMode, ALL_ERRORS, PARSE_COMMENTS, SKIP_OBJECT_RESOLUTION, SKIP_STAMP_NODE_IDS};
use guff::parser_interface;
use guff::parser_resolver;
use guff::FileSet;

use crate::context::Basis;
use crate::native::{gofmt_again, gofmt_twice, NativeOptions};
use crate::runner::FormatError;

pub(crate) use absent::forget;
pub(crate) use workspace::forget_names;
pub(crate) use siblings::SiblingMemo;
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

/// Format `src` like full `goimports -local …`.
///
/// Returns [`FormatError`] when the result is [`FormatOutcome::NeedsResolver`]
/// (CLI / harness path). Prefer [`format_outcome`] when a subprocess fallback
/// is available.
pub fn format(src: &[u8], opts: &NativeOptions) -> Result<Vec<u8>, FormatError> {
    match format_outcome(src, opts)? {
        FormatOutcome::Formatted(out, _) => Ok(out),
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
    outcome(src, opts, false)
}

/// The answer to a file that [`format_outcome`] defers, when there is no
/// binary to defer it to. A package name that is out of reach is guessed from
/// the import path; if an import is still missing then, the imports are only
/// grouped and sorted ([`format_only`]).
pub fn format_alone(src: &[u8], opts: &NativeOptions) -> Result<Vec<u8>, FormatError> {
    match outcome(src, opts, true)? {
        FormatOutcome::Formatted(out, _) => Ok(out),
        FormatOutcome::NeedsResolver => format_only(src, opts),
    }
}

fn outcome(src: &[u8], opts: &NativeOptions, alone: bool) -> Result<FormatOutcome, FormatError> {
    match format_inner(src, opts, alone) {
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

fn format_inner(
    src: &[u8],
    opts: &NativeOptions,
    alone: bool,
) -> Result<FormatOutcome, AstFormatError> {
    // Bailout and other parser panics must not kill rayon workers. Degrade to
    // format-only (group/sort, no add/remove) which uses SkipObjectResolution
    // and matches full goimports on already-correct files.
    install_bailout_silencer();
    let _silence = BailoutSilence::new();
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        format_inner_impl(src, opts, alone)
    })) {
        Ok(r) => r,
        // No telling how far it had got.
        Err(_) => {
            format_only_inner(src, opts).map(|out| FormatOutcome::Formatted(out, Basis::Module))
        }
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
pub(super) struct BailoutSilence(bool);

impl BailoutSilence {
    pub(super) fn new() -> Self {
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
pub(super) fn install_bailout_silencer() {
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
pub fn format_only(src: &[u8], opts: &NativeOptions) -> Result<Vec<u8>, FormatError> {
    install_bailout_silencer();
    let _silence = BailoutSilence::new();
    match format_only_inner(src, opts) {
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

fn format_only_inner(src: &[u8], opts: &NativeOptions) -> Result<Vec<u8>, AstFormatError> {
    let fset = Arc::new(FileSet::new());
    // No imports are added or removed, so nothing asks what a name refers to.
    let Ok(mut file) = parser_interface::parse_file(&fset, file_name(opts), Some(src), PARSER_MODE)
    else {
        // Not a whole file; it may still be a fragment that gofmt accepts.
        return gofmt_twice(src);
    };
    let local = opts.local_prefixes.join(",");
    if apply::imports_need_work(&fset, &file, &local) {
        return apply::apply_and_format(&fset, &mut file, &[], &local);
    }
    gofmt_again(src, gofmt_parsed(&fset, &mut file)?)
}

fn file_name(opts: &NativeOptions) -> &str {
    if opts.filename.is_empty() {
        "goimports.go"
    } else {
        &opts.filename
    }
}

fn format_inner_impl(
    src: &[u8],
    opts: &NativeOptions,
    alone: bool,
) -> Result<FormatOutcome, AstFormatError> {
    let fset = Arc::new(FileSet::new());
    let Ok(mut file) = parser_interface::parse_file(&fset, file_name(opts), Some(src), PARSER_MODE)
    else {
        return format_only_inner(src, opts)
            .map(|out| FormatOutcome::Formatted(out, Basis::Source));
    };
    let (outcome, basis) = analyze_parsed(&fset, &file, src, opts, alone)?;
    Ok(match outcome {
        ParsedOutcome::NeedsResolver => FormatOutcome::NeedsResolver,
        ParsedOutcome::Gofmt if opts.gofmted => FormatOutcome::Formatted(src.to_vec(), basis),
        ParsedOutcome::Gofmt => {
            FormatOutcome::Formatted(gofmt_again(src, gofmt_parsed(&fset, &mut file)?)?, basis)
        },
        ParsedOutcome::Rewrite(fixes) => {
            let local = opts.local_prefixes.join(",");
            let out = apply::apply_and_format(&fset, &mut file, &fixes, &local)?;
            FormatOutcome::Formatted(out, basis)
        }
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
    /// The imports change: these fixes are to be applied (maybe none, when
    /// there is only something to sort), see [`rewrite`].
    Rewrite(Vec<ImportFix>),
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
    alone: bool,
) -> Result<(ParsedOutcome, Basis), AstFormatError> {
    // Cheap names-only resolve: sets Ident.obj for locals without ObjDecl AST clones.
    parser_resolver::resolve_file_names_only(file);

    let (fixes, basis) = match fix::get_fixes(file, file_name(opts), src, alone)? {
        fix::FixesResult::Fixes(f, basis) => (f, basis),
        // Third-party resolution not ported — signal Formatter to subprocess.
        fix::FixesResult::NeedsResolver => {
            return Ok((ParsedOutcome::NeedsResolver, Basis::Module))
        }
    };
    // Even with nothing to do to the imports the file has to be formatted:
    // goimports is gofmt plus import fixing, and upstream reports a body that
    // needs gofmt under both names.
    if fixes.is_empty()
        && !apply::imports_need_work(fset, file, &opts.local_prefixes.join(","))
    {
        return Ok((ParsedOutcome::Gofmt, basis));
    }
    Ok((ParsedOutcome::Rewrite(fixes), basis))
}

/// Carries out a [`ParsedOutcome::Rewrite`] that was decided on a shared tree.
/// It moves specs and comments and edits the line table, so it gets a tree and
/// a `FileSet` of its own. `None` on an error or a panic, as for
/// [`analyze_shared`].
pub(crate) fn rewrite(src: &[u8], fixes: &[ImportFix], opts: &NativeOptions) -> Option<Vec<u8>> {
    install_bailout_silencer();
    let _silence = BailoutSilence::new();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let fset = Arc::new(FileSet::new());
        let mut file =
            parser_interface::parse_file(&fset, file_name(opts), Some(src), PARSER_MODE).ok()?;
        apply::apply_and_format(&fset, &mut file, fixes, &opts.local_prefixes.join(",")).ok()
    }))
    .ok()
    .flatten()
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
) -> Option<(ParsedOutcome, Basis)> {
    install_bailout_silencer();
    let _silence = BailoutSilence::new();
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        analyze_parsed(fset, file, src, opts, false)
    })) {
        Ok(Ok((ParsedOutcome::NeedsResolver, _))) | Ok(Err(_)) | Err(_) => None,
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
/// reads. The file name differs (`""` there, the real
/// name here), but gofmt's printer mode has no `SOURCE_POS` and looks
/// positions up without `//line` adjustment, so the name never reaches the
/// output. The re-parse was about 1.2% of the CPU of
/// prometheus `./...` with goimports enabled.
///
/// `file` is import-sorted in place; nothing reads it afterwards.
fn gofmt_parsed(fset: &Arc<FileSet>, file: &mut guff::ast::File) -> Result<Vec<u8>, AstFormatError> {
    Ok(go_format::source_parsed(fset, file)?)
}

fn io_err(msg: String) -> AstFormatError {
    AstFormatError::Io(std::io::Error::new(std::io::ErrorKind::InvalidInput, msg))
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

    /// Comments between import declarations, or above a lone `import`, when the
    /// imports are merged. Expected output measured with `imports.Process`; the
    /// `fmt` tier has more of these (`goimports-*`).
    #[test]
    fn comments_between_merged_imports_stay() {
        let block = "package a\n\nimport (\n\t_ \"image/png\"\n)\n\n// two\nimport (\n\t_ \"image/gif\"\n)\n";
        let merged_block = "package a\n\nimport (\n\t_ \"image/png\"\n\n\t// two\n\n\t_ \"image/gif\"\n)\n";
        for (src, want) in [
            (
                "package a\n\n// one\nimport _ \"image/png\"\n\n/* two */\nimport _ \"image/gif\"\n",
                "package a\n\n// one\nimport (\n\t_ \"image/png\"\n\n\t/* two */\n\t_ \"image/gif\"\n)\n",
            ),
            (block, merged_block),
            (&block.replace("// two\n", "// two\n\n"), merged_block),
            (&block.replace("\n// two\n", "// two\n"), merged_block),
            (
                "package a\n\nimport \"os\"\nimport /* c */ \"fmt\"\n\nvar _ = fmt.Sprint(os.Args)\n",
                "package a\n\nimport (\n\t\"fmt\"\n\t\"os\"\n)\n\n/* c */\n\nvar _ = fmt.Sprint(os.Args)\n",
            ),
        ] {
            for got in [format(src.as_bytes(), &opts("", "p.go")), format_only(src.as_bytes(), &opts("", "p.go"))] {
                assert_eq!(String::from_utf8_lossy(&got.unwrap()), want);
            }
        }
    }

    #[test]
    fn documented_lone_import_gains_company_below_its_comment() {
        let src = b"package a\n\n// doc\nimport \"os\"\n\nvar _ = fmt.Sprint(os.Args)\n";
        let want = "package a\n\n// doc\nimport (\n\t\"fmt\"\n\t\"os\"\n)\n\nvar _ = fmt.Sprint(os.Args)\n";
        assert_eq!(String::from_utf8_lossy(&format(src, &opts("", "p.go")).unwrap()), want);
    }

    /// A `//line` in front of the imports gives them line numbers beyond the
    /// file's line table. Upstream's `sortSpecs` then loops forever; here the
    /// imports are sorted and lines are left unmerged.
    #[test]
    fn line_directive_above_unsorted_imports_terminates() {
        let src = b"package a\n\n//line x.go:100\nimport (\n\t\"os\"\n\t\"fmt\"\n)\n\nvar _ = fmt.Sprint(os.Args)\n";
        let out = String::from_utf8(format(src, &opts("", "p.go")).unwrap()).unwrap();
        assert!(out.contains("import (\n\t\"fmt\"\n\t\"os\"\n)\n"), "{out}");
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

    /// goimports neither moves nor merges an `import` of "C", and leaves its
    /// preamble alone. Expected output measured with `imports.Process`.
    #[test]
    fn cgo_imports_stay_in_place() {
        let c = "/*\n#include <stdlib.h>\n*/\nimport \"C\"\n";
        let free = "\nfunc F() { C.free(nil) }\n";
        let unchanged = [
            format!("package a\n\n{c}{free}"),
            format!("package a\n\n{c}\nimport \"os\"\n\nvar _ = os.Args\n"),
            format!("package a\n\nimport \"os\"\n\n{c}\nvar _ = os.Args\n"),
            format!("package a\n\nimport (\n\t\"fmt\"\n\t\"os\"\n)\n\n{c}\nvar _ = fmt.Sprint(os.Args)\n"),
            "package a\n\nimport (\n\t\"C\"\n\n\t\"fmt\"\n\n\t\"golang.org/x/y\"\n)\n\nvar _ = fmt.Sprint(y.Z)\n".into(),
        ];
        let moved = (
            format!("package a\n\nimport \"os\"\n\n{c}\nimport (\n\t\"fmt\"\n\t\"golang.org/x/y\"\n)\n\nvar _ = fmt.Sprint(os.Args, y.Z)\n"),
            format!("package a\n\nimport (\n\t\"fmt\"\n\t\"os\"\n\n\t\"golang.org/x/y\"\n)\n\n{c}\nvar _ = fmt.Sprint(os.Args, y.Z)\n"),
        );
        for (src, want) in unchanged.iter().map(|s| (s, s)).chain([(&moved.0, &moved.1)]) {
            for got in [format(src.as_bytes(), &opts("", "p.go")), format_only(src.as_bytes(), &opts("", "p.go"))] {
                assert_eq!(String::from_utf8_lossy(&got.unwrap()), *want);
            }
        }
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

    /// datadog-agent's `goflowlib/logger.go`: an import looks unused, and a
    /// sibling file has the name that is missing. goimports then reads the real
    /// package names, and may only have to write the name down. Expected output
    /// measured with golangci-lint 2.16.0's x/tools (v0.53.0).
    #[test]
    fn add_with_delete_goes_by_real_package_names() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("go.mod", "module example.com/m\n\ngo 1.27\n");
        write("log/def/x.go", "package log\n\ntype Component struct{}\n");
        write("other/def/x.go", "package other\n\ntype Component struct{}\n");
        write("nested/go.mod", "module example.com/m/nested\n");
        write("nested/def/x.go", "package nested\n");
        write("moved/go.mod", "module example.com/elsewhere\n");
        write("moved/def/x.go", "package moved\n");
        write("p/b.go", "package p\n\nimport log \"example.com/m/log/def\"\n\nvar _ log.Component\n");
        let path = dir.path().join("p/a.go");
        let outcome = |import: &str| {
            let src = format!("package p\n\nimport (\n\t{import}\n)\n\ntype T struct{{ log.Component }}\n");
            match format_outcome(src.as_bytes(), &opts("", path.to_str().unwrap())).unwrap() {
                FormatOutcome::Formatted(out, _) => String::from_utf8(out).unwrap(),
                FormatOutcome::NeedsResolver => "deferred".into(),
            }
        };
        let body = "\n\ntype T struct{ log.Component }\n";
        let named = "log \"example.com/m/log/def\"";
        assert_eq!(outcome("\"example.com/m/log/def\""), format!("package p\n\nimport (\n\t{named}\n){body}"));
        for unused in ["\"os\"", "\"example.com/m/other/def\"", "\"example.com/m/nested/def\""] {
            assert_eq!(outcome(unused), format!("package p\n\nimport {named}{body}"), "{unused}");
        }
        // Of another module: its name takes the module graph to find.
        for elsewhere in ["\"example.org/log/def\"", "\"example.com/m/moved/def\""] {
            assert_eq!(outcome(elsewhere), "deferred", "{elsewhere}");
        }
        // With nobody to ask, the unknown name is guessed and the known one is
        // still used.
        let src = "package p\n\nimport (\n\t\"example.com/m/log/def\"\n\t\"example.org/x\"\n)\n\ntype T struct{ log.Component }\n";
        let got = format_alone(src.as_bytes(), &opts("", path.to_str().unwrap())).unwrap();
        assert_eq!(String::from_utf8_lossy(&got), format!("package p\n\nimport (\n\t{named}\n){body}"));
    }

    /// The third pass also runs when the guessed names leave something missing:
    /// `v1` is what the path of an `api/v1` does not say. Expected output measured
    /// with golangci-lint 2.16.0.
    #[test]
    fn missing_name_is_found_among_the_imports() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("api/v1")).unwrap();
        std::fs::write(dir.path().join("go.mod"), "module example.com/m\n").unwrap();
        std::fs::write(dir.path().join("api/v1/x.go"), "package v1\n\ntype T struct{}\n").unwrap();
        let path = dir.path().join("p.go");
        let file = |imports: &str| {
            format!("package p\n\nimport (\n{imports}\n)\n\nfunc F() {{ fmt.Println(v1.T{{}}) }}\n")
        };
        let src = file("\t\"os\"\n\n\t\"example.com/m/api/v1\"");
        let got = format(src.as_bytes(), &opts("", path.to_str().unwrap())).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&got),
            file("\t\"fmt\"\n\n\tv1 \"example.com/m/api/v1\"")
        );
    }

    /// The standard library's names are known without a module around the file.
    #[test]
    fn add_with_delete_of_stdlib_needs_no_module() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.go");
        let src = "package p\n\nimport \"os\"\n\nvar _ = fmt.Sprint()\n";
        let got = format(src.as_bytes(), &opts("", path.to_str().unwrap())).unwrap();
        assert_eq!(String::from_utf8_lossy(&got), src.replace("\"os\"", "\"fmt\""));
    }

    fn native(src: &str) -> String {
        match format_outcome(src.as_bytes(), &opts("", "p.go")).unwrap() {
            FormatOutcome::Formatted(out, _) => String::from_utf8(out).unwrap(),
            FormatOutcome::NeedsResolver => "deferred".into(),
        }
    }

    /// `C.CString` looks like a missing package to goimports, which searches
    /// the module cache for it and then goes on without. Expected outputs
    /// measured with golangci-lint 2.16.0.
    #[test]
    fn exported_c_name_is_no_missing_import() {
        let file = |imports: &str, uses: &str| {
            format!("package p\n\nimport \"C\"\n\n{imports}var _ = C.CString(\"\")\n{uses}")
        };
        let clean = file("import \"os\"\n\n", "var _ = os.Args\n");
        assert_eq!(native(&clean), clean);
        let alone = file("", "");
        assert_eq!(native(&alone), alone);
        // The others are still added and deleted.
        assert_eq!(native(&file("import \"os\"\n\n", "")), alone);
        let swapped = native(&file("import \"fmt\"\n\n", "var _ = os.Args\n"));
        assert_eq!(swapped, clean.replace("\"C\"\n\n", "\"C\"\n"));
    }

    #[test]
    fn c_defers_when_something_else_is_unknown() {
        for src in [
            // The name of an import, without a module to look it up in.
            "package p\n\nimport \"C\"\nimport \"example.com/x\"\n\nvar _ = C.CString(x.S)\n",
            // Another reference.
            "package p\n\nimport \"C\"\n\nvar _ = C.CString(nosuchpkg.S)\n",
            // Not a cgo file.
            "package p\n\nvar _ = C.CString(\"\")\n",
        ] {
            assert_eq!(native(src), "deferred", "{src}");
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
