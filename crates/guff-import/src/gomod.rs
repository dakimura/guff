//! `go.mod` for gomoddirectives / gomodguard: the lexer, the line grammar and
//! the comment assignment of `golang.org/x/mod/modfile` (`read.go`), and the
//! part of `(*File).add` (`rule.go`) these two linters look at.
//!
//! What `modfile.Parse` refuses here gives `None`. Versions and paths are not
//! validated: `go list` has read the same file before any linter runs, and the
//! run ends there if it is wrong.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use guff_gostd::strconv::{is_print, unquote};

#[derive(Debug, Clone, Default)]
pub struct GoMod {
    pub module: Option<Directive>,
    pub go: Option<Directive>,
    pub toolchain: Option<Directive>,
    pub requires: Vec<Require>,
    pub replaces: Vec<Replace>,
    pub retracts: Vec<Retract>,
    pub excludes: Vec<Directive>,
    pub tools: Vec<Directive>,
    pub godebugs: Vec<Directive>,
    /// `ignore` (go1.25): directory paths.
    pub ignores: Vec<Directive>,
}

#[derive(Debug, Clone)]
pub struct Require {
    pub path: String,
    pub version: String,
}

/// A directive with one value that matters, unquoted.
#[derive(Debug, Clone)]
pub struct Directive {
    pub value: String,
    /// Byte offset of `Syntax.Start`: the first token of the line, which inside
    /// a block is past the indentation and is not the verb.
    pub offset: usize,
}

#[derive(Debug, Clone)]
pub struct Replace {
    pub old_path: String,
    pub old_version: String,
    pub new_path: String,
    /// Empty version means a local filesystem replace.
    pub new_version: String,
    pub offset: usize,
}

#[derive(Debug, Clone)]
pub struct Retract {
    pub rationale: String,
    pub offset: usize,
}

/// Walk `start` and parents looking for `go.mod`.
pub fn find_gomod(start: &Path) -> Option<PathBuf> {
    let mut dir = start.to_path_buf();
    loop {
        let candidate = dir.join("go.mod");
        if candidate.is_file() {
            return Some(candidate);
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// [`parse_gomod_str`] of the file at `path`. Every package of a module asks
/// for the same file, so the last answer is kept with the text it came from.
pub fn parse_gomod(path: &Path) -> Option<Arc<GoMod>> {
    type Cache = HashMap<PathBuf, (String, Option<Arc<GoMod>>)>;
    static PARSED: OnceLock<Mutex<Cache>> = OnceLock::new();
    let text = fs::read_to_string(path).ok()?;
    let mut parsed = PARSED.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, gomod)) = parsed.get(path).filter(|(from, _)| *from == text) {
        return gomod.clone();
    }
    let gomod = parse_gomod_str(&text).map(Arc::new);
    parsed.insert(path.to_path_buf(), (text, gomod.clone()));
    gomod
}

pub fn parse_gomod_str(text: &str) -> Option<GoMod> {
    let mut out = GoMod::default();
    for stmt in Input::new(text)?.parse_file()? {
        match stmt {
            Stmt::Line(line) => {
                let (verb, args) = line.tokens.split_first()?;
                out.add(None, &line, verb, args)?;
            }
            Stmt::Block(block) => {
                let [verb] = block.tokens[..] else { return None };
                if !BLOCK_VERBS.contains(&verb) {
                    return None;
                }
                for line in &block.lines {
                    out.add(Some(&block), line, verb, &line.tokens)?;
                }
            }
        }
    }
    Some(out)
}

const BLOCK_VERBS: [&str; 8] = ["module", "godebug", "require", "exclude", "replace", "retract", "tool", "ignore"];

impl GoMod {
    /// `(*File).add`.
    fn add(&mut self, block: Option<&Block<'_>>, line: &Line<'_>, verb: &str, args: &[&str]) -> Option<()> {
        let offset = line.start;
        let only = |value: Option<String>| match args {
            [_] => Some(Directive { value: value?, offset }),
            _ => None,
        };
        let first = *args.first()?;
        // A second `module`, `go` or `toolchain` line is an error.
        let once = |slot: &mut Option<Directive>, value| slot.replace(value).is_none().then_some(());
        match verb {
            "go" => once(&mut self.go, only(Some(first.to_string()))?)?,
            "toolchain" => once(&mut self.toolchain, only(Some(first.to_string()))?)?,
            "module" => once(&mut self.module, only(parse_string(first))?)?,
            "godebug" => self.godebugs.push(only(first.contains('=').then(|| first.to_string()))?),
            "tool" => self.tools.push(only(parse_string(first))?),
            "ignore" => self.ignores.push(only(parse_string(first))?),
            "require" | "exclude" => {
                let [path, version] = args else { return None };
                let path = parse_string(path)?;
                if verb == "require" {
                    self.requires.push(Require { path, version: parse_string(version)? });
                } else {
                    self.excludes.push(Directive { value: path, offset });
                }
            }
            "replace" => self.replaces.push(parse_replace(args, offset)?),
            "retract" => self.retracts.push(Retract { rationale: directive_comment(block, line), offset }),
            _ => return None,
        }
        Some(())
    }
}

/// `parseReplace`: `old [v] => new [v]`.
fn parse_replace(args: &[&str], offset: usize) -> Option<Replace> {
    let (old_path, old_version, new) = match args {
        [path, "=>", new @ ..] => (path, None, new),
        [path, version, "=>", new @ ..] => (path, Some(version), new),
        _ => return None,
    };
    let (new_path, new_version) = match new {
        [path] => (path, None),
        [path, version] => (path, Some(version)),
        _ => return None,
    };
    let version = |v: Option<&&str>| v.map_or(Some(String::new()), |v| parse_string(v));
    Some(Replace {
        old_path: parse_string(old_path)?,
        old_version: version(old_version)?,
        new_path: parse_string(new_path)?,
        new_version: version(new_version)?,
        offset,
    })
}

/// `parseString`.
fn parse_string(token: &str) -> Option<String> {
    if token.starts_with('"') {
        return unquote(token).ok();
    }
    (!token.contains(['"', '\'', '`'])).then(|| token.to_string())
}

/// `parseDirectiveComment`: the comments above the line and behind it or, if it
/// has neither, those of its block. A blank line above one that is not the
/// first of the block counts as a comment above it, though it says nothing.
fn directive_comment(block: Option<&Block<'_>>, line: &Line<'_>) -> String {
    let comments: Vec<&str> = match block {
        Some(block) if line.before.is_empty() && line.suffix.is_none() => block.before.clone(),
        _ => line.before.iter().copied().chain(line.suffix).collect(),
    };
    let text: Vec<&str> = comments.iter().filter_map(|c| c.strip_prefix("//")).map(str::trim).collect();
    text.join("\n")
}

#[derive(Debug)]
enum Stmt<'a> {
    Line(Line<'a>),
    Block(Block<'a>),
}

#[derive(Debug)]
struct Line<'a> {
    start: usize,
    tokens: Vec<&'a str>,
    /// Whole-line comments right above; `""` for a blank line in a block.
    before: Vec<&'a str>,
    /// The comment on the line itself.
    suffix: Option<&'a str>,
}

/// `verb ( … )`. A comment behind either parenthesis belongs to that
/// parenthesis, where nothing reads it.
#[derive(Debug)]
struct Block<'a> {
    tokens: Vec<&'a str>,
    before: Vec<&'a str>,
    lines: Vec<Line<'a>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Eof,
    Newline,
    /// A comment behind something else on its line, newline included.
    EolComment,
    /// A comment alone on its line, newline included.
    Comment,
    /// Identifier, quoted string or punctuation.
    Word,
}

impl Kind {
    fn is_eol(self) -> bool {
        matches!(self, Kind::Eof | Kind::Newline | Kind::EolComment)
    }
}

#[derive(Debug, Clone, Copy)]
struct Token<'a> {
    kind: Kind,
    start: usize,
    text: &'a str,
}

/// `input`. `None` out of any of its methods is a syntax error.
struct Input<'a> {
    text: &'a str,
    at: usize,
    token: Token<'a>,
}

impl<'a> Input<'a> {
    fn new(text: &'a str) -> Option<Self> {
        let mut input = Self { text, at: 0, token: Token { kind: Kind::Eof, start: 0, text: "" } };
        input.token = input.read_token()?;
        Some(input)
    }

    fn peek(&self) -> Kind {
        self.token.kind
    }

    fn lex(&mut self) -> Option<Token<'a>> {
        let next = self.read_token()?;
        Some(std::mem::replace(&mut self.token, next))
    }

    fn read_token(&mut self) -> Option<Token<'a>> {
        let rest = self.text[self.at..].trim_start_matches([' ', '\t', '\r']);
        let start = self.text.len() - rest.len();
        let (kind, len) = if rest.starts_with("//") {
            let line_start = self.text[..start].rfind('\n').map_or(0, |i| i + 1);
            let alone = self.text[line_start..start].trim().is_empty();
            let kind = if alone { Kind::Comment } else { Kind::EolComment };
            (kind, rest.find('\n').map_or(rest.len(), |i| i + 1))
        } else {
            match rest.chars().next() {
                None => (Kind::Eof, 0),
                Some('\n') => (Kind::Newline, 1),
                Some('(' | ')' | '[' | ']' | '{' | '}' | ',') => (Kind::Word, 1),
                Some(quote @ ('"' | '`')) => (Kind::Word, string_len(rest, quote)?),
                Some(_) => (Kind::Word, ident_len(rest)?),
            }
        };
        self.at = start + len;
        Some(Token { kind, start, text: &rest[..len] })
    }

    fn parse_file(&mut self) -> Option<Vec<Stmt<'a>>> {
        let mut stmts = Vec::new();
        // Comments with no blank line between them and what comes next.
        let mut above = Vec::new();
        loop {
            match self.peek() {
                Kind::Eof => return Some(stmts),
                Kind::Newline => {
                    self.lex()?;
                    above.clear();
                }
                Kind::Comment => above.push(self.lex()?.text),
                _ => stmts.push(self.parse_stmt(std::mem::take(&mut above))?),
            }
        }
    }

    fn parse_stmt(&mut self, before: Vec<&'a str>) -> Option<Stmt<'a>> {
        let first = self.lex()?;
        let mut tokens = vec![first.text];
        loop {
            let token = self.lex()?;
            if token.kind.is_eol() {
                return Some(Stmt::Line(Line { start: first.start, tokens, before, suffix: suffix(token) }));
            }
            if token.text == "(" {
                if self.peek().is_eol() {
                    return Some(Stmt::Block(Block { tokens, before, lines: self.parse_block()? }));
                }
                if self.token.text == ")" {
                    let close = self.lex()?;
                    if self.peek().is_eol() {
                        self.lex()?;
                        return Some(Stmt::Block(Block { tokens, before, lines: Vec::new() }));
                    }
                    tokens.extend([token.text, close.text]);
                    continue;
                }
            }
            tokens.push(token.text);
        }
    }

    fn parse_block(&mut self) -> Option<Vec<Line<'a>>> {
        let mut lines: Vec<Line<'a>> = Vec::new();
        let mut above: Vec<&'a str> = Vec::new();
        loop {
            match self.peek() {
                Kind::Eof => return None,
                Kind::EolComment => {
                    self.lex()?;
                }
                Kind::Newline => {
                    self.lex()?;
                    if above.last().map_or(!lines.is_empty(), |c| !c.is_empty()) {
                        above.push("");
                    }
                }
                Kind::Comment => above.push(self.lex()?.text),
                Kind::Word if self.token.text == ")" => {
                    self.lex()?;
                    if !self.peek().is_eol() {
                        return None;
                    }
                    self.lex()?;
                    return Some(lines);
                }
                Kind::Word => lines.push(self.parse_line(std::mem::take(&mut above))?),
            }
        }
    }

    fn parse_line(&mut self, before: Vec<&'a str>) -> Option<Line<'a>> {
        let first = self.lex()?;
        let mut tokens = vec![first.text];
        loop {
            let token = self.lex()?;
            if token.kind.is_eol() {
                return Some(Line { start: first.start, tokens, before, suffix: suffix(token) });
            }
            tokens.push(token.text);
        }
    }
}

fn suffix(end: Token<'_>) -> Option<&str> {
    (end.kind == Kind::EolComment).then_some(end.text)
}

/// The length of the quoted string `rest` starts with.
fn string_len(rest: &str, quote: char) -> Option<usize> {
    let mut chars = rest.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        match c {
            '\n' => return None,
            _ if c == quote => return Some(i + 1),
            '\\' if quote != '`' => {
                chars.next()?;
            }
            _ => {}
        }
    }
    None
}

/// The length of the identifier `rest` starts with.
fn ident_len(rest: &str) -> Option<usize> {
    let end = rest
        .char_indices()
        .find(|&(i, c)| !is_ident(c) || rest[i..].starts_with("//") || rest[i..].starts_with("/*"))
        .map_or(rest.len(), |(i, _)| i);
    (end > 0 && !rest[end..].starts_with("/*")).then_some(end)
}

fn is_ident(c: char) -> bool {
    !matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | ',') && !c.is_whitespace() && is_print(c)
}

impl Replace {
    pub fn is_local(&self) -> bool {
        self.new_version.trim().is_empty()
    }
}

/// Whether `pkg` belongs to module `mod` (gomodguard `isPackageInModule`).
pub fn is_package_in_module(pkg: &str, module: &str) -> bool {
    let pkg_parts: Vec<&str> = pkg.split('/').collect();
    let mod_parts: Vec<&str> = module.split('/').collect();
    if pkg_parts.len() < mod_parts.len() {
        return false;
    }
    if pkg_parts[..mod_parts.len()] != mod_parts[..] {
        return false;
    }
    if pkg_parts.len() > mod_parts.len() {
        // `startsWithVersion`: `^v[0-9]+`, so `v1beta1` counts as well.
        let next = pkg_parts[mod_parts.len()];
        if next.strip_prefix('v').is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit())) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_gomod_follows_the_file() {
        let dir = std::env::temp_dir().join(format!("guff-parse-gomod-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("go.mod");
        let module = || parse_gomod(&path).map(|m| m.module.as_ref().unwrap().value.clone());
        fs::write(&path, "module a\n").unwrap();
        assert_eq!(module().as_deref(), Some("a"));
        assert_eq!(module().as_deref(), Some("a"));
        fs::write(&path, "module b\n").unwrap();
        assert_eq!(module().as_deref(), Some("b"));
        fs::write(&path, "module (\n").unwrap();
        assert!(module().is_none());
        fs::remove_dir_all(&dir).unwrap();
        assert!(module().is_none());
    }

    #[test]
    fn retract_comments() {
        let text = "module m
// above
retract v0.0.1
retract v0.0.2 // behind
retract v0.0.3 //

// apart

retract v0.0.4
// of the block
retract (
\tv0.1.0
\t// above
\t[v0.1.1, v0.1.2] // and behind

\tv0.1.3
)
retract ( // of the parenthesis
\tv0.2.0
)
";
        let got: Vec<_> = parse_gomod_str(text).unwrap().retracts.into_iter().map(|r| r.rationale).collect();
        assert_eq!(got, ["above", "behind", "", "", "of the block", "above\nand behind", "", ""]);
    }

    #[test]
    fn tokens_and_blocks() {
        let text = "module (\r\n\t\"example.com/m\"\r\n)\r\ngo\t1.25//c\nreplace \"example.com/a b\" v1.0.0 => ./x\nretract ()\n";
        let got = parse_gomod_str(text).unwrap();
        let module = got.module.unwrap();
        assert_eq!((module.value.as_str(), module.offset), ("example.com/m", 11));
        assert_eq!(got.go.unwrap().value, "1.25");
        let replace = &got.replaces[0];
        assert_eq!((replace.old_path.as_str(), replace.old_version.as_str()), ("example.com/a b", "v1.0.0"));
        assert!(replace.is_local());
        assert!(got.retracts.is_empty());
        for bad in [
            "frob x\n",
            "go (\n\t1.25\n)\n",
            "retract (\n\tv1.0.0\n",
            "retract (\n\tv1.0.0\n) x\n",
            "retract v1.0.0 /* x */\n",
            "module `m`\n",
            "module \"m\n",
            "module m\nmodule n\n",
            "replace a => b v1 x\n",
        ] {
            assert!(parse_gomod_str(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn package_in_module() {
        assert!(is_package_in_module(
            "github.com/foo/bar/baz",
            "github.com/foo/bar"
        ));
        assert!(!is_package_in_module(
            "github.com/foo/bar/v2/baz",
            "github.com/foo/bar"
        ));
    }
}
