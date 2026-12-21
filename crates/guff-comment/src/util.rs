//! Shared helpers for comment-oriented analyzers.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use guff::ast::{CommentGroup, Decl, File};
use guff::parser::{parse_file, Mode, COMMENTS_ONLY, SKIP_FUNC_BODIES, SKIP_STAMP_NODE_IDS};
use guff::position::FileSet;

/// Re-parse `path` with comments so free-floating comments are available.
///
/// Production package load uses `Mode::NONE`, which drops body comments
/// from `file.comments`. Comment linters re-parse from disk like `nolint`.
/// Keep the returned [`FileSet`] so positions on `File` stay valid while mapping
/// line numbers back onto the Pass [`FileSet`].
///
/// `cached` is the package's already-read source bytes
/// (`pass.pkg().source_bytes(i)`). Pass them: type-checking read the file
/// moments ago, and re-opening it makes the kernel do the work twice. On
/// prometheus `./...` this path was a visible part of `__open` (0.97s) and
/// `read` (0.59s) in the profile. `None` falls back to reading, for callers
/// that have no package handle.
///
/// (Sharing one reparse across *all* comment linters was tried and reverted —
/// see PERF_TASKS_V3 §V1-4 NO-GO: retaining a second AST per file for the whole
/// analyze phase cost +0.94 GiB RSS for +1.1% wall.)
///
/// Parsed with [`COMMENTS_ONLY`]: godot and godoclint read comments and doc
/// strings, never `Ident.obj`. godox needs only the comment tokens and uses
/// `guff::scanner::comment_tokens` instead (PERF_TASKS_V9 §V9-102); dupword
/// needs them grouped and uses [`comment_groups_of`] (§V9-103).
pub fn reparse_with_comments(path: &Path, cached: Option<&[u8]>) -> Option<(Arc<FileSet>, File)> {
    reparse_with_mode(path, cached, COMMENTS_ONLY)
}

/// [`reparse_with_comments`] with an explicit parser `mode`, for a caller that
/// can prove it needs less of the tree (godot's `declarations` scope skips
/// function bodies). `mode` must include [`guff::parser::PARSE_COMMENTS`].
pub fn reparse_with_mode(
    path: &Path,
    cached: Option<&[u8]>,
    mode: Mode,
) -> Option<(Arc<FileSet>, File)> {
    let owned;
    let src: &[u8] = match cached {
        Some(b) => b,
        None => {
            owned = fs::read(path).ok()?;
            &owned
        }
    };
    let name = path.file_name()?.to_str()?;
    let fset = FileSet::new();
    let file = parse_file(&fset, name, src, mode).ok()?;
    Some((fset, file))
}

/// The mode of [`reparse_decl_docs`]: comments, but function bodies skipped
/// byte by byte and no node ids (as godot's `DECL_SCOPE_MODE`, V9-25, and
/// revive's `DECL_REPARSE_MODE`, V9-51).
pub const DECL_DOCS_MODE: Mode = Mode(COMMENTS_ONLY.0 | SKIP_FUNC_BODIES.0 | SKIP_STAMP_NODE_IDS.0);

/// [`reparse_with_comments`] for a caller that reads only the docs of
/// top-level declarations and their specs (and trailing spec comments), never
/// a comment inside a function body and never a node id: godoclint
/// (PERF_TASKS_V9 §V9-114).
///
/// Skipping a body drops only the body's own comments; the next
/// declaration's doc group is still formed after the `}` token.
///
/// A file holding `//line ` or `/*line ` takes the full reparse anyway, as in
/// godot and revive. Today that is only caution: the body skipper does not
/// register a directive inside a body, but guff's parser groups comments by
/// *physical* line (`line_for(pos, false)`) and godoclint maps positions by
/// byte offset ([`reparsed_pos`]), so neither reads the reparse's adjusted
/// lines. go/parser groups by adjusted lines; if guff's parser is brought in
/// line with that, a skipped body's directive would start to matter here.
pub fn reparse_decl_docs(path: &Path, cached: Option<&[u8]>) -> Option<(Arc<FileSet>, File)> {
    let owned;
    let src: &[u8] = match cached {
        Some(b) => b,
        None => {
            owned = fs::read(path).ok()?;
            &owned
        }
    };
    let mode = if memchr::memmem::find(src, b"//line ").is_some()
        || memchr::memmem::find(src, b"/*line ").is_some()
    {
        COMMENTS_ONLY
    } else {
        DECL_DOCS_MODE
    };
    reparse_with_mode(path, Some(src), mode)
}

/// One comment of [`comment_groups_of`], its `Slash` already in the pass's
/// position space.
pub struct ScannedComment {
    pub pos: u32,
    pub text: String,
}

/// File `index`'s comments, grouped as go/parser groups them into
/// `File.Comments`, by scanning instead of re-parsing (PERF_TASKS_V9 §V9-103).
///
/// The bytes are the package's retained source (`source_bytes`), else the
/// file on disk. Positions go through the byte offset, which is what both
/// parses share: unlike [`reparsed_pos`]'s (line, column) bridge it is not
/// moved by a `//line` directive.
pub fn comment_groups_of(pass: &guff_analysis::Pass<'_>, index: usize) -> Option<Vec<Vec<ScannedComment>>> {
    let pkg = pass.pkg();
    let path = pkg.compiled_go_files.get(index)?;
    let owned;
    let src: &[u8] = match pkg.source_bytes(index) {
        Some(b) => b,
        None => {
            owned = fs::read(path).ok()?;
            &owned
        }
    };
    let target = pass.fset().file(pass.files().get(index)?.pos())?;
    let scratch = FileSet::new();
    let sfile = scratch.add_file(path.file_name()?.to_str()?, scratch.base(), src.len() as i64);
    let groups = guff::scanner::comment_groups(&sfile, src)
        .into_iter()
        .map(|g| {
            g.into_iter()
                .filter(|c| c.offset as i64 <= target.size())
                .map(|c| ScannedComment { pos: target.pos(c.offset as i64).0 as u32, text: c.text })
                .collect::<Vec<_>>()
        })
        .filter(|g| !g.is_empty())
        .collect();
    Some(groups)
}


/// Map a position from the comment-preserving **re-parse** back into the
/// analysis `FileSet`.
///
/// The two FileSets number positions independently; the coordinate both
/// parses share is the byte offset into the same source bytes (the reparse
/// reads `source_bytes`, the bytes the pass's `File` was parsed from — the
/// cooked file, for cgo). Reporting then goes through the pass's `FileSet`
/// like every other linter's, `//line` handling included.
///
/// This used to bridge by (line, column) from `re_fset.position(pos)`, which
/// is the *logical* line after a `//line` directive, looked up in the pass
/// file's physical line table. Every cgo file (the cooked file is all `//line`
/// directives) and any file with a `//line` reported on the wrong line, or
/// lost the finding when the logical line ran past the file's end (golden
/// `godoclint-line-directive`; dupword had the same defect, V9-103). The
/// column is exact too: a doc comment inside a `const (` group is indented,
/// and upstream reports where it actually begins (syncthing's
/// `deviceid.go:22` is `:2`).
pub fn reparsed_pos(
    fset: &guff::FileSet,
    file_pos: guff::Pos,
    re_fset: &guff::FileSet,
    pos: guff::Pos,
) -> Option<u32> {
    let offset = re_fset.file(pos)?.offset(pos);
    let target = fset.file(file_pos)?;
    if offset < 0 || offset > target.size() {
        return None;
    }
    u32::try_from(target.pos(offset).0).ok()
}

/// Collect declaration doc comments (godot default `declarations` scope).
///
/// Matches upstream `getDeclarationComments`: top-level `GenDecl` / `FuncDecl`
/// docs only. Package file docs (`file.doc`) are intentionally omitted — godot's
/// `DeclScope` does not check them (unlike `all` / `toplevel`).
///
/// DEFERRED: `getBlockComments` for docs inside `var (` / `const (` groups.
pub fn declaration_docs(file: &File) -> Vec<&CommentGroup> {
    let mut out = Vec::new();
    for decl in &file.decls {
        match decl {
            Decl::GenDecl(g) => {
                if let Some(doc) = &g.doc {
                    out.push(doc);
                }
            }
            Decl::FuncDecl(f) => {
                if let Some(doc) = &f.doc {
                    out.push(doc);
                }
            }
            Decl::BadDecl(_) => {}
        }
    }
    out
}

/// Comments inside a top-level `var (` / `const (` block.
///
/// Port of godot's `getBlockComments`. Its `declarations` scope is
/// `getBlockComments() ++ getDeclarationComments()`, and guff had only the
/// second half, so a documented spec inside a group was never checked at all.
///
/// Three details are upstream's and are load-bearing:
///
/// - only a `GenDecl` with a real `Lparen` counts — `const A = 1` on one line
///   has no block to be inside of;
/// - the walk is over **`file.Comments`**, not the specs' `Doc` fields, so a
///   free-floating comment in the block is included and a spec's doc is found
///   by position rather than by ownership;
/// - the column must be **exactly 2**. Upstream says why: the block itself is
///   top level, so its immediate contents sit one level in. A comment indented
///   twice is deliberately skipped, and so is one at the margin.
pub fn block_comments<'a>(fset: &FileSet, file: &'a File) -> Vec<&'a CommentGroup> {
    let mut out = Vec::new();
    for decl in &file.decls {
        let Decl::GenDecl(d) = decl else {
            continue;
        };
        if d.lparen.0 == 0 {
            continue;
        }
        for c in &file.comments {
            if c.list.is_empty() {
                continue;
            }
            let pos = c.pos();
            if d.lparen > pos || pos > d.rparen {
                continue;
            }
            if fset.position(pos).column != 2 {
                continue;
            }
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod reparsed_pos_tests {
    use super::*;
    use guff::position::Pos;

    fn func_doc_pos(f: &File, name: &str) -> guff::Pos {
        for d in &f.decls {
            if let Decl::FuncDecl(fd) = d {
                if fd.name.name == name {
                    return fd.doc.as_ref().expect("doc").pos();
                }
            }
        }
        panic!("no func {name}");
    }

    /// A `//line` directive moves the *logical* line (past the end of this
    /// file, or onto an earlier line); the bridge must land on the physical
    /// position, at the same column, in a FileSet with a different base.
    #[test]
    fn maps_by_offset_not_by_logical_line() {
        let src: &[u8] = b"package p\n\n//line gen.y:400\n\n// F.\nfunc F() {}\n\n//line gen.y:2\n\nconst (\n\t// G.\n\tG = 1\n)\n\n// H.\nfunc H() {}\n";
        let fset = FileSet::new();
        let _pad = fset.add_file("pad.go", fset.base(), 100);
        let file = parse_file(&fset, "a.go", src, COMMENTS_ONLY).unwrap();
        let (re_fset, re) = reparse_with_comments(Path::new("a.go"), Some(src)).unwrap();
        let target = fset.file(file.pos()).unwrap();

        let f = reparsed_pos(&fset, file.pos(), &re_fset, func_doc_pos(&re, "F")).expect("F mapped");
        assert_eq!(target.line_for(Pos(f as i64), false), 5);
        assert_eq!(target.offset(Pos(f as i64)), 29);

        let h = reparsed_pos(&fset, file.pos(), &re_fset, func_doc_pos(&re, "H")).expect("H mapped");
        assert_eq!(target.line_for(Pos(h as i64), false), 15);

        // The indented doc in the const group keeps its column.
        let Decl::GenDecl(g) = &re.decls[1] else { panic!("const decl") };
        let guff::ast::Spec::ValueSpec(vs) = &g.specs[0] else { panic!("value spec") };
        let gp = reparsed_pos(&fset, file.pos(), &re_fset, vs.doc.as_ref().unwrap().pos()).unwrap();
        assert_eq!(target.line_for(Pos(gp as i64), false), 11);
        assert_eq!(target.offset(Pos(gp as i64)) - target.offset(target.line_start(11)), 1);
    }
}
