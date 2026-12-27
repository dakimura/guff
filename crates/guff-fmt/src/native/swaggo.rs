//! The comment edits of `github.com/golangci/swaggoswag`'s `Formatter.Format`.
//!
//! Upstream replaces the swag annotations in the source text and gives the
//! result to `imports.Process`; [`crate::Swaggo`] does the second half.

use std::io::Write;

use guff::parser::{Mode as ParserMode, ALL_ERRORS, PACKAGE_CLAUSE_ONLY, PARSE_COMMENTS, SKIP_OBJECT_RESOLUTION, SKIP_STAMP_NODE_IDS};
use guff::{parser_interface, tabwriter, FileSet};

use super::goimports::{install_bailout_silencer, BailoutSilence};

/// Replaces `begin..end` of the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Edit {
    begin: usize,
    end: usize,
    replacement: Vec<u8>,
}

/// The edits for `src`, the highest offset first, which is how upstream
/// applies them. The error is the parser's.
pub(crate) fn edits(src: &[u8]) -> Result<Vec<Edit>, String> {
    let mut mode = PARSE_COMMENTS.0 | ALL_ERRORS.0 | SKIP_OBJECT_RESOLUTION.0 | SKIP_STAMP_NODE_IDS.0;
    let annotated = may_have_annotations(src);
    if !annotated {
        // goimports parses the file again and reports what is wrong with it,
        // except that it takes a fragment without a package clause.
        mode = PACKAGE_CLAUSE_ONLY.0 | SKIP_OBJECT_RESOLUTION.0 | SKIP_STAMP_NODE_IDS.0;
    }
    install_bailout_silencer();
    let silence = BailoutSilence::new();
    let fset = FileSet::new();
    let file = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        parser_interface::parse_file(&fset, "", Some(src), ParserMode(mode))
    }));
    drop(silence);
    let file = match file {
        Ok(Ok(file)) => file,
        Ok(Err(e)) => return Err(e.to_string()),
        Err(_) => return Err("the parser gave up on the file".into()),
    };
    if !annotated {
        return Ok(Vec::new());
    }
    let mut edits = Vec::new();
    for group in &file.comments {
        let offsets: Vec<usize> =
            group.list.iter().map(|c| fset.position(c.pos()).offset as usize).collect();
        format_group(src, &offsets, &mut edits);
    }
    edits.sort_by(|a, b| b.begin.cmp(&a.begin));
    Ok(edits)
}

/// `edits.apply`.
pub(crate) fn apply(src: &[u8], edits: &[Edit]) -> Vec<u8> {
    let mut out = src.to_vec();
    for e in edits {
        out.splice(e.begin..e.end, e.replacement.iter().copied());
    }
    out
}

/// What `edits.apply` leaves in the buffer it was given.
///
/// It builds each step with `append(contents[:begin], ...)`, which writes into
/// the caller's array as long as the result fits. The caller goes on to use its
/// slice, of the old length: after edits that shorten the text, that is the new
/// text with the end of the old one still behind it. golangci-lint's `run`
/// takes this for the original when it compares; `fmt` passes a copy.
pub(crate) fn overwritten(src: &[u8], edits: &[Edit]) -> Vec<u8> {
    // os.ReadFile: one byte more than the file's size, and at least 512.
    let capacity = (src.len() + 1).max(512);
    let mut array = src.to_vec();
    let mut len = src.len();
    for e in edits {
        let mut tail = e.replacement.clone();
        tail.extend_from_slice(&array[e.end..len]);
        len = e.begin + tail.len();
        if len > capacity {
            // append moved to an array of its own; what follows happens there.
            break;
        }
        if array.len() < len {
            array.resize(len, 0);
        }
        array[e.begin..len].copy_from_slice(&tail);
    }
    array.truncate(src.len());
    array
}

/// `formatFuncDoc`, for the comments that start at `offsets`.
fn format_group(src: &[u8], offsets: &[usize], edits: &mut Vec<Edit>) {
    let mut table = Vec::new();
    // The columns are padded with tabs, to a multiple of four.
    let mut w = tabwriter::Writer::new(&mut table, 1, 4, 1, b'\t', 0);
    let mut found = Vec::new();
    for &begin in offsets {
        let text = comment_text(&src[begin..]);
        let Some((attr, body)) = annotation(&text) else { continue };
        let mut line = b"//\t".to_vec();
        line.extend_from_slice(attr);
        if !body.is_empty() {
            line.push(b'\t');
            line.extend_from_slice(&split_columns(attr, body));
        }
        line.push(b'\n');
        w.write_all(&line).expect("writing to memory");
        found.push((begin, begin + text.len()));
    }
    w.flush().expect("writing to memory");
    drop(w);
    // A form feed in a comment ends a line of the table, too, and moves the
    // following ones to the wrong comments. Upstream does no better.
    for ((begin, end), line) in found.into_iter().zip(table.split(|&b| b == b'\n')) {
        edits.push(Edit { begin, end, replacement: line.to_vec() });
    }
}

/// `ast.Comment.Text` of the comment at the start of `src`, if it is a `//`
/// one; the others are never annotations. Without its carriage returns: the
/// end of a comment is computed from the length of this text.
fn comment_text(src: &[u8]) -> Vec<u8> {
    if !src.starts_with(b"//") {
        return Vec::new();
    }
    src.iter().copied().take_while(|&b| b != b'\n').filter(|&b| b != b'\r').collect()
}

/// `\s` of Go's regexp.
fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// `^\/\/\s+(@[\S.]+)\s*(.*)`
fn annotation(text: &[u8]) -> Option<(&[u8], &[u8])> {
    let rest = text.strip_prefix(b"//")?;
    let at = rest.iter().position(|&b| !is_space(b))?;
    let rest = &rest[at..];
    if at == 0 || rest[0] != b'@' {
        return None;
    }
    let end = rest.iter().position(|&b| is_space(b)).unwrap_or(rest.len());
    if end < 2 {
        return None;
    }
    let (attr, body) = rest.split_at(end);
    let start = body.iter().position(|&b| !is_space(b)).unwrap_or(body.len());
    Some((attr, &body[start..]))
}

/// Whether some line of `src` could be an [`annotation`].
fn may_have_annotations(src: &[u8]) -> bool {
    src.split(|&b| b == b'\n').any(|line| {
        line.windows(2).enumerate().any(|(i, w)| {
            w == b"//"
                && line[i + 2..].iter().find(|&&b| !is_space(b)) == Some(&b'@')
        })
    })
}

/// `splitComment2`: for some attributes, the body with a tab for each run of
/// blanks that is not in quotes or brackets.
fn split_columns(attr: &[u8], body: &[u8]) -> Vec<u8> {
    const SPLIT: [&[u8]; 5] = [b"@param", b"@success", b"@failure", b"@response", b"@header"];
    if !SPLIT.iter().any(|a| attr.eq_ignore_ascii_case(a)) {
        return body.to_vec();
    }
    let mut out = Vec::with_capacity(body.len());
    let mut i = 0;
    while i < body.len() {
        let open = body[i];
        let close = match open {
            b'"' => b'"',
            b'(' => b')',
            b'{' => b'}',
            b'[' => b']',
            b' ' | b'\t' => {
                out.push(b'\t');
                while i < body.len() && matches!(body[i], b' ' | b'\t') {
                    i += 1;
                }
                continue;
            }
            _ => {
                out.push(open);
                i += 1;
                continue;
            }
        };
        let start = i;
        let mut depth = 1;
        i += 1;
        while i < body.len() && depth > 0 {
            if open != close && body[i] == open {
                depth += 1;
            } else if body[i] == close {
                depth -= 1;
            }
            i += 1;
        }
        out.extend_from_slice(&body[start..i]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edited(src: &str) -> String {
        String::from_utf8(apply(src.as_bytes(), &edits(src.as_bytes()).unwrap())).unwrap()
    }

    #[test]
    fn brackets_and_quotes_keep_their_blanks() {
        assert_eq!(split_columns(b"@Param", b"a  b \"x  y\"  F(a  (b  c)  d)  e"), b"a\tb\t\"x  y\"\tF(a  (b  c)  d)\te");
        assert_eq!(split_columns(b"@FAILURE", b"400 \t \"un  closed"), b"400\t\"un  closed");
        assert_eq!(split_columns(b"@Router", b"/a  [get]"), b"/a  [get]");
    }

    #[test]
    fn annotations_follow_the_expression() {
        assert_eq!(annotation(b"// @ID x y"), Some((&b"@ID"[..], &b"x y"[..])));
        assert_eq!(annotation(b"//\t@ID"), Some((&b"@ID"[..], &b""[..])));
        assert_eq!(annotation(b"//@ID x"), None);
        assert_eq!(annotation(b"// @ x"), None);
        assert_eq!(annotation(b"// see @ID x"), None);
        // `\s` is ASCII, and has no vertical tab.
        assert_eq!(annotation("//\u{a0}@ID x".as_bytes()), None);
        assert_eq!(annotation(b"//\x0b@ID x"), None);
    }

    #[test]
    fn carriage_returns_stay_behind_the_comment() {
        assert_eq!(edited("package p\r\n\r\n// @ID  x\r\nvar X int\r\n"), "package p\r\n\r\n//\t@ID\tx\r\nvar X int\r\n");
    }

    #[test]
    fn a_fragment_is_an_error_with_or_without_annotations() {
        assert!(edits(b"var x int\n").is_err());
        assert!(edits(b"// @ID x\nvar x int\n").is_err());
    }

    #[test]
    fn the_overwritten_buffer_keeps_the_old_length() {
        let run = |src: &str| {
            let edits = edits(src.as_bytes()).unwrap();
            let old = String::from_utf8(overwritten(src.as_bytes(), &edits)).unwrap();
            (old, apply(src.as_bytes(), &edits))
        };
        // Shorter by three: the last three bytes are the old ones.
        let (old, new) = run("package p\n\n// @ID    x\nvar X int\n");
        assert_eq!(new, b"package p\n\n//\t@ID\tx\nvar X int\n");
        assert_eq!(old, "package p\n\n//\t@ID\tx\nvar X int\nnt\n");
        // Longer, and there is room: cut off at the old length.
        let (old, _) = run("package p\n\n// @ID x\n// @Description y\nvar X int\n");
        assert_eq!(old, "package p\n\n//\t@ID\t\t\t\tx\n//\t@Description\ty\nvar X i");
        // Longer than the array: nothing is written.
        let long = format!("package p\n\n// @ID x\n// @Description y\n// {}\n", "-".repeat(600));
        // The last comment's edit is of the same length, so it is written; the
        // first one's is not.
        let (old, _) = run(&long);
        assert_eq!(old, long.replace("// @Description y", "//\t@Description\ty"));
    }
}
