//! Native `gofumpt` — PERF_TASKS Task 1c.
//!
//! Pipeline: parse → simplify → gofumpt AST/line rules → `guff::format` print.
//! Extra rules (`-extra`) enable GroupParams + ClotheReturns.

mod fumpter;
mod simplify;

use std::io::Write;
use std::sync::Arc;

use guff::ast::{Decl, Spec};
use guff::format::{self as go_format, FormatError as AstFormatError};
use guff::parser::{Mode as ParserMode, PARSE_COMMENTS, SKIP_OBJECT_RESOLUTION, SKIP_STAMP_NODE_IDS};
use guff::parser_interface;
use guff::printer::{
    Config, Mode as PrinterMode, PrintNode, NORMALIZE_NUMBERS, TAB_INDENT, USE_SPACES,
};
use guff::token::Token;
use guff::FileSet;

use crate::native::NativeOptions;
use crate::runner::FormatError;

use fumpter::{apply_file, unquote_path, Extra, Options as FumptOptions};

/// No node ids (PERF_TASKS_V9 §V9-34): the AST is only rewritten and printed,
/// never type-checked, and nothing here keys on an id.
const PARSER_MODE: ParserMode =
    ParserMode(PARSE_COMMENTS.0 | SKIP_OBJECT_RESOLUTION.0 | SKIP_STAMP_NODE_IDS.0);
const TAB_WIDTH: i32 = 8;
const PRINTER_MODE: PrinterMode = USE_SPACES | TAB_INDENT | NORMALIZE_NUMBERS;

/// Format `src` like `gofumpt` (`-extra` / `-lang` / `-modpath` from `opts`).
pub fn format(src: &[u8], opts: &NativeOptions) -> Result<Vec<u8>, FormatError> {
    match format_inner(src, opts) {
        Ok(out) => Ok(out),
        Err(AstFormatError::Parse(e)) => Err(FormatError::Message {
            formatter: "native-gofumpt".into(),
            path: path_label(opts),
            message: e.to_string(),
        }),
        Err(AstFormatError::Io(e)) => Err(FormatError::Io {
            formatter: "native-gofumpt".into(),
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

fn format_inner(src: &[u8], opts: &NativeOptions) -> Result<Vec<u8>, AstFormatError> {
    let fset = Arc::new(FileSet::new());
    // Mirror gofumpt: dummy file so NoPos+1 is never a real file offset.
    let _ = fset.add_file("gofumpt_base.go", 1, 10);

    let mut file = parser_interface::parse_file(&fset, "", Some(src), PARSER_MODE)?;
    format_parsed_inner(src, &fset, &mut file, opts)
}

/// B-10: format an already-parsed skip-object AST (shared with native gci).
pub(crate) fn format_parsed(
    src: &[u8],
    fset: &Arc<FileSet>,
    file: &mut guff::ast::File,
    opts: &NativeOptions,
) -> Result<Vec<u8>, FormatError> {
    match format_parsed_inner(src, fset, file, opts) {
        Ok(out) => Ok(out),
        Err(AstFormatError::Parse(e)) => Err(FormatError::Message {
            formatter: "native-gofumpt".into(),
            path: path_label(opts),
            message: e.to_string(),
        }),
        Err(AstFormatError::Io(e)) => Err(FormatError::Io {
            formatter: "native-gofumpt".into(),
            path: path_label(opts),
            source: e,
        }),
    }
}

fn format_parsed_inner(
    src: &[u8],
    fset: &Arc<FileSet>,
    file: &mut guff::ast::File,
    opts: &NativeOptions,
) -> Result<Vec<u8>, AstFormatError> {
    let fumpt_opts = FumptOptions {
        lang_version: opts.lang.clone().unwrap_or_default(),
        module_path: opts.module_path.clone().unwrap_or_default(),
        // `ExtraRules` is `Extra.Set("true")`: all three.
        extra: Extra {
            group_params: opts.extra_rules || opts.group_params,
            clothe_returns: opts.extra_rules || opts.clothe_returns,
            balance_calls: opts.extra_rules || opts.balance_calls,
        },
    };
    let lines_before = fset.file(file.pos()).map(|f| f.lines());
    apply_file(fset, file, fumpt_opts);

    let cfg = Config {
        mode: PRINTER_MODE,
        tabwidth: TAB_WIDTH,
        indent: 0,
    };
    let mut buf = Vec::new();
    cfg.fprint(&mut buf, fset, PrintNode::File(file))?;
    if !buf.ends_with(b"\n") {
        buf.push(b'\n');
    }
    // `format.Node` prints a file with an `import (` declaration, parses that
    // text, sorts its imports and prints again. go/printer is not idempotent,
    // so the second print shows.
    if go_format::has_unsorted_imports(file) {
        let settled = buf == src
            && lines_before == fset.file(file.pos()).map(|f| f.lines())
            && imports_settled(fset, file);
        if !settled {
            return go_format::source(&buf);
        }
    }
    Ok(buf)
}

/// Whether sorting the imports of `file` changes neither their order nor the
/// position of a comment.
///
/// Needed to leave out `format.Node`'s second print when the first gave back
/// the source. That alone does not make the second the same: it starts from
/// `gofmt`'s view of the text, without the line breaks gofumpt's rules put in
/// or took out, and it sorts. With the line table as parsed and nothing to
/// sort, both passes print the same tree.
fn imports_settled(fset: &FileSet, file: &guff::ast::File) -> bool {
    let line = |p| fset.line_for(p, false);
    let key = |s: &Spec| match s {
        Spec::ImportSpec(i) => (
            unquote_path(&i.path.value),
            i.name.as_ref().map(|n| n.name.clone()),
        ),
        _ => Default::default(),
    };
    for decl in &file.decls {
        let Decl::GenDecl(d) = decl else { break };
        if d.tok != Some(Token::IMPORT) {
            break;
        }
        if !d.lparen.is_valid() {
            continue;
        }
        let first = file.comments.partition_point(|c| c.pos() < d.lparen);
        if file.comments.get(first).is_some_and(|c| c.pos() < d.rparen) {
            return false;
        }
        for w in d.specs.windows(2) {
            let same_run = line(w[1].pos()) <= line(w[0].end()) + 1;
            if same_run && key(&w[0]) >= key(&w[1]) {
                return false;
            }
        }
    }
    true
}

/// Byte-counter Write used by print-length heuristics.
pub(crate) struct ByteCounter(pub(crate) usize);

impl Write for ByteCounter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 += buf.len();
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod join_lone_decls_tests {
    use super::*;

    /// Every branch of `join_lone_decls` in one file: adjacent `var`s, a gap
    /// of one blank line, an unwrapped `var ( … )` group, a doc comment that
    /// continues the run, a directive that aborts it (as a lone decl's own doc
    /// and as the doc between two joinable decls), a run broken by a
    /// `func` / `type` (the breaking decl must start the next round, not be
    /// dropped), merged imports (re-sorted), and a cgo import (never joined).
    #[test]
    fn join_lone_decls_moves_each_decl_once() {
        let src = include_bytes!("../../../tests/testdata/gofumpt_join_lone_decls.input.go");
        let want = include_str!("../../../tests/testdata/gofumpt_join_lone_decls.golden.go");
        // Windows checkouts may rewrite the golden to CRLF; output is LF.
        let want = want.replace("\r\n", "\n");
        let out = format(src, &NativeOptions::default()).expect("gofumpt");
        assert_eq!(String::from_utf8(out).unwrap(), want);
    }
}
