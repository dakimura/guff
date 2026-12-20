// The comment tokens of a file, without tokenizing the rest of it
// (PERF_TASKS_V9 §V9-101).
//
// Several linters need only a file's comments: gocritic groups them the way
// go/parser does (which needs the position of the token before each one),
// revive's comment rules read their text. Running the full `Scanner` for that
// decodes every rune, looks every identifier up in the keyword table and
// copies every literal, all to be thrown away. This module walks the bytes
// once, classifying only what can change where a comment starts or which
// token precedes it: string, rune and raw-string literals (which can contain
// `//`), identifiers and keywords, numbers and operators (which decide
// whether a newline inserts a semicolon, and where each token starts).
//
// It is not a second scanner to keep in sync. Anything outside the ASCII
// subset it models — a non-ASCII byte outside a literal or comment, a
// `line ` directive — makes it give up, and `comment_tokens` runs the real
// `Scanner` instead. The unit tests compare the two on every shape.

use std::sync::Arc;

use super::{lossy_string, strip_cr, Scanner, SCAN_COMMENTS};
use crate::position::{File, FileSet};
use crate::token::Token;

/// One comment token, as `Scanner::scan` in [`SCAN_COMMENTS`] mode returns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentToken {
    /// Byte offset of the comment's `/`.
    pub offset: usize,
    /// The literal `Scanner::scan` returns (carriage returns stripped).
    pub text: String,
    /// Byte offset of the last non-comment token before the comment,
    /// automatically inserted semicolons included; `None` when the comment
    /// precedes every token.
    pub prev_tok: Option<usize>,
}

/// Every comment of `src`, in source order, exactly as a [`SCAN_COMMENTS`]
/// scan of `src` reports them.
///
/// When `file` is given (its size must be `src.len()`), its line table is
/// left as that scan leaves it, `//line` directives included, so positions
/// `file.pos(offset)` resolve to the lines the scan would give them.
pub fn comment_tokens(file: Option<&Arc<File>>, src: &[u8]) -> Vec<CommentToken> {
    if let Some(tokens) = fast_comment_tokens(src) {
        if let Some(file) = file {
            fill_lines(file, src);
        }
        return tokens;
    }
    match file {
        Some(file) => scanned_comment_tokens(file, src),
        None => {
            let fset = FileSet::new();
            let file = fset.add_file("", fset.base(), src.len() as i64);
            scanned_comment_tokens(&file, src)
        }
    }
}

/// [`comment_tokens`], grouped exactly as go/parser groups them into
/// `File.Comments` (`ast.CommentGroup`s), without parsing.
///
/// The grouping is `parser.next`'s: a comment on the line of the previous
/// token opens a group that takes only comments starting on the line the
/// group has reached (`consumeCommentGroup(0)`); any other group takes
/// comments starting at most one line after it (`consumeCommentGroup(1)`);
/// any token ends a group. Only a `/*` comment can span lines. Lines are the
/// file's own, not `//line`-adjusted, as `p.file.Line` reads them.
///
/// `file` is filled as [`comment_tokens`] fills it (its size must be
/// `src.len()`), so `file.pos(c.offset)` resolves as a parse would.
pub fn comment_groups(file: &Arc<File>, src: &[u8]) -> Vec<Vec<CommentToken>> {
    let mut groups: Vec<Vec<CommentToken>> = Vec::new();
    let mut slack = 1i64; // 0 for a group opened on the previous token's line
    let mut end_line = 0i64; // where the last group's last comment ends
    let mut last: Option<usize> = None; // offset of the previous comment
    let line = |offset: usize| file.line_for(file.pos(offset as i64), false);
    for c in comment_tokens(Some(file), src) {
        // The last group can still grow when no token came after its last
        // comment.
        let open = last.is_some_and(|l| c.prev_tok.is_none_or(|p| p < l));
        let start = line(c.offset);
        if !(open && start <= end_line + slack) {
            // The previous token's line matters only when a group opens; a
            // line lookup is a binary search, so resolve it only here.
            slack = if c.prev_tok.map_or(0, line) == start { 0 } else { 1 };
            groups.push(Vec::new());
        }
        end_line = start;
        if c.text.as_bytes().get(1) == Some(&b'*') {
            end_line += c.text.bytes().filter(|b| *b == b'\n').count() as i64;
        }
        last = Some(c.offset);
        if let Some(g) = groups.last_mut() {
            g.push(c);
        }
    }
    groups
}

/// [`comment_tokens`] by running the real scanner over the whole file.
pub(crate) fn scanned_comment_tokens(file: &Arc<File>, src: &[u8]) -> Vec<CommentToken> {
    let mut s: Scanner<'_> = Scanner::new();
    s.init(Arc::clone(file), src, None, SCAN_COMMENTS);
    let mut out = Vec::new();
    let mut prev_tok = None;
    loop {
        let (pos, tok, lit) = s.scan();
        match tok {
            Token::EOF => break,
            Token::COMMENT => out.push(CommentToken {
                offset: file.offset(pos) as usize,
                text: lit.into_owned(),
                prev_tok,
            }),
            _ => prev_tok = Some(file.offset(pos) as usize),
        }
    }
    out
}

/// The line table a scan of `src` leaves: a line starts after every `\n`
/// that is not the last byte.
fn fill_lines(file: &Arc<File>, src: &[u8]) {
    let mut lines = file.lines();
    let size = src.len();
    for (i, &b) in src.iter().enumerate() {
        if b == b'\n' && i + 1 < size && lines.last().is_none_or(|&l| (l as usize) < i + 1) {
            lines.push(i as i64 + 1);
        }
    }
    file.set_lines(lines);
}

/// The 25 keywords; only `break`, `continue`, `fallthrough` and `return`
/// insert a semicolon at the end of a line, like an identifier.
fn is_keyword(word: &[u8]) -> bool {
    matches!(
        word,
        b"break"
            | b"case"
            | b"chan"
            | b"const"
            | b"continue"
            | b"default"
            | b"defer"
            | b"else"
            | b"fallthrough"
            | b"for"
            | b"func"
            | b"go"
            | b"goto"
            | b"if"
            | b"import"
            | b"interface"
            | b"map"
            | b"package"
            | b"range"
            | b"return"
            | b"select"
            | b"struct"
            | b"switch"
            | b"type"
            | b"var"
    )
}

fn inserts_semi(word: &[u8]) -> bool {
    !is_keyword(word) || matches!(word, b"break" | b"continue" | b"fallthrough" | b"return")
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The comment tokens of `src`, or `None` when `src` has something this
/// byte-level walk does not model (see the module comment).
pub(crate) fn fast_comment_tokens(src: &[u8]) -> Option<Vec<CommentToken>> {
    let n = src.len();
    let at = |i: usize| if i < n { src[i] } else { 0 };
    // `at` reads 0 past the end; the scanner's EOF is never a byte it
    // compares against, so 0 stands in for it wherever a byte is peeked.
    let mut out = Vec::new();
    let mut insert_semi = false;
    let mut prev_tok: Option<usize> = None;
    let mut i = 0usize;
    while i < n {
        let b = src[i];
        if b >= 0x80 {
            // A non-ASCII letter, a BOM or an illegal character.
            return None;
        }
        let start = i;
        let mut semi = false;
        match b {
            b' ' | b'\t' | b'\r' => {
                i += 1;
                continue;
            }
            b'\n' => {
                if insert_semi {
                    prev_tok = Some(i);
                    insert_semi = false;
                }
                i += 1;
                continue;
            }
            b'/' if at(i + 1) == b'/' || at(i + 1) == b'*' => {
                let mut nl = None;
                let end = if at(i + 1) == b'/' {
                    src[i + 2..].iter().position(|&c| c == b'\n').map_or(n, |p| i + 2 + p)
                } else {
                    let mut j = i + 2;
                    loop {
                        if j >= n {
                            break n;
                        }
                        let c = src[j];
                        if c == b'\n' && nl.is_none() {
                            nl = Some(j);
                        }
                        j += 1;
                        if c == b'*' && at(j) == b'/' {
                            break j + 1;
                        }
                    }
                };
                let raw = &src[i..end];
                if raw[2..].starts_with(b"line ") {
                    return None;
                }
                out.push(CommentToken {
                    offset: i,
                    text: comment_literal(raw),
                    prev_tok,
                });
                // A `/*` comment spanning lines ends the line as a newline
                // would; the semicolon is reported after the comment, at its
                // first newline. A `//` comment leaves the newline after it.
                if let (true, Some(nl)) = (insert_semi, nl) {
                    prev_tok = Some(nl);
                    insert_semi = false;
                }
                i = end;
                continue;
            }
            b'"' | b'\'' => {
                let quote = b;
                let mut j = i + 1;
                while j < n {
                    let c = src[j];
                    if c == b'\n' {
                        break;
                    }
                    j += 1;
                    if c == quote {
                        break;
                    }
                    // An escape consumes the byte after `\` unless it ends
                    // the line; whatever else it consumes (digits) cannot
                    // be a quote, a backslash or a newline.
                    if c == b'\\' && j < n && src[j] != b'\n' {
                        j += 1;
                    }
                }
                i = j;
                semi = true;
            }
            b'`' => {
                i = src[i + 1..].iter().position(|&c| c == b'`').map_or(n, |p| i + 2 + p);
                semi = true;
            }
            b'0'..=b'9' => {
                i = number_end(src, i);
                semi = true;
            }
            b'.' if at(i + 1).is_ascii_digit() => {
                i = number_end(src, i);
                semi = true;
            }
            b'.' => {
                i += if at(i + 1) == b'.' && at(i + 2) == b'.' { 3 } else { 1 };
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let mut j = i + 1;
                while j < n && is_ident_byte(src[j]) {
                    j += 1;
                }
                if at(j) >= 0x80 {
                    return None; // the identifier may go on with a Unicode letter
                }
                semi = inserts_semi(&src[i..j]);
                i = j;
            }
            b')' | b']' | b'}' => {
                i += 1;
                semi = true;
            }
            b'+' | b'-' => {
                let c = at(i + 1);
                if c == b {
                    i += 2;
                    semi = true; // `++` / `--`
                } else {
                    i += if c == b'=' { 2 } else { 1 };
                }
            }
            b'<' => {
                i += match (at(i + 1), at(i + 2)) {
                    (b'-', _) | (b'=', _) => 2,
                    (b'<', b'=') => 3,
                    (b'<', _) => 2,
                    _ => 1,
                };
            }
            b'>' => {
                i += match (at(i + 1), at(i + 2)) {
                    (b'=', _) => 2,
                    (b'>', b'=') => 3,
                    (b'>', _) => 2,
                    _ => 1,
                };
            }
            b'&' => {
                i += match (at(i + 1), at(i + 2)) {
                    (b'^', b'=') => 3,
                    (b'^', _) | (b'=', _) | (b'&', _) => 2,
                    _ => 1,
                };
            }
            b'|' => {
                i += if matches!(at(i + 1), b'=' | b'|') { 2 } else { 1 };
            }
            b'*' | b'/' | b'%' | b'^' | b'=' | b'!' | b':' => {
                i += if at(i + 1) == b'=' { 2 } else { 1 };
            }
            b',' | b';' | b'(' | b'[' | b'{' | b'~' => i += 1,
            _ => {
                // An illegal character: a token that keeps the line's
                // semicolon state.
                i += 1;
                semi = insert_semi;
            }
        }
        prev_tok = Some(start);
        insert_semi = semi;
    }
    Some(out)
}

/// End of the number literal starting at `i` (`Scanner::scan_number`'s
/// extent; its errors do not change where it stops).
fn number_end(src: &[u8], mut i: usize) -> usize {
    let at = |i: usize| if i < src.len() { src[i] } else { 0 };
    let decimal = |i: &mut usize| {
        while at(*i).is_ascii_digit() || at(*i) == b'_' {
            *i += 1;
        }
    };
    let hex = |i: &mut usize| {
        while at(*i).is_ascii_hexdigit() || at(*i) == b'_' {
            *i += 1;
        }
    };
    let mut is_hex = false;
    if at(i) != b'.' {
        if at(i) == b'0' {
            i += 1;
            match at(i) | 0x20 {
                b'x' => {
                    i += 1;
                    is_hex = true;
                }
                b'o' | b'b' => i += 1,
                _ => {}
            }
        }
        if is_hex { hex(&mut i) } else { decimal(&mut i) }
    }
    if at(i) == b'.' {
        i += 1;
        if is_hex { hex(&mut i) } else { decimal(&mut i) }
    }
    if matches!(at(i) | 0x20, b'e' | b'p') && at(i).is_ascii_alphabetic() {
        i += 1;
        if matches!(at(i), b'+' | b'-') {
            i += 1;
        }
        decimal(&mut i);
    }
    if at(i) == b'i' {
        i += 1;
    }
    i
}

/// `Scanner::scan_comment`'s literal for the comment bytes `raw`: a `//`
/// comment loses one trailing `\r`, then every `\r` is stripped (from a `/*`
/// comment, as `strip_cr` does for one).
fn comment_literal(raw: &[u8]) -> String {
    let mut num_cr = raw.iter().filter(|&&c| c == b'\r').count();
    if num_cr == 0 {
        return lossy_string(raw.to_vec());
    }
    let mut lit = raw;
    if lit[1] == b'/' && lit.last() == Some(&b'\r') {
        lit = &lit[..lit.len() - 1];
        num_cr -= 1;
    }
    if num_cr > 0 {
        lossy_string(strip_cr(lit, lit[1] == b'*'))
    } else {
        lossy_string(lit.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fast walk agrees with the scanner: same comments, same previous
    /// tokens, same line table. Returns whether the fast walk handled `src`.
    fn check(src: &[u8]) -> bool {
        let fset = FileSet::new();
        let slow_file = fset.add_file("a.go", fset.base(), src.len() as i64);
        let want = scanned_comment_tokens(&slow_file, src);
        let fset2 = FileSet::new();
        let fast_file = fset2.add_file("a.go", fset2.base(), src.len() as i64);
        let got = comment_tokens(Some(&fast_file), src);
        assert_eq!(got, want, "src = {:?}", String::from_utf8_lossy(src));
        assert_eq!(
            fast_file.lines(),
            slow_file.lines(),
            "lines, src = {:?}",
            String::from_utf8_lossy(src)
        );
        assert_eq!(comment_tokens(None, src), want);
        fast_comment_tokens(src).is_some()
    }

    #[test]
    fn shapes_match_the_scanner() {
        let fast = [
            "",
            "\n",
            "package p\n",
            "// a\npackage p // b\n",
            "package p\n\n// a\n// b\n\n// c\nfunc f() {}\n",
            "x := 1 // a\n// b\ny\n",
            "x := `a\nb` // c\n",
            "x := `a\nb` /* c */ + y\n",
            "x := 1 /* a\n b */ /* c */\n",
            "x := 1 /* a */ /* b\n */ y\n",
            "return /* a\n*/ // b\n",
            "if x {\n\t// c\n\tg()\n}\n",
            "s := \"// not\" // yes\n",
            "s := \"a\\\"// not\" // yes\n",
            "s := \"a\\\\\" // yes\n",
            "r := '\"' // a\nr2 := '\\'' // b\n",
            "s := \"unterminated // x\ny // z\n",
            "r := 'ab // x\n// y\n",
            "s := \"esc \\\n// z\n",
            "raw := `// not\n/* not */` // yes\n",
            "raw := `unterminated // x\n",
            "/* unterminated\n// x\n",
            "// no newline at end",
            "x++ // a\nx-- // b\nx+=1 // c\ny = - // d\n",
            "a<-b // a\na<--b // b\na<<=1 // c\na&^=b // d\n",
            "a := 0x1e+2 // a\nb := 1e+2 // b\nc := 0b1e+2 // c\nd := .5i // e\ne := 1. // f\nf := 0x1p-2 // g\n",
            "x...y // a\na.b // b\n",
            "break // a\ncontinue // b\nfallthrough // c\nreturn // d\ngoto // e\nfunc // f\n",
            "a @ // x\n$ // y\n",
            "x // a\r\n/* b\r\n c */\r\n",
            "x // a\r\r\n",
            "a/b /= c // d\n",
            "a */ b // c\n",
            "/*/ x */ y // z\n",
            "x\t \r\n// a\n",
            "f(\n\t1, // a\n\t2, /* b */\n)\n",
            "x := 1 /**/\n// y\n",
            "a\x00 // nul\n",
        ];
        for src in fast {
            assert!(check(src.as_bytes()), "expected the fast walk: {src:?}");
        }
        let fallback = [
            "//line a.go:10\npackage p // x\n",
            "package p\n/*line a.go:3*/ x // y\n",
            "\u{feff}package p // bom\n",
            "var é = 1 // a\n",
            "var aé = 1 // a\n",
            "x := 1é // a\n",
            "x \u{201c}a\u{201d} // curly\n",
        ];
        for src in fallback {
            assert!(!check(src.as_bytes()), "expected a fallback: {src:?}");
        }
        // Non-ASCII inside literals and comments stays on the fast walk.
        assert!(check("s := \"é // x\" // é\nr := 'é' /* é\n */\n".as_bytes()));
        // Invalid UTF-8 inside a comment.
        assert!(check(b"x // \xff\xfe\n/* \xc0 */ y\n"));
    }

    /// `comment_groups` against go/parser's `File.comments` on valid files.
    #[test]
    fn groups_match_the_parser() {
        let srcs = [
            "package p\n",
            "// a\n// b\n\n// c\npackage p // d\n// e\n",
            "package p\n\nimport \"fmt\" // fmt\n// next\n\n/* a */ /* b */\n/* c\n*/\n// d\n\nvar x = 1 /* e */ /* f */ // g\n// h\nvar y = 2\n",
            "package p\n\nfunc f() {\n\t// a\n\t// b\n\tx := 1 // c\n\t// d\n\n\t// e\n\t_ = x /* f\n\t*/ // g\n\t// h\n}\n",
            "package p\n\nconst (\n\t// Deprecated: c1.\n\tc1 = 1\n\tc2 = 2 // c2 trailing\n\t// after c2\n)\n// detached at the end",
            "package p\n\nvar v = func() int {\n\t// inside\n\treturn 1 // r\n}() // call\n\n// lead\n// lead2\nfunc g(a int, /* b */ c int) {} // tail\n",
            "package p\n\nfunc f() {\n\tif true { // open\n\t\t// body\n\t} // close\n\t/* x */ y := 1 /* z */\n\t_ = y\n}\n",
            "package p\n\nvar s = `a\n// not\nb` // yes\n// next line\n",
            "//line a.go:10\npackage p // x\n// y\n\nfunc f() {\n//line b.go:1\n\t// z\n}\n",
            "\u{feff}package p // bom\n// é\nvar é = 1 // a\n",
            "package p\r\n\r\n// a\r\n// b\r\nvar x = 1 // c\r\n/* d\r\n */ // e\r\n",
            "package p\n\nfunc f() {\n\treturn\n\t// after return\n}\n\nfunc g() int {\n\treturn 1 /* a\n\t*/\n\t// b\n}\n",
            "package p\n\nvar _ = f(a, // x\n\t// y\n\tb, /* z */\n\t// w\n)\n",
            "package p\n\nvar _ = f( /* a\n */ // b\n\t// c\n\t1)\n",
        ];
        for src in srcs {
            let fset = FileSet::new();
            let parsed =
                crate::parser::parse_file(&fset, "a.go", src.as_bytes(), crate::parser::COMMENTS_ONLY)
                    .unwrap_or_else(|e| panic!("{e:?}: {src:?}"));
            let pf = fset.file(parsed.pos()).unwrap();
            let want: Vec<Vec<(usize, String)>> = parsed
                .comments
                .iter()
                .map(|g| g.list.iter().map(|c| (pf.offset(c.slash) as usize, c.text.clone())).collect())
                .collect();
            let fset2 = FileSet::new();
            let file = fset2.add_file("a.go", fset2.base(), src.len() as i64);
            let got: Vec<Vec<(usize, String)>> = comment_groups(&file, src.as_bytes())
                .into_iter()
                .map(|g| g.into_iter().map(|c| (c.offset, c.text)).collect())
                .collect();
            assert_eq!(got, want, "src = {src:?}");
            assert_eq!(file.lines(), pf.lines(), "lines, src = {src:?}");
        }
    }

    /// Random token soups: every fragment that changes where a comment
    /// starts or which token precedes it, glued without separators too.
    #[test]
    fn random_soups_match_the_scanner() {
        const FRAGS: &[&str] = &[
            " ", "\t", "\n", "\r\n", "\r", "x", "_y1", "0", "07", "0x", "0xaE", "1e", "1E-", "+", "-",
            "++", "--", "=", "<", "-", ">", "&", "^", "|", "!", ":", "*", "/", "%", ".", "..",
            "...", "5", "i", "p", ")", "]", "}", "(", "{", "[", ",", ";", "~", "\"", "'", "`",
            "\\", "//", "/*", "*/", "// c\n", "/* c */", "/* c\n d */", "\"s\"", "'r'", "`raw`",
            "`r\naw`", "break", "return", "func", "if", "goto", "@", "#", "é", "line ", "\x00",
            "o", "b", "X", "0o7", "0B1", "\\u12", "\\U", "\\8", "8", "\x0b", "\x0c",
        ];
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut fast = 0;
        for _ in 0..20_000 {
            let len = (next() % 24) as usize;
            let mut src = String::new();
            for _ in 0..len {
                src.push_str(FRAGS[(next() % FRAGS.len() as u64) as usize]);
            }
            if check(src.as_bytes()) {
                fast += 1;
            }
        }
        // Most soups have to reach the fast walk for the test to mean much.
        assert!(fast > 10_000, "only {fast} of 20000 soups took the fast walk");
    }
}
