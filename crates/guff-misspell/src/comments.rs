//! Where the comments of a Go source are, as `text/scanner` sees them.

use std::ops::Range;

/// The comments of `src`, in order: what `scanner.Comment` tokens cover in
/// `ReplaceGo`, with `ScanChars | ScanStrings | ScanRawStrings | ScanComments`.
///
/// Identifiers, numbers and operators need no scanning: none of them can hold a
/// quote or a slash that starts a comment.
pub fn comment_spans(src: &str) -> Vec<Range<usize>> {
    let b = src.as_bytes();
    let find = |from: usize, byte: u8| {
        b[from..]
            .iter()
            .position(|&c| c == byte)
            .map_or(b.len(), |n| from + n)
    };
    let mut spans = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            quote @ (b'"' | b'\'') => {
                i += 1;
                // An unterminated literal ends before the newline.
                while i < b.len() && b[i] != b'\n' {
                    if b[i] == quote {
                        i += 1;
                        break;
                    }
                    let escape = b[i] == b'\\'
                        && b.get(i + 1).is_some_and(|&c| c == quote || c == b'\\');
                    i += if escape { 2 } else { 1 };
                }
            }
            b'`' => i = (find(i + 1, b'`') + 1).min(b.len()),
            b'/' if b.get(i + 1) == Some(&b'/') => {
                let end = find(i, b'\n');
                spans.push(i..end);
                i = end;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let end = src[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
                spans.push(i..end);
                i = end;
            }
            _ => i += 1,
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comments(src: &str) -> Vec<&str> {
        comment_spans(src).into_iter().map(|r| &src[r]).collect()
    }

    #[test]
    fn literals_hide_comment_markers() {
        for (src, want) in [
            ("a // b\n// c", &["// b", "// c"][..]),
            ("a /* b\n */ c /**/ d /*/ e */", &["/* b\n */", "/**/", "/*/ e */"]),
            ("a /* b", &["/* b"]),
            ("// a /* b\nc // d */", &["// a /* b", "// d */"]),
            ("/* // a */ b // c", &["/* // a */", "// c"]),
            (r#"x("// a", "/*") // b"#, &["// b"]),
            (r#"x("\"// a", "\\") // b"#, &["// b"]),
            (r#"x('"', '\'', '\\', '/') // b"#, &["// b"]),
            ("x(`// a\n\\`) // b", &["// b"]),
            ("x := \"a // b\n// c", &["// c"]),
            ("`a // b", &[]),
            ("a / b", &[]),
            ("a /", &[]),
            ("\"a\\", &[]),
        ] {
            assert_eq!(comments(src), want, "{src:?}");
        }
    }
}
