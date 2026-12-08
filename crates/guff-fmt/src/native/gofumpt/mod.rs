//! Native `gofumpt` — PERF_TASKS Task 1c.
//!
//! Pipeline: parse → simplify → gofumpt AST/line rules → `guff::format` print.
//! Extra rules (`-extra`) enable GroupParams + ClotheReturns.

mod fumpter;
mod simplify;

use std::io::Write;
use std::sync::Arc;

use guff::format::FormatError as AstFormatError;
use guff::import::sort_imports;
use guff::parser::{Mode as ParserMode, PARSE_COMMENTS, SKIP_OBJECT_RESOLUTION, SKIP_STAMP_NODE_IDS};
use guff::parser_interface;
use guff::printer::{
    Config, Mode as PrinterMode, PrintNode, NORMALIZE_NUMBERS, TAB_INDENT, USE_SPACES,
};
use guff::FileSet;

use crate::native::NativeOptions;
use crate::runner::FormatError;

use fumpter::{apply_file, Extra, Options as FumptOptions};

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
    format_parsed_inner(&fset, &mut file, opts)
}

/// B-10: format an already-parsed skip-object AST (shared with native gci).
pub(crate) fn format_parsed(
    fset: &Arc<FileSet>,
    file: &mut guff::ast::File,
    opts: &NativeOptions,
) -> Result<Vec<u8>, FormatError> {
    match format_parsed_inner(fset, file, opts) {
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
    fset: &Arc<FileSet>,
    file: &mut guff::ast::File,
    opts: &NativeOptions,
) -> Result<Vec<u8>, AstFormatError> {
    sort_imports(fset, file);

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
    apply_file(fset, file, fumpt_opts);
    // Ensure imports are sorted so we never take format.Node's re-parse path.
    // (gofumpt may emit `if T{}.M()` without parens; re-parsing that fails.)
    sort_imports(fset, file);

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
    Ok(buf)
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
