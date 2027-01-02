//! Port of [`github.com/gobwas/glob`](https://github.com/gobwas/glob) v1.0.0's
//! `glob.Compile(pattern, separators...)`: [`compile`] is the form without
//! separators (protogetter's `skip-files`, wrapcheck's
//! `ignore-package-globs`), [`compile_with_separators`] the one depguard's
//! `files` uses (`glob.Compile(exp, '/')`).
//!
//! The lexer (`syntax/lexer.go`) and the parsing half of `compile`
//! (`parse.go`) are ported token for token, because they decide which
//! patterns are errors and what the error says: a pattern that does not
//! compile fails the whole run upstream with
//! `invalid glob pattern: glob: syntax error at <offset>: <reason>`, the
//! offset being the lexer's byte position when the error surfaced
//! (`SyntaxError`). The quirks that come with them:
//!
//! * `[...]` negates with `!` only; `[^a]` is the set `{^, a}`.
//! * `,` and `}` are plain text outside braces, and so is `]` outside a range.
//! * an unclosed `{` (`{a,b`, `a{`) fails with ``unclosed `{` `` and a trailing
//!   `\` with `trailing backslash` (v0.2.3 accepted both).
//! * `[]`, `[!]` and a range mixing a span with other characters fail with
//!   `could not parse range`; `[z-a]` fails with
//!   `range hi character is less than lo`.
//!
//! Matching is done here by translating the tree to a regular expression.
//! Without separators `*` and `**` both match any string, `/` included. With
//! separators `*` (`starMatcher{Sep}`) and `?` (`charMatcher{Sep}`) stop at
//! them while `**` still does not, and `[...]` ignores them (`[!a]` matches
//! a separator: v1.0.0's range matchers carry no `Sep`). That matches
//! v1.0.0's backtracking matcher, which (unlike v0.2.3) no longer
//! mis-optimises `{a*,b}x`, `{**/,}x.go` or `*{,_gen}.go`. Invalid UTF-8
//! (the lexer's `invalid UTF-8 sequence`) cannot reach here: settings are
//! Rust strings.

use regex::Regex;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Text(String),
    Any,
    Super,
    Single,
    Not,
    Separator,
    RangeOpen,
    RangeClose,
    RangeLo(char),
    RangeBetween,
    RangeHi(char),
    TermsOpen,
    TermsClose,
    Eof,
    Error(String),
}

struct Lexer<'a> {
    data: &'a [char],
    /// `offsets[i]` is the byte offset of `data[i]`, plus one entry for the
    /// end of the pattern.
    offsets: Vec<usize>,
    pos: usize,
    err: Option<String>,
    tokens: std::collections::VecDeque<Token>,
    terms_level: usize,
}

const IN_TEXT_BREAKERS: &[char] = &['?', '*', '[', '{'];
const IN_TERMS_BREAKERS: &[char] = &['?', '*', '[', '{', '}', ','];

impl<'a> Lexer<'a> {
    fn new(data: &'a [char]) -> Self {
        let mut offsets = Vec::with_capacity(data.len() + 1);
        let mut off = 0;
        for c in data {
            offsets.push(off);
            off += c.len_utf8();
        }
        offsets.push(off);
        Self {
            data,
            offsets,
            pos: 0,
            err: None,
            tokens: std::collections::VecDeque::new(),
            terms_level: 0,
        }
    }

    fn next(&mut self) -> Token {
        loop {
            if let Some(err) = &self.err {
                return Token::Error(err.clone());
            }
            if let Some(t) = self.tokens.pop_front() {
                return t;
            }
            self.fetch_item();
        }
    }

    /// `Lexer.Offset`: the byte offset the lexer stopped at.
    fn offset(&self) -> usize {
        self.offsets[self.pos]
    }

    fn read(&mut self) -> Option<char> {
        let r = self.data.get(self.pos).copied();
        if r.is_some() {
            self.pos += 1;
        }
        r
    }

    fn peek(&self) -> Option<char> {
        self.data.get(self.pos).copied()
    }

    fn unread(&mut self) {
        self.pos -= 1;
    }

    fn fetch_item(&mut self) {
        let Some(r) = self.read() else {
            self.tokens.push_back(Token::Eof);
            return;
        };
        let in_terms = self.terms_level > 0;
        match r {
            '{' => {
                self.terms_level += 1;
                self.tokens.push_back(Token::TermsOpen);
            }
            ',' if in_terms => self.tokens.push_back(Token::Separator),
            '}' if in_terms => {
                self.tokens.push_back(Token::TermsClose);
                self.terms_level -= 1;
            }
            '[' => {
                self.tokens.push_back(Token::RangeOpen);
                self.fetch_range();
            }
            '?' => self.tokens.push_back(Token::Single),
            '*' => {
                if self.peek() == Some('*') {
                    self.pos += 1;
                    self.tokens.push_back(Token::Super);
                } else {
                    self.tokens.push_back(Token::Any);
                }
            }
            _ => {
                self.unread();
                let breakers = if in_terms { IN_TERMS_BREAKERS } else { IN_TEXT_BREAKERS };
                self.fetch_text(breakers);
            }
        }
    }

    fn fetch_range(&mut self) {
        let mut want_hi = false;
        let mut want_close = false;
        let mut seen_not = false;
        loop {
            let Some(r) = self.read() else {
                self.err = Some("unexpected end of input".into());
                return;
            };
            if want_close {
                if r != ']' {
                    self.err = Some("expected close range character".into());
                } else {
                    self.tokens.push_back(Token::RangeClose);
                }
                return;
            }
            if want_hi {
                self.tokens.push_back(Token::RangeHi(r));
                want_close = true;
                continue;
            }
            if !seen_not && r == '!' {
                self.tokens.push_back(Token::Not);
                seen_not = true;
                continue;
            }
            if self.peek() == Some('-') {
                self.pos += 1;
                self.tokens.push_back(Token::RangeLo(r));
                self.tokens.push_back(Token::RangeBetween);
                want_hi = true;
                continue;
            }
            self.unread();
            self.fetch_text(&[']']);
            want_close = true;
        }
    }

    fn fetch_text(&mut self, breakers: &[char]) {
        let mut data = String::new();
        let mut escaped = false;
        loop {
            let Some(r) = self.read() else {
                if escaped {
                    // A later error of the enclosing range overwrites this
                    // one (`[a\` is `unexpected end of input`), as upstream.
                    self.err = Some("trailing backslash".into());
                }
                break;
            };
            if !escaped {
                if r == '\\' {
                    escaped = true;
                    continue;
                }
                if breakers.contains(&r) {
                    self.unread();
                    break;
                }
            }
            escaped = false;
            data.push(r);
        }
        if !data.is_empty() {
            self.tokens.push_back(Token::Text(data));
        }
    }
}

/// A node of upstream's `ast.Node` tree. `Pattern` is a concatenation and
/// `AnyOf` an alternation of patterns.
#[derive(Debug, Clone)]
enum Node {
    Pattern(Vec<Node>),
    AnyOf(Vec<Node>),
    Text(String),
    Any,
    Super,
    Single,
    List { chars: String, not: bool },
    Range { lo: char, hi: char, not: bool },
}

/// `SyntaxError.Error`.
fn syntax_error(lex: &Lexer<'_>, reason: impl std::fmt::Display) -> String {
    format!("glob: syntax error at {}: {reason}", lex.offset())
}

/// The parsing half of upstream's `compile`. Upstream builds the tree with an
/// operand stack and `{`/`,` operators; here a path of child indices stands
/// in for it. Both reject a `{` still open at the end of the pattern.
fn parse(pattern: &str) -> Result<Node, String> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut lex = Lexer::new(&chars);
    let mut root = Node::Pattern(Vec::new());
    // Path from the root to the current `Pattern`: alternating
    // (index in Pattern → AnyOf, index in AnyOf → Pattern).
    let mut path: Vec<usize> = Vec::new();

    fn current<'n>(root: &'n mut Node, path: &[usize]) -> &'n mut Vec<Node> {
        let mut node = root;
        for &i in path {
            node = match node {
                Node::Pattern(v) | Node::AnyOf(v) => &mut v[i],
                _ => unreachable!("path runs through Pattern/AnyOf only"),
            };
        }
        match node {
            Node::Pattern(v) | Node::AnyOf(v) => v,
            _ => unreachable!("path ends at a Pattern or AnyOf"),
        }
    }

    loop {
        match lex.next() {
            Token::Eof => {
                if !path.is_empty() {
                    return Err(syntax_error(&lex, "unclosed `{`"));
                }
                return Ok(root);
            }
            Token::Error(e) => return Err(syntax_error(&lex, e)),
            Token::Text(t) => current(&mut root, &path).push(Node::Text(t)),
            Token::Any => current(&mut root, &path).push(Node::Any),
            Token::Super => current(&mut root, &path).push(Node::Super),
            Token::Single => current(&mut root, &path).push(Node::Single),
            Token::RangeOpen => {
                let node = parse_range(&mut lex)?;
                current(&mut root, &path).push(node);
            }
            Token::TermsOpen => {
                let cur = current(&mut root, &path);
                cur.push(Node::AnyOf(vec![Node::Pattern(Vec::new())]));
                path.push(cur.len() - 1);
                path.push(0);
            }
            Token::Separator => {
                // `Insert(tree.Parent, NewNode(KindPattern, nil))`.
                path.pop();
                let any_of = current(&mut root, &path);
                any_of.push(Node::Pattern(Vec::new()));
                path.push(any_of.len() - 1);
            }
            Token::TermsClose => {
                // `tree.Parent.Parent`.
                path.pop();
                path.pop();
            }
            other => return Err(syntax_error(&lex, format!("unexpected token {other:?}"))),
        }
    }
}

/// `parseRange`.
fn parse_range(lex: &mut Lexer<'_>) -> Result<Node, String> {
    let mut not = false;
    let mut lo: Option<char> = None;
    let mut hi: Option<char> = None;
    let mut chars = String::new();
    loop {
        match lex.next() {
            Token::Eof => return Err(syntax_error(lex, "unclosed `[`")),
            Token::Error(e) => return Err(syntax_error(lex, e)),
            Token::Not => not = true,
            Token::RangeLo(r) => lo = Some(r),
            Token::RangeBetween => {}
            Token::RangeHi(r) => {
                hi = Some(r);
                // `hi < lo`, with an unset lo being -1.
                if lo.is_some_and(|l| r < l) {
                    return Err(syntax_error(lex, "range hi character is less than lo"));
                }
            }
            Token::Text(t) => chars = t,
            Token::RangeClose => {
                // `lo >= 0 && hi >= 0`: U+0000 is a valid bound in v1.0.0.
                let is_range = lo.is_some() && hi.is_some();
                let is_chars = !chars.is_empty();
                if is_chars == is_range {
                    return Err(syntax_error(lex, "could not parse range"));
                }
                return Ok(if is_range {
                    Node::Range {
                        lo: lo.unwrap_or_default(),
                        hi: hi.unwrap_or_default(),
                        not,
                    }
                } else {
                    Node::List { chars, not }
                });
            }
            // upstream ignores any other token inside a range
            _ => {}
        }
    }
}

fn class_char(out: &mut String, c: char) {
    if matches!(c, '\\' | ']' | '[' | '^' | '-' | '&' | '~') {
        out.push('\\');
    }
    out.push(c);
}

/// `[^<separators>]`, or `None` without separators (any character).
fn non_separator_class(separators: &[char]) -> Option<String> {
    if separators.is_empty() {
        return None;
    }
    let mut class = String::from("[^");
    for &c in separators {
        class_char(&mut class, c);
    }
    class.push(']');
    Some(class)
}

fn to_regex(node: &Node, sep: Option<&str>, out: &mut String) {
    match node {
        Node::Pattern(v) => {
            out.push_str("(?:");
            for n in v {
                to_regex(n, sep, out);
            }
            out.push(')');
        }
        Node::AnyOf(v) => {
            out.push_str("(?:");
            for (i, n) in v.iter().enumerate() {
                if i > 0 {
                    out.push('|');
                }
                to_regex(n, sep, out);
            }
            out.push(')');
        }
        Node::Text(t) => out.push_str(&regex::escape(t)),
        Node::Super => out.push_str("(?s:.*)"),
        Node::Any => match sep {
            Some(class) => {
                out.push_str(class);
                out.push('*');
            }
            None => out.push_str("(?s:.*)"),
        },
        Node::Single => out.push_str(sep.unwrap_or("(?s:.)")),
        Node::List { chars, not } => {
            out.push('[');
            if *not {
                out.push('^');
            }
            for c in chars.chars() {
                class_char(out, c);
            }
            out.push(']');
        }
        Node::Range { lo, hi, not } => {
            out.push('[');
            if *not {
                out.push('^');
            }
            class_char(out, *lo);
            out.push('-');
            class_char(out, *hi);
            out.push(']');
        }
    }
}

/// A compiled pattern; [`compile`]'s error is upstream's `err.Error()`.
#[derive(Debug, Clone)]
pub struct Glob(Regex);

impl Glob {
    pub fn is_match(&self, s: &str) -> bool {
        self.0.is_match(s)
    }
}

/// `glob.Compile(pattern)`.
pub fn compile(pattern: &str) -> Result<Glob, String> {
    compile_with_separators(pattern, &[])
}

/// `glob.Compile(pattern, separators...)`. The separators only change
/// matching; which patterns fail, and how, does not depend on them.
pub fn compile_with_separators(pattern: &str, separators: &[char]) -> Result<Glob, String> {
    let tree = parse(pattern)?;
    let sep = non_separator_class(separators);
    let mut re = String::from(r"\A");
    to_regex(&tree, sep.as_deref(), &mut re);
    re.push_str(r"\z");
    guff_analysis::regex_cache::cached_regex(&re)
        .map(Glob)
        .map_err(|e| format!("could not compile glob: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INPUTS: &[&str] = &[
        "x.pb.go", "/tmp/d/x.pb.go", "abc", "ax", "dx", "bx", "foo.go", "a*b", "axb", "a", "b",
        "ab", "ace", "ade", "a-", "/a/gen/b.go", "aaax", "y", "xy", "a/b", "a/zb", "]", "}",
        "a\\", "-", "c", "ab}c", "abc}", "^x", "x.go", "/a/x.go", ".go", "\0", "\0x",
    ];

    fn matches(pattern: &str) -> Result<Vec<&'static str>, String> {
        let g = compile(pattern)?;
        Ok(INPUTS.iter().copied().filter(|s| g.is_match(s)).collect())
    }

    /// Each expectation was measured with gobwas/glob v1.0.0 `glob.Compile`
    /// and `Pattern.Match`.
    #[test]
    fn matches_upstream() {
        let cases: &[(&str, &[&str])] = &[
            ("*.pb.go", &["x.pb.go", "/tmp/d/x.pb.go"]),
            ("**/*.pb.go", &["/tmp/d/x.pb.go"]),
            ("a?c", &["abc"]),
            ("[abc]x", &["ax", "bx"]),
            ("[!abc]x", &["dx", "^x", "\0x"]),
            ("[a-c]x", &["ax", "bx"]),
            ("{foo,bar}.go", &["foo.go"]),
            ("a\\*b", &["a*b"]),
            ("}", &["}"]),
            ("]", &["]"]),
            ("a{b,{c,d}}e", &["ace", "ade"]),
            ("*/gen/*", &["/a/gen/b.go"]),
            ("[^a]x", &["ax", "^x"]),
            ("a**b", &["a*b", "axb", "ab", "a/b", "a/zb"]),
            ("{,x}y", &["y", "xy"]),
            ("[\\]]", &["]"]),
            ("[a\\-c]", &["a", "-", "c"]),
            ("a{b}}c", &["ab}c"]),
            ("{x,a*}x", &["ax", "aaax"]),
            // v0.2.3 mis-optimised these three (`{a*,b}x` did not match
            // `aaax`, the empty alternatives matched nothing); v1.0.0 does not.
            ("{a*,b}x", &["ax", "bx", "aaax"]),
            ("{**/,}x.go", &["x.go", "/a/x.go"]),
            (
                "*{,_gen}.go",
                &["x.pb.go", "/tmp/d/x.pb.go", "foo.go", "/a/gen/b.go", "x.go", "/a/x.go", ".go"],
            ),
            ("{a,}", &["a"]),
            // U+0000 is a range bound like any other in v1.0.0.
            ("[\0-a]", &["a", "]", "-", "\0"]),
        ];
        for (pattern, want) in cases {
            assert_eq!(matches(pattern).as_deref(), Ok(*want), "pattern {pattern:?}");
        }
    }

    const PATH_INPUTS: &[&str] = &[
        "x.go", "/a/x.go", "a/x.go", "/a/b/x.go", "/r/use/use.go", "/r/use/x_test.go", "/r/x/x.go",
        "/r/ue/ue.go", "/r/aaax.go", "/r/bx.go", "/r/u/e.go", "a/b", "a/zb", "ab", "/", "//", "a//b",
        "/a/", "é/x", "éx", "/r/use/a.pb.go",
    ];

    /// Each expectation was measured with gobwas/glob v1.0.0
    /// `glob.Compile(pattern, '/')` and `Pattern.Match` (depguard's `files`).
    #[test]
    fn matches_upstream_with_slash_separator() {
        const ALL: &[&str] = &[
            "/a/x.go", "a/x.go", "/a/b/x.go", "/r/use/use.go", "/r/use/x_test.go", "/r/x/x.go",
            "/r/ue/ue.go", "/r/aaax.go", "/r/bx.go", "/r/u/e.go", "/r/use/a.pb.go",
        ];
        let cases: &[(&str, &[&str])] = &[
            ("*.go", &["x.go"]),
            ("**/*.go", ALL),
            ("**/*_test.go", &["/r/use/x_test.go"]),
            ("**/u?e/*.go", &["/r/use/use.go", "/r/use/x_test.go", "/r/use/a.pb.go"]),
            ("**/use/u[s]e.go", &["/r/use/use.go"]),
            ("{,**/}use/*.go", &["/r/use/use.go", "/r/use/x_test.go", "/r/use/a.pb.go"]),
            (
                "**/{use,x}/*.go",
                &["/r/use/use.go", "/r/use/x_test.go", "/r/x/x.go", "/r/use/a.pb.go"],
            ),
            ("**/{a*,b}x.go", &["/r/aaax.go", "/r/bx.go"]),
            ("**/{**/,}x.go", &["/a/x.go", "a/x.go", "/a/b/x.go", "/r/x/x.go"]),
            ("a?b", &[]),
            ("a*b", &["ab"]),
            ("a**b", &["a/b", "a/zb", "ab", "a//b"]),
            // ranges carry no separators
            ("a[!z]b", &["a/b"]),
            ("a[!a]b", &["a/b"]),
            ("?", &[]),
            ("*", &["x.go", "ab", "éx"]),
            ("/*/", &["//", "/a/"]),
            ("*/x", &["é/x"]),
            ("?x", &["éx"]),
            ("**/use/*", &["/r/use/use.go", "/r/use/x_test.go", "/r/use/a.pb.go"]),
            ("**/use/**", &["/r/use/use.go", "/r/use/x_test.go", "/r/use/a.pb.go"]),
            ("{*,**}/x.go", &["/a/x.go", "a/x.go", "/a/b/x.go", "/r/x/x.go"]),
            ("**/*{,_test}.go", ALL),
            ("a/*", &["a/x.go", "a/b", "a/zb"]),
            ("a*/b", &["a/b"]),
            ("[/]", &["/"]),
            ("[!b]", &["/"]),
            ("*/*/*.go", &["/a/x.go", "/r/aaax.go", "/r/bx.go"]),
            (
                "**/r/*/*.go",
                &["/r/use/use.go", "/r/use/x_test.go", "/r/x/x.go", "/r/ue/ue.go", "/r/u/e.go", "/r/use/a.pb.go"],
            ),
            ("{a,b}/**", &["a/x.go", "a/b", "a/zb", "a//b"]),
        ];
        for (pattern, want) in cases {
            let g = compile_with_separators(pattern, &['/']).unwrap();
            let got: Vec<&str> = PATH_INPUTS.iter().copied().filter(|s| g.is_match(s)).collect();
            assert_eq!(&got, want, "pattern {pattern:?}");
        }
        let g = compile_with_separators("**", &['/']).unwrap();
        assert!(PATH_INPUTS.iter().all(|s| g.is_match(s)));
        let g = compile_with_separators("/**", &['/']).unwrap();
        assert!(PATH_INPUTS.iter().all(|s| g.is_match(s) == s.starts_with('/')));
        // the separators do not change which patterns fail
        assert_eq!(
            compile_with_separators("[z-a]", &['/']).err().as_deref(),
            Some("glob: syntax error at 5: range hi character is less than lo")
        );
    }

    /// `err.Error()` of v1.0.0 `glob.Compile` for each pattern. The offset is
    /// in bytes (`é` is two), taken where the error surfaced: after the
    /// whole `[...]` for a bad range, at the end for an unclosed `{`.
    #[test]
    fn errors_match_upstream() {
        let cases: &[(&str, &str)] = &[
            ("{a,b", "glob: syntax error at 4: unclosed `{`"),
            ("a{", "glob: syntax error at 2: unclosed `{`"),
            ("{{a,b}", "glob: syntax error at 6: unclosed `{`"),
            ("{a,{b", "glob: syntax error at 5: unclosed `{`"),
            ("{", "glob: syntax error at 1: unclosed `{`"),
            ("é{", "glob: syntax error at 3: unclosed `{`"),
            ("a\0{", "glob: syntax error at 3: unclosed `{`"),
            ("\u{fffd}{", "glob: syntax error at 4: unclosed `{`"),
            ("a\\", "glob: syntax error at 2: trailing backslash"),
            ("{a\\", "glob: syntax error at 3: trailing backslash"),
            ("aé\\", "glob: syntax error at 4: trailing backslash"),
            ("\\", "glob: syntax error at 1: trailing backslash"),
            // inside a range the end-of-input error overwrites it
            ("[a\\", "glob: syntax error at 3: unexpected end of input"),
            ("[\\", "glob: syntax error at 2: unexpected end of input"),
            ("[abc", "glob: syntax error at 4: unexpected end of input"),
            ("[", "glob: syntax error at 1: unexpected end of input"),
            ("[a-", "glob: syntax error at 3: unexpected end of input"),
            ("[a-]", "glob: syntax error at 4: unexpected end of input"),
            ("[]", "glob: syntax error at 2: could not parse range"),
            ("[!]", "glob: syntax error at 3: could not parse range"),
            ("[a-cd]", "glob: syntax error at 5: expected close range character"),
            ("[z-a]", "glob: syntax error at 5: range hi character is less than lo"),
            ("[!z-a]", "glob: syntax error at 6: range hi character is less than lo"),
            ("[é-a]", "glob: syntax error at 6: range hi character is less than lo"),
            ("x[z-a]y", "glob: syntax error at 6: range hi character is less than lo"),
            ("{a,[z-a]}", "glob: syntax error at 8: range hi character is less than lo"),
        ];
        for (pattern, want) in cases {
            assert_eq!(compile(pattern).err().as_deref(), Some(*want), "pattern {pattern:?}");
        }
    }

    /// Patterns v1.0.0 compiles (measured alongside the errors above).
    #[test]
    fn accepted_like_upstream() {
        for pattern in ["}", "]", "a,b", "{a}}", "[\\]]", "{,}", "{}", "[!a-c]", "[a-a]", "[!!]"] {
            assert!(compile(pattern).is_ok(), "pattern {pattern:?}");
        }
    }
}
