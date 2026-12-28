//! Native `golines` — `github.com/golangci/golines`' `Shortener.Process`.
//!
//! Upstream marks the lines that are too long with a comment, decorates the
//! tree with `github.com/dave/dst`, moves line breaks around in it and prints
//! it, until there is nothing left to shorten. The result depends on what a
//! round trip through that library does to comments and empty lines, so it is
//! ported as well ([`decorate`], [`restore`]), except that the tree stays where
//! it is and only gets new positions.

use guff::format::{self, FormatError};
use guff::parser::{Mode, PARSE_COMMENTS, SKIP_OBJECT_RESOLUTION, SKIP_STAMP_NODE_IDS};
use guff::printer::PrintNode;
use guff::{parser_interface, FileSet};

use crate::golines::GolinesOptions as Options;

mod annotation;
mod comments;
mod decorate;
mod restore;
mod shorten;
mod tags;
mod visit;

/// `maxRounds`.
const MAX_ROUNDS: usize = 20;

pub(crate) fn format(src: &[u8], options: &Options) -> Result<Vec<u8>, String> {
    let error = |e: FormatError| e.to_string();
    let (max_len, tab_len) = (i64::from(options.max_len), i64::from(options.tab_len));
    let first = utf8(format::source(src).map_err(error)?)?;
    let mut content = first.clone();
    for round in 0..=MAX_ROUNDS {
        let (annotated, long) = annotation::annotate(&content, max_len, tab_len);
        let tags = round == 0 && options.reformat_tags && tags::has_multiple_entries(&content);
        if long == 0 && !tags {
            break;
        }
        content = reshape(&annotated, options)?;
    }
    content = annotation::remove(&content);
    if options.shorten_comments {
        content = comments::shorten(&content, max_len, tab_len);
    }
    if content.as_bytes() == src && first == content {
        // Formatted already, and formatted again it would be the same.
        return Ok(content.into_bytes());
    }
    format::source(content.as_bytes()).map_err(error)
}

/// The width of a line in characters, where a tab has `tab_len`.
fn line_length(line: &str, tab_len: i64) -> i64 {
    line.chars().map(|c| if c == '\t' { tab_len } else { 1 }).sum()
}

fn utf8(text: Vec<u8>) -> Result<String, String> {
    String::from_utf8(text).map_err(|e| e.to_string())
}

/// One round.
fn reshape(src: &str, options: &Options) -> Result<String, String> {
    let mode = Mode(PARSE_COMMENTS.0 | SKIP_OBJECT_RESOLUTION.0 | SKIP_STAMP_NODE_IDS.0);
    let fset = FileSet::new();
    let mut file = parser_interface::parse_file(&fset, "", Some(src.as_bytes()), mode)
        .map_err(|e| e.to_string())?;
    let mut decorations = decorate::Decorations::of(&fset, &mut file, src);
    shorten::format_file(&mut file, &mut decorations, options);
    let fset = restore::restore(&mut file, &decorations)
        .ok_or("the shortened file has inconsistent line breaks")?;
    let mut out = Vec::with_capacity(src.len() + src.len() / 8);
    format::node(&mut out, &fset, PrintNode::File(&file)).map_err(|e| e.to_string())?;
    utf8(out)
}
