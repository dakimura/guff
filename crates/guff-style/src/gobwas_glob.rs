//! Port of [`github.com/gobwas/glob`](https://github.com/gobwas/glob) v0.2.3's
//! `glob.Compile(pattern)` with **no separators** — the form protogetter's
//! `skip-files` uses.
//!
//! The lexer and parser (`syntax/lexer`, `syntax/ast`) are ported token for
//! token, because they decide which patterns are errors and what the error
//! says (`invalid glob pattern: unexpected end of input` fails the whole run
//! upstream). The quirks that come with them:
//!
//! * `[...]` negates with `!` only; `[^a]` is the set `{^, a}`.
//! * an unclosed `{` is accepted (`{a,b` matches `a` and `b`); `,` and `}` are
//!   plain text outside braces, and so is `]` outside a range.
//! * a trailing `\` is dropped (`a\` matches `a`).
//! * `[]`, `[!]` and a range mixing a span with other characters fail with
//!   `could not parse range`; `[z-a]` fails with the `hi character …` message.
//!
//! Matching is done here by translating the tree to a regular expression.
//! Without separators `*` and `**` both match any string, `/` included.
//!
//! DEFERRED (see DEVELOPMENT.md R13): gobwas' compiler mis-optimises some
//! alternatives whose branch ends in `*` followed by more text — `{a*,b}x`
//! does not match `aaax` upstream (it matches `ax`), while `{x,a*}x` does.
//! guff matches what the pattern says. The same goes for a brace group with
//! an empty alternative: upstream's `{**/,}x.go` matches neither `x.go` nor
//! `/a/x.go`, and `*{,_gen}.go` does not match `.go`; guff matches all three,
//! so it skips files golangci-lint still reports. NUL and U+FFFD inside a pattern (the
//! lexer's `eof` / `could not read rune`) are not reproduced either.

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
    pos: usize,
    err: Option<String>,
    tokens: std::collections::VecDeque<Token>,
    terms_level: usize,
}

const IN_TEXT_BREAKERS: &[char] = &['?', '*', '[', '{'];
const IN_TERMS_BREAKERS: &[char] = &['?', '*', '[', '{', '}', ','];

impl<'a> Lexer<'a> {
    fn new(data: &'a [char]) -> Self {
        Self {
            data,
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
        while let Some(r) = self.read() {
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

/// `ast.Parse`. The tree is built with a path of child indices standing in for
/// upstream's parent pointers.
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
            Token::Eof => return Ok(root),
            Token::Error(e) => return Err(e),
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
            other => return Err(format!("unexpected token: {other:?}")),
        }
    }
}

/// `parserRange`.
fn parse_range(lex: &mut Lexer<'_>) -> Result<Node, String> {
    let mut not = false;
    let mut lo: Option<char> = None;
    let mut hi: Option<char> = None;
    let mut chars = String::new();
    loop {
        match lex.next() {
            Token::Eof => return Err("unexpected end".into()),
            Token::Error(e) => return Err(e),
            Token::Not => not = true,
            Token::RangeLo(r) => lo = Some(r),
            Token::RangeBetween => {}
            Token::RangeHi(r) => {
                hi = Some(r);
                let l = lo.unwrap_or('\0');
                if r < l {
                    return Err(format!(
                        "hi character '{r}' should be greater than lo '{l}'"
                    ));
                }
            }
            Token::Text(t) => chars = t,
            Token::RangeClose => {
                // `lo != 0 && hi != 0`.
                let is_range = matches!((lo, hi), (Some(l), Some(h)) if l != '\0' && h != '\0');
                let is_chars = !chars.is_empty();
                if is_chars == is_range {
                    return Err("could not parse range".into());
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

fn to_regex(node: &Node, out: &mut String) {
    match node {
        Node::Pattern(v) => {
            out.push_str("(?:");
            for n in v {
                to_regex(n, out);
            }
            out.push(')');
        }
        Node::AnyOf(v) => {
            out.push_str("(?:");
            for (i, n) in v.iter().enumerate() {
                if i > 0 {
                    out.push('|');
                }
                to_regex(n, out);
            }
            out.push(')');
        }
        Node::Text(t) => out.push_str(&regex::escape(t)),
        Node::Any | Node::Super => out.push_str("(?s:.*)"),
        Node::Single => out.push_str("(?s:.)"),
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
    let tree = parse(pattern)?;
    let mut re = String::from(r"\A");
    to_regex(&tree, &mut re);
    re.push_str(r"\z");
    Regex::new(&re)
        .map(Glob)
        .map_err(|e| format!("could not compile glob: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INPUTS: &[&str] = &[
        "x.pb.go", "/tmp/d/x.pb.go", "abc", "ax", "dx", "bx", "foo.go", "a*b", "axb", "a", "b",
        "ab", "ace", "ade", "a-", "/a/gen/b.go", "aaax", "y", "xy", "a/b", "a/zb", "]", "}",
        "a\\", "-", "c", "ab}c", "abc}", "^x",
    ];

    fn matches(pattern: &str) -> Result<Vec<&'static str>, String> {
        let g = compile(pattern)?;
        Ok(INPUTS.iter().copied().filter(|s| g.is_match(s)).collect())
    }

    /// Each expectation was measured with gobwas/glob v0.2.3 `glob.Compile`.
    #[test]
    fn matches_upstream() {
        let cases: &[(&str, &[&str])] = &[
            ("*.pb.go", &["x.pb.go", "/tmp/d/x.pb.go"]),
            ("**/*.pb.go", &["/tmp/d/x.pb.go"]),
            ("a?c", &["abc"]),
            ("[abc]x", &["ax", "bx"]),
            ("[!abc]x", &["dx", "^x"]),
            ("[a-c]x", &["ax", "bx"]),
            ("{foo,bar}.go", &["foo.go"]),
            ("a\\*b", &["a*b"]),
            ("{a,b", &["a", "b"]),
            ("a\\", &["a"]),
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
        ];
        for (pattern, want) in cases {
            assert_eq!(matches(pattern).as_deref(), Ok(*want), "pattern {pattern:?}");
        }
    }

    #[test]
    fn errors_match_upstream() {
        let cases: &[(&str, &str)] = &[
            ("[abc", "unexpected end of input"),
            ("[]", "could not parse range"),
            ("[!]", "could not parse range"),
            ("[a-]", "unexpected end of input"),
            ("[a-cd]", "expected close range character"),
            ("[z-a]", "hi character 'a' should be greater than lo 'z'"),
        ];
        for (pattern, want) in cases {
            assert_eq!(compile(pattern).err().as_deref(), Some(*want), "pattern {pattern:?}");
        }
    }
}
