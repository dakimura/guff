//! Strip URLs, paths, emails, and hostnames before spell-checking word positions.
//!
//! Port of `misspell/notwords.go` and `misspell/url.go` (simplified).

use regex::Regex;
use std::borrow::Cow;
use std::sync::LazyLock;

static RE_EMAIL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[[:alnum:]_.%+-]+@[[:alnum:]-.]+\.[[:alpha:]]{2,6}[^[:alpha:]]").unwrap());
static RE_HOST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([[:alnum:]-]+\.)+[[:alpha:]]{2,63}").unwrap());
static RE_BACKSLASH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\[[:lower:]]").unwrap());
/// Upstream's `\s` and `\S`, written out: Go's are ASCII-only (and leave `\v`
/// out), so a URL runs through U+00A0 or U+3000 there.
static RE_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(https?|ftp)://(-\.)?([^\t\n\f\r /?.#]+\.?)+(/[^\t\n\f\r ]*)?").unwrap()
});

fn replace_with_blanks(s: &str) -> String {
    " ".repeat(s.len())
}

/// Hosts with an upper-case letter stay (`fmt.Println` is code, not a host).
fn replace_host(s: &str) -> Option<String> {
    if s.bytes().any(|c| c.is_ascii_uppercase()) {
        None
    } else {
        Some(replace_with_blanks(s))
    }
}

/// Port of `RemovePath`: what decides is the byte *before* the slash, so
/// `/usr/bin` after a space is a path and `and/or` is two words.
fn remove_path(s: &str) -> Cow<'_, str> {
    if !s.as_bytes().contains(&b'/') {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while !rest.is_empty() {
        let Some(slash) = rest.find('/') else {
            out.push_str(rest);
            break;
        };
        // May land inside a multi-byte character, which is the default branch.
        let idx = slash.saturating_sub(1);
        let chclass = match rest.as_bytes().get(idx) {
            Some(b'/') | Some(b' ') | Some(b'\n') | Some(b'\t') | Some(b'\r') => " \n\r\t",
            Some(b'[') => "]\n",
            Some(b'(') => ")\n",
            _ => {
                // Not reached with `slash == 0`: the byte is a slash then.
                out.push_str(&rest[..slash + 1]);
                rest = &rest[slash + 1..];
                continue;
            }
        };
        if let Some(endx) = rest[idx + 1..].find(|c: char| chclass.contains(c)) {
            out.push_str(&rest[..idx + 1]);
            out.push_str(&" ".repeat(endx));
            rest = &rest[idx + endx + 1..];
        } else {
            out.push_str(rest);
            break;
        }
    }
    Cow::Owned(out)
}

/// `re.replace_all(s, |caps| repl(&caps[0]))`, but driven by `find_iter`.
///
/// Every replacement here reads only the whole match, and a closure passed to
/// `replace_all` makes the regex crate resolve capture groups for each match —
/// for `RE_HOST`'s repeated group that is the bounded backtracker, which was
/// most of misspell's regex time. `find_iter` reports the same leftmost-first
/// matches without the groups. `repl` returns `None` when the match stays as it
/// is, so a line whose matches are all kept is not copied at all.
fn replace_matches<'a>(
    s: Cow<'a, str>,
    re: &Regex,
    repl: impl Fn(&str) -> Option<String>,
) -> Cow<'a, str> {
    let mut out: Option<String> = None;
    let mut last = 0;
    for m in re.find_iter(&s) {
        let Some(rep) = repl(m.as_str()) else {
            continue;
        };
        let buf = out.get_or_insert_with(|| String::with_capacity(s.len()));
        buf.push_str(&s[last..m.start()]);
        buf.push_str(&rep);
        last = m.end();
    }
    match out {
        None => s,
        Some(mut buf) => {
            buf.push_str(&s[last..]);
            Cow::Owned(buf)
        }
    }
}

fn blanks(s: &str) -> Option<String> {
    Some(replace_with_blanks(s))
}

fn strip_url(s: Cow<'_, str>) -> Cow<'_, str> {
    // Scheme always contains "://"; skip the URL regex otherwise.
    if !s.contains("://") {
        return s;
    }
    replace_matches(s, &RE_URL, blanks)
}

/// Blank out substrings that should not be spell-checked.
///
/// `s` is a line **with its newline**: `RE_EMAIL` needs a character after the
/// address, and a path with nothing after it is not blanked.
///
/// Returns `Cow::Borrowed` when the line needs no redaction, avoiding the
/// previous per-line chain of ~5 owned `String`s on the common path.
pub fn remove_not_words(s: &str) -> Cow<'_, str> {
    let bytes = s.as_bytes();
    let has_slash = bytes.contains(&b'/');
    let has_at = bytes.contains(&b'@');
    let has_dot = bytes.contains(&b'.');
    let has_bs = bytes.contains(&b'\\');

    // Host / URL / path / email / escape redaction all require at least one
    // of these markers. Plain prose lines skip every regex.
    if !has_slash && !has_at && !has_dot && !has_bs {
        return Cow::Borrowed(s);
    }

    let mut out: Cow<'_, str> = Cow::Borrowed(s);

    if has_slash {
        out = strip_url(out);
        out = match out {
            Cow::Borrowed(b) => remove_path(b),
            Cow::Owned(o) => match remove_path(&o) {
                Cow::Borrowed(_) => Cow::Owned(o),
                Cow::Owned(o2) => Cow::Owned(o2),
            },
        };
    }

    if has_at {
        out = replace_matches(out, &RE_EMAIL, blanks);
    }

    if has_dot {
        out = replace_matches(out, &RE_HOST, replace_host);
    }

    if has_bs {
        out = replace_matches(out, &RE_BACKSLASH, blanks);
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_line_is_borrowed() {
        let s = "grill brocoli now";
        match remove_not_words(s) {
            Cow::Borrowed(b) => assert_eq!(b, s),
            Cow::Owned(_) => panic!("expected borrowed for plain line"),
        }
    }

    #[test]
    fn url_is_blanked() {
        let s = "see https://example.com/foo for docs";
        let out = remove_not_words(s);
        assert!(!out.contains("example"));
        assert_eq!(out.len(), s.len());
    }

    #[test]
    fn email_is_blanked() {
        let s = "contact user@example.com please";
        let out = remove_not_words(s);
        assert!(!out.contains("user@example"));
        assert_eq!(out.len(), s.len());
    }

    #[test]
    fn backslash_escape_is_blanked() {
        let s = r"path \n next";
        let out = remove_not_words(s);
        assert!(!out.as_ref().contains("\\n"));
        assert_eq!(out.len(), s.len());
    }

    /// The `replace_all`-with-captures chain this module used before
    /// `replace_matches`, kept to pin that the rewrite is output-identical.
    fn reference(s: &str) -> String {
        let mut out = s.to_string();
        if out.contains('/') {
            if out.contains("://") {
                out = RE_URL
                    .replace_all(&out, |c: &regex::Captures| replace_with_blanks(&c[0]))
                    .into_owned();
            }
            out = remove_path(&out).into_owned();
        }
        if s.contains('@') {
            out = RE_EMAIL
                .replace_all(&out, |c: &regex::Captures| replace_with_blanks(&c[0]))
                .into_owned();
        }
        if s.contains('.') {
            out = RE_HOST
                .replace_all(&out, |c: &regex::Captures| {
                    replace_host(&c[0]).unwrap_or_else(|| c[0].to_string())
                })
                .into_owned();
        }
        if s.contains('\\') {
            out = RE_BACKSLASH
                .replace_all(&out, |c: &regex::Captures| replace_with_blanks(&c[0]))
                .into_owned();
        }
        out
    }

    #[test]
    fn find_iter_rewrite_matches_replace_all() {
        let lines = [
            "",
            "plain prose with no markers",
            "End of sentence.",
            "fmt.Println(x) and os.path.join and a.b.c",
            "version 1.5 and 1.2.3 and v1.beta",
            "trailing dot only.",
            ".leading and ..double.. and -.x and x-.y",
            "visit example.com or golang.org/x/tools today",
            "Mixed Example.Com and example.COM and EXAMPLE.com",
            "mail user@example.com, other@host.org; bad@x",
            "a@b.c and foo@bar.baz.qux1 and x@y.zz.",
            "see https://example.com/foo?q=1#frag and HTTP://Example.org/A",
            "ftp://files.example.net/pub and https://-.x/ and http://a.b.c./d",
            "paths /usr/bin and ./a/b and ../c [/d/e] (/f/g) and /tmp",
            "escapes \\n \\t \\X and \\\\ and trailing \\",
            "all: https://u.example.com/p user@mail.example.com /x/y a.bc \\q",
            "typo in host recieve.example.com and plain recieve",
            "comment // the reciever.go file in pkg/reciever/x.go",
            "dots..in..a..row.and.more.words",
            "caf\u{e9}.example.com and naïve.org and ünï.côdé",
            "a.b@c.d.ef! x@y.com.",
            "x.y.z.w.v.u.t.s.r.q.p.o.n.m.l.k.j.i.h.g.f.e.d.c.b.aa",
        ];
        for line in lines {
            assert_eq!(remove_not_words(line).as_ref(), reference(line), "{line:?}");
        }
    }

    #[test]
    fn paths_depend_on_the_byte_before_the_slash() {
        for (line, want) in [
            ("and/recieve x\n", "and/recieve x\n"),
            ("a /usr/lib b\n", "a          b\n"),
            ("/usr/lib b\n", "/        b\n"),
            ("(/x y) z\n", "(    ) z\n"),
            ("[/x y] z\n", "[    ] z\n"),
            // Unclosed: up to the end of the line.
            ("(/x y z\n", "(      \n"),
            // Nothing ends the path.
            ("a /usr/lib", "a /usr/lib"),
            // The slash follows a multi-byte character.
            ("\u{e9}/lib /b\n", "\u{e9}/lib   \n"),
        ] {
            assert_eq!(remove_path(line), want, "{line:?}");
        }
    }

    #[test]
    fn url_ends_at_ascii_space_only() {
        let s = "https://a.example/b\u{3000}c\u{a0}d e\n";
        assert_eq!(remove_not_words(s), format!("{} e\n", " ".repeat(s.len() - 3)));
    }

    #[test]
    fn email_needs_a_byte_after_it() {
        assert_eq!(remove_not_words("me@ab.cd\n"), " ".repeat(9));
        assert_eq!(remove_not_words("me@Ab.cd"), "me@Ab.cd");
    }

    #[test]
    fn kept_hosts_are_not_copied() {
        let s = "fmt.Println(os.Args) and strings.ToLower(x)";
        assert!(matches!(remove_not_words(s), Cow::Borrowed(_)));
    }
}
