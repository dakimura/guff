//! `fmt --diff-colored`: chroma's `quick.Highlight(patch, "diff", "terminal",
//! "native")` (v2.27.0).

/// The escape sequences the `terminal` formatter (8 colors) picks for the
/// `native` style's token types.
const TEXT: &str = "\x1b[37m";
const HEADING: &str = "\x1b[1m\x1b[1m\x1b[37m";
const SUBHEADING: &str = "\x1b[4m\x1b[1m\x1b[37m";
const STRONG: &str = "\x1b[1m\x1b[37m";
const DELETED: &str = "\x1b[1m\x1b[31m";
const INSERTED: &str = "\x1b[32m";

/// The patch with every line in its color.
pub(crate) fn diff(patch: &[u8]) -> String {
    let text = ensure_lf(&go_string(patch));
    let mut out = String::with_capacity(text.len() * 2);
    // The lexer ends the text with a newline when it has none.
    for line in text.split_terminator('\n') {
        out.push_str(token(line));
        out.push_str(line);
        out.push_str("\x1b[0m\n");
    }
    out
}

/// The rules of `lexers/embedded/diff.xml`, first match first.
fn token(line: &str) -> &'static str {
    match line.as_bytes() {
        [b' ', ..] => TEXT,
        _ if is_ed_command(line) => SUBHEADING,
        b"---" => STRONG,
        [b'<', b' ', ..] | [b'-', ..] => DELETED,
        [b'>', b' ', ..] | [b'+', ..] => INSERTED,
        [b'!', ..] => STRONG,
        [b'@', ..] => SUBHEADING,
        [b'=', ..] => HEADING,
        _ if ["Index", "index", "diff"].iter().any(|p| line.starts_with(p)) => HEADING,
        _ => TEXT,
    }
}

/// `\d+(,\d+)?(a|c|d)\d+(,\d+)?`, the whole line.
fn is_ed_command(line: &str) -> bool {
    // .NET's `\d` is any decimal digit; a line of a patch starts with one only
    // after a carriage return, so ASCII will do.
    let range = |s: &str| {
        let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
        match s.split_once(',') {
            Some((a, b)) => number(a) && number(b),
            None => number(s),
        }
    };
    line.split_once(['a', 'c', 'd']).is_some_and(|(a, b)| range(a) && range(b))
}

/// chroma's `ensureLF`: `\r\n` and a lone `\r` are both a newline.
fn ensure_lf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// `string([]rune(s))`: one U+FFFD per byte that is not UTF-8.
fn go_string(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        out.push_str(chunk.valid());
        out.extend(chunk.invalid().iter().map(|_| '\u{FFFD}'));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every rule, as chroma v2.27.0 prints it.
    #[test]
    fn every_kind_of_line() {
        let patch = b"diff a.go.orig a.go\n--- a.go.orig\n+++ a.go\n@@ -1,2 +1,2 @@\n ctx\n\
            -old\n+new\n---\n-\n+\n!x\n=x\nindex 1\nIndex 2\n< a\n> b\n<a\n1,2c3\n1a2,3\n1x2\n\
            \\ No newline at end of file\n\n+cr\r\n-a\rb\n+\xff\xe2\x82\n+end";
        let want = "\
\x1b[1m\x1b[1m\x1b[37mdiff a.go.orig a.go\x1b[0m
\x1b[1m\x1b[31m--- a.go.orig\x1b[0m
\x1b[32m+++ a.go\x1b[0m
\x1b[4m\x1b[1m\x1b[37m@@ -1,2 +1,2 @@\x1b[0m
\x1b[37m ctx\x1b[0m
\x1b[1m\x1b[31m-old\x1b[0m
\x1b[32m+new\x1b[0m
\x1b[1m\x1b[37m---\x1b[0m
\x1b[1m\x1b[31m-\x1b[0m
\x1b[32m+\x1b[0m
\x1b[1m\x1b[37m!x\x1b[0m
\x1b[1m\x1b[1m\x1b[37m=x\x1b[0m
\x1b[1m\x1b[1m\x1b[37mindex 1\x1b[0m
\x1b[1m\x1b[1m\x1b[37mIndex 2\x1b[0m
\x1b[1m\x1b[31m< a\x1b[0m
\x1b[32m> b\x1b[0m
\x1b[37m<a\x1b[0m
\x1b[4m\x1b[1m\x1b[37m1,2c3\x1b[0m
\x1b[4m\x1b[1m\x1b[37m1a2,3\x1b[0m
\x1b[37m1x2\x1b[0m
\x1b[37m\\ No newline at end of file\x1b[0m
\x1b[37m\x1b[0m
\x1b[32m+cr\x1b[0m
\x1b[1m\x1b[31m-a\x1b[0m
\x1b[37mb\x1b[0m
\x1b[32m+\u{fffd}\u{fffd}\u{fffd}\x1b[0m
\x1b[32m+end\x1b[0m
";
        assert_eq!(diff(patch), want);
    }
}
