//! Port of [`github.com/tetafro/godot`](https://github.com/tetafro/godot)
//! v1.5.6 (golangci-lint wrapper in `pkg/golinters/godot`).
//!
//! Defaults match golangci-lint: `scope=declarations`, `period=true`,
//! `capital=false`, empty exclude list. An empty `scope` is `declarations`
//! (the wrapper's `cmp.Or`); an unknown one selects no comments at all
//! (upstream's `getComments` switch has no default).
//!
//! Comments are re-parsed with [`PARSE_COMMENTS`] because production package
//! load uses `Mode::NONE`, which drops lead comments after the package clause.
//!
//! The structure follows upstream file by file — `getComments` and its
//! getters (`file.go`), `checkPeriod` / `checkCapital` (`checks.go`) — because
//! the arithmetic is the behaviour. Positions are `//line`-adjusted lines used
//! as indexes into the *physical* lines of the file (so a group that straddles
//! a directive is dropped by the bounds check), each issue's offset is the
//! start of its physical line rebuilt from the raw line lengths, and every
//! replacement is written back into the shared line buffer so a later issue on
//! the same line (a capital after a period, or a second group on one line)
//! carries the earlier one's edit.
//!
//! Settings: `linters.settings.godot` (`scope` / `exclude` / `period` / `capital`).

use std::sync::OnceLock;

use guff::ast::{CommentGroup, Decl};
use guff::parser::{Mode, COMMENTS_ONLY, SKIP_FUNC_BODIES, SKIP_STAMP_NODE_IDS};
use guff::walk::{self, NodeRef};
use guff::position::Position;
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};
use regex::Regex;
use unicode_general_category::{get_general_category, GeneralCategory as GC};

use crate::options::GodotOptions;
use crate::util::{block_comments, declaration_docs, reparse_with_comments, reparse_with_mode};

const NO_PERIOD: &str = "Comment should end in a period";
const NO_CAPITAL: &str = "Sentence should start with a capital letter";

const SPECIAL_REPLACER: &str = "<godotSpecialReplacer>";

const LAST_CHARS: &[&str] = &[
    ".", "?", "!", ".)", "?)", "!)", "。", "？", "！", "。）", "？）", "！）",
    SPECIAL_REPLACER,
];

const ABBREVIATIONS: &[&str] = &[
    "i.e.", "i. e.", "e.g.", "e. g.", "etc.", "I.e.", "I. e.", "E.g.", "E. g.",
    "Etc.", "I.E.", "I. E.", "E.G.", "E. G.", "ETC.",
];

/// godot's `Scope`, after the wrapper's `cmp.Or(scope, "declarations")`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Scope {
    Declarations,
    TopLevel,
    NoInline,
    All,
    /// Any other string: upstream's switch matches nothing and checks nothing.
    Unknown,
}

impl Scope {
    fn parse(s: &str) -> Self {
        match s {
            "" | "declarations" => Scope::Declarations,
            "toplevel" => Scope::TopLevel,
            "noinline" => Scope::NoInline,
            "all" => Scope::All,
            _ => Scope::Unknown,
        }
    }
}

// --- Go's unicode predicates -------------------------------------------------
//
// Rust's `is_alphabetic` / `is_lowercase` are the derived properties
// (Alphabetic, Lowercase), which also hold for marks, `ª`, `ʰ` and the like.
// Go's `unicode.IsLetter` / `unicode.IsLower` are the general categories.

fn is_go_letter(c: char) -> bool {
    matches!(
        get_general_category(c),
        GC::UppercaseLetter
            | GC::LowercaseLetter
            | GC::TitlecaseLetter
            | GC::ModifierLetter
            | GC::OtherLetter
    )
}

fn is_go_lower(c: char) -> bool {
    get_general_category(c) == GC::LowercaseLetter
}

/// `unicode.ToTitle` for a lowercase letter: the *simple* titlecase mapping.
///
/// Rust only exposes full uppercase mappings. They agree with Go's simple
/// titlecase except where the titlecase is not the uppercase (the four
/// digraphs, Georgian Mkhedruli, which titlecases to itself) and where the
/// full mapping expands to several characters (`ß` stays `ß`; the Greek
/// letters with ypogegrammeni have a one-character simple mapping).
fn go_to_title(c: char) -> char {
    match c as u32 {
        0x01C6 | 0x01C9 | 0x01CC | 0x01F3 => char::from_u32(c as u32 - 1).unwrap_or(c),
        0x10D0..=0x10FA | 0x10FD..=0x10FF => c,
        0x1F80..=0x1F87 | 0x1F90..=0x1F97 | 0x1FA0..=0x1FA7 => {
            char::from_u32(c as u32 + 8).unwrap_or(c)
        }
        0x1FB3 => '\u{1FBC}',
        0x1FC3 => '\u{1FCC}',
        0x1FF3 => '\u{1FFC}',
        _ => {
            let mut up = c.to_uppercase();
            match (up.next(), up.next()) {
                (Some(u), None) => u,
                _ => c,
            }
        }
    }
}

/// Decode one rune the way Go's `range`/`[]rune` does: an invalid byte is
/// `U+FFFD` and consumes exactly one byte.
fn go_decode(b: &[u8]) -> (char, usize) {
    let w = match b[0] {
        0x00..=0x7F => return (b[0] as char, 1),
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return ('\u{FFFD}', 1),
    };
    if b.len() >= w {
        if let Ok(s) = std::str::from_utf8(&b[..w]) {
            if let Some(c) = s.chars().next() {
                return (c, w);
            }
        }
    }
    ('\u{FFFD}', 1)
}

fn go_runes(mut b: &[u8]) -> Vec<char> {
    let mut out = Vec::new();
    while !b.is_empty() {
        let (c, n) = go_decode(b);
        out.push(c);
        b = &b[n..];
    }
    out
}

/// `runeToByteColumn`: `len(string([]rune(s)[:i-1])) + 1`. `None` where Go
/// would panic on the slice.
fn rune_to_byte_column(s: &[u8], i: usize) -> Option<usize> {
    let runes = go_runes(s);
    let n = i.checked_sub(1)?;
    if n > runes.len() {
        return None;
    }
    Some(runes[..n].iter().map(|c| c.len_utf8()).sum::<usize>() + 1)
}

/// `byteToRuneColumn`: `len([]rune(s[:i-1])) + 1`.
fn byte_to_rune_column(s: &[u8], i: usize) -> Option<usize> {
    let n = i.checked_sub(1)?;
    if n > s.len() {
        return None;
    }
    Some(go_runes(&s[..n]).len() + 1)
}

/// `strings.Index` over bytes; `-1` when absent.
fn index_of(hay: &[u8], needle: &[u8]) -> i64 {
    if needle.is_empty() {
        return 0;
    }
    hay.windows(needle.len())
        .position(|w| w == needle)
        .map_or(-1, |p| p as i64)
}

// --- special lines -----------------------------------------------------------

fn has_suffix(s: &str, suffixes: &[&str]) -> bool {
    suffixes.iter().any(|suf| s.ends_with(suf))
}

/// `isSpecialBlock`.
fn is_special_block(comment: &str) -> bool {
    if comment.starts_with("/*")
        && (comment.contains("#include") || comment.contains("#define"))
    {
        return true;
    }
    comment.starts_with("// Output:") || comment.starts_with("// Unordered output:")
}

struct SpecialRes {
    tags: Regex,
    hashtags: Regex,
    end_url: Regex,
}

/// Upstream's three regexps. Go's `\s` is ASCII `[\t\n\f\r ]`, so it is
/// spelled out rather than left to Rust's Unicode `\s`.
fn special_res() -> &'static SpecialRes {
    static R: OnceLock<SpecialRes> = OnceLock::new();
    R.get_or_init(|| SpecialRes {
        tags: Regex::new(r"^\+?[a-z0-9-]+:").expect("tags"),
        hashtags: Regex::new(r"^#[a-z]+($|[\t\n\x0C\r ])").expect("hashtags"),
        end_url: Regex::new(r"[a-z]+://[^\t\n\x0C\r ]+$").expect("endURL"),
    })
}

/// `isSpecialLine`.
fn is_special_line(comment: &str) -> bool {
    if comment.starts_with("//export ") {
        return true;
    }
    let comment = comment.strip_prefix("//").unwrap_or(comment);
    let comment = comment.strip_prefix("/*").unwrap_or(comment);
    if comment.starts_with("  ") || comment.starts_with(" \t") || comment.starts_with('\t') {
        return true;
    }
    let comment = comment.trim();
    let re = special_res();
    re.tags.is_match(comment)
        || re.hashtags.is_match(comment)
        || re.end_url.is_match(comment)
        || comment.starts_with("+build")
}

fn compile_excludes(patterns: &[String]) -> Vec<Regex> {
    patterns
        .iter()
        .filter_map(|p| guff_analysis::regex_cache::cached_go_regex(p).ok())
        .collect()
}

fn match_any(s: &str, excludes: &[Regex]) -> bool {
    excludes.iter().any(|re| re.is_match(s))
}

/// `getText`: the group's text, one entry per source line (a block comment's
/// trailing empty line included), special and excluded lines replaced by the
/// sentinel.
fn get_text(cg: &CommentGroup, excludes: &[Regex]) -> String {
    if cg.list.first().is_some_and(|c| is_special_block(&c.text)) {
        return String::new();
    }
    let mut s = String::new();
    for c in &cg.list {
        let mut text = c.text.as_str();
        let is_block = text.starts_with("/*");
        if is_block {
            text = text.strip_prefix("/*").unwrap_or(text);
            text = text.strip_suffix("*/").unwrap_or(text);
        }
        for line in text.split('\n') {
            if is_special_line(line) {
                s.push_str(SPECIAL_REPLACER);
                s.push('\n');
                continue;
            }
            let line = if is_block {
                line
            } else {
                line.strip_prefix("//").unwrap_or(line)
            };
            if match_any(line, excludes) {
                s.push_str(SPECIAL_REPLACER);
            } else {
                s.push_str(line);
            }
            s.push('\n');
        }
    }
    s.pop();
    s
}

// --- getters -----------------------------------------------------------------

/// godot's `comment`: `lines` is a window `[first, first + len)` into the
/// file's shared line buffer.
struct Comment {
    first: usize,
    len: usize,
    text: String,
    /// `fset.Position(c.List[0].Slash)` — `//line`-adjusted.
    start: Position,
    decl: bool,
}

/// The `[firstLine, lastLine]` window every getter takes, or `None` where
/// upstream skips the group ("broken consistency, probably by the `//line`
/// directive").
fn window(fset: &guff::FileSet, cg: &CommentGroup, n_lines: usize) -> Option<(usize, usize)> {
    let first = fset.position(cg.pos()).line;
    let last = fset.position(cg.end()).line;
    if first < 1 || last < first || last as usize > n_lines {
        return None;
    }
    Some((first as usize - 1, (last - first) as usize + 1))
}

/// The groups `scope` checks, in upstream's order (`getComments`), each with
/// its window. Groups outside the file's line range are already dropped.
fn scope_groups<'a>(
    fset: &guff::FileSet,
    file: &'a guff::ast::File,
    lines: &[Vec<u8>],
    scope: Scope,
) -> Vec<(&'a CommentGroup, usize, usize)> {
    let with_window = |groups: Vec<&'a CommentGroup>| -> Vec<(&'a CommentGroup, usize, usize)> {
        groups
            .into_iter()
            .filter(|g| !g.list.is_empty())
            .filter_map(|g| window(fset, g, lines.len()).map(|(f, n)| (g, f, n)))
            .collect()
    };
    match scope {
        Scope::All => with_window(file.comments.iter().collect()),
        Scope::NoInline => with_window(file.comments.iter().collect())
            .into_iter()
            .filter(|&(g, first, n)| {
                if n != 1 {
                    return true;
                }
                // `c.lines[0][:c.start.Column-1]` — the code before the
                // comment on its line. Upstream panics where that slice is
                // out of range (column 0 after a `//line f:N` directive, or
                // a `/*line*/` column past the line) and reports nothing for
                // the package; the group is dropped here.
                let col = fset.position(g.pos()).column;
                let line = &lines[first];
                if col < 1 || (col - 1) as usize > line.len() {
                    return false;
                }
                let before = String::from_utf8_lossy(&line[..(col - 1) as usize]);
                before.trim().is_empty()
            })
            .collect(),
        Scope::TopLevel => {
            let mut out = with_window(block_comments(fset, file));
            out.extend(with_window(
                file.comments
                    .iter()
                    .filter(|c| fset.position(c.pos()).column == 1)
                    .collect(),
            ));
            out
        }
        Scope::Declarations => {
            let mut out = with_window(block_comments(fset, file));
            out.extend(with_window(declaration_docs(file)));
            out
        }
        Scope::Unknown => Vec::new(),
    }
}

/// `getComments`: the scope's comments with the `decl` flag set (`setDecl`
/// matches on the start position, first match only).
fn get_comments(
    fset: &guff::FileSet,
    file: &guff::ast::File,
    lines: &[Vec<u8>],
    scope: Scope,
    excludes: &[Regex],
) -> Vec<Comment> {
    let mut comments: Vec<Comment> = scope_groups(fset, file, lines, scope)
        .into_iter()
        .map(|(g, first, len)| Comment {
            first,
            len,
            text: get_text(g, excludes),
            start: fset.position(g.pos()),
            decl: false,
        })
        .collect();
    for d in declaration_docs(file) {
        if d.list.is_empty() || window(fset, d, lines.len()).is_none() {
            continue;
        }
        let start = fset.position(d.pos());
        if let Some(c) = comments.iter_mut().find(|c| c.start == start) {
            c.decl = true;
        }
    }
    comments
}

// --- checks ------------------------------------------------------------------

/// godot's `Issue`: `offset` is the start of the issue's physical line,
/// `line` its adjusted line.
struct Issue {
    offset: i64,
    line: i64,
    column: i64,
    message: &'static str,
    replacement: Vec<u8>,
}

/// The offset of line `idx` (0-based) of the comment's window:
/// `c.start.Offset - (c.start.Column - 1)` plus the raw lengths before it.
fn line_offset(c: &Comment, lines: &[Vec<u8>], idx: usize) -> i64 {
    let mut offset = c.start.offset - (c.start.column - 1);
    for i in 0..idx {
        offset += lines[c.first + i].len() as i64 + 1;
    }
    offset
}

/// `checkPeriod`.
fn check_period(c: &Comment, lines: &mut [Vec<u8>]) -> Option<Issue> {
    let text_lines: Vec<&str> = c.text.split('\n').collect();
    if !c.text.chars().any(is_go_letter) {
        return None;
    }
    let (idx, line) = text_lines
        .iter()
        .enumerate()
        .rev()
        .map(|(i, l)| (i, l.trim_end()))
        .find(|(_, l)| !l.is_empty())?;
    if has_suffix(line, LAST_CHARS) {
        return None;
    }
    // `c.lines[pos.line-1]` panics upstream past the window; nothing is
    // reported for such a group here.
    if idx >= c.len {
        return None;
    }
    let raw = &lines[c.first + idx];
    let column = line.len() as i64 + 1 + index_of(raw, text_lines[idx].as_bytes());
    let offset = line_offset(c, lines, idx);
    let raw = &lines[c.first + idx];
    if (raw.len() as i64) < column - 1 {
        return None;
    }
    let at = (column - 1) as usize;
    let mut replacement = raw[..at].to_vec();
    replacement.push(b'.');
    replacement.extend_from_slice(&raw[at..]);
    lines[c.first + idx] = replacement.clone();
    Some(Issue {
        offset,
        line: idx as i64 + 1 + c.start.line - 1,
        column,
        message: NO_PERIOD,
        replacement,
    })
}

/// `checkCapital`.
fn check_capital(c: &Comment, lines: &mut [Vec<u8>]) -> Vec<Issue> {
    let mut text = c.text.clone();
    for abbr in ABBREVIATIONS {
        text = text.replace(abbr, &abbr.replace('.', "_"));
    }

    const EMPTY: u8 = 1;
    const END_CHAR: u8 = 2;
    const END_OF_SENTENCE: u8 = 3;

    let mut pp: Vec<(usize, usize)> = Vec::new();
    let (mut line, mut column) = (1usize, 0usize);
    let mut state = if c.decl { EMPTY } else { END_OF_SENTENCE };
    for r in text.chars() {
        column += 1;
        if r == '\n' {
            line += 1;
            column = 0;
            if state == END_CHAR {
                state = END_OF_SENTENCE;
            }
            continue;
        }
        if r == '.' || r == '!' || r == '?' {
            state = END_CHAR;
            continue;
        }
        if r == ')' && state == END_CHAR {
            continue;
        }
        if r == ' ' {
            if state == END_CHAR {
                state = END_OF_SENTENCE;
            }
            continue;
        }
        if state == END_OF_SENTENCE && is_go_lower(r) {
            // Upstream indexes the *raw* line with the text's rune column;
            // where that panics it loses the whole package. Give up on the
            // group instead.
            if line > c.len {
                return Vec::new();
            }
            let Some(col) = rune_to_byte_column(&lines[c.first + line - 1], column) else {
                return Vec::new();
            };
            pp.push((line, col));
        }
        state = EMPTY;
    }

    let mut issues = Vec::new();
    for (pline, mut pcol) in pp {
        let is_block = lines[c.first].starts_with(b"/*");
        if (is_block && pline == 1) || !is_block {
            pcol += 2;
        }
        let offset = line_offset(c, lines, pline - 1);
        let column = pcol as i64 + c.start.column - 1;
        let original = &lines[c.first + pline - 1];
        if column < 1 {
            continue;
        }
        let Some(rcol) = byte_to_rune_column(original, column as usize) else {
            continue;
        };
        let Some(&r) = go_runes(original).get(rcol - 1) else {
            continue;
        };
        let mut buf = [0u8; 4];
        let rep = go_to_title(r).encode_utf8(&mut buf).as_bytes();
        let at = (column - 1) as usize;
        // Upstream `continue`s here but leaves a zero `Issue` in its
        // preallocated slice, which golangci reports at 1:1 with an empty
        // message and an empty edit. That artefact (a title case longer in
        // UTF-8 than the rest of the line, e.g. `ɐ` → `Ɐ` at the end of a
        // non-last line) is not reproduced.
        if original.len() < at + rep.len() {
            continue;
        }
        let mut replacement = original[..at].to_vec();
        replacement.extend_from_slice(rep);
        replacement.extend_from_slice(&original[at + rep.len()..]);
        lines[c.first + pline - 1] = replacement.clone();
        issues.push(Issue {
            offset,
            line: pline as i64 + c.start.line - 1,
            column,
            message: NO_CAPITAL,
            replacement,
        });
    }
    issues
}

/// The reparse mode of the `declarations` scope: comments, but no function
/// bodies and no node ids.
///
/// That scope reads only the docs of top-level declarations and the comments
/// inside top-level `var (` / `const (` groups (`scope_groups`), so
/// the statement trees of the reparse were built, stamped and dropped without
/// being looked at — on prometheus `./...` most of godot's time
/// (PERF_TASKS_V9 §V9-25). Skipping a body drops its comments from
/// `file.comments`, and the next declaration's doc group is still formed after
/// the `}` token, exactly as before. It also hides most syntax errors inside a
/// body, which cannot matter here: such a file fails the analysis load, the
/// package is ill-typed, and godot (`run_despite_errors: false`) never runs.
/// Nothing here reads a node id.
const DECL_SCOPE_MODE: Mode = Mode(COMMENTS_ONLY.0 | SKIP_FUNC_BODIES.0 | SKIP_STAMP_NODE_IDS.0);

/// Whether skipping function bodies leaves the `declarations` scope unchanged
/// for this file. Two shapes can put a body's comment in front of godot:
///
/// - a function literal inside a top-level `var (` / `const (` group, whose
///   body comments at column 2 `block_comments` would pick up (only in
///   unformatted code, but upstream checks them);
/// - a `//line` or `/*line` directive inside a body, which the byte-level body
///   skipper does not record, so every reported line after it would move.
///
/// Either one sends the file down the full reparse. `file` is the analysis AST
/// of the same source, which has the same declarations as the reparse.
fn bodies_are_invisible(file: &guff::ast::File, src: Option<&[u8]>) -> bool {
    let Some(src) = src else {
        return false;
    };
    if src
        .windows(7)
        .any(|w| w == b"//line " || w == b"/*line ")
    {
        return false;
    }
    for decl in &file.decls {
        let Decl::GenDecl(g) = decl else {
            continue;
        };
        if g.lparen.0 == 0 {
            continue;
        }
        let mut has_func_lit = false;
        walk::preorder(walk::decl_ref(decl), |n| {
            if matches!(n, NodeRef::FuncLit(_)) {
                has_func_lit = true;
            }
            !has_func_lit
        });
        if has_func_lit {
            return false;
        }
    }
    true
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "godot requires inspect analyzer".to_string())?;

    let options = pass
        .settings::<GodotOptions>("godot")
        .cloned()
        .unwrap_or_default();
    let scope = Scope::parse(&options.scope);
    if scope == Scope::Unknown || (!options.period && !options.capital) {
        return Ok(None);
    }
    let excludes = compile_excludes(&options.exclude);

    let mut diags: Vec<Diagnostic> = Vec::new();
    let paths: Vec<_> = pass.pkg().compiled_go_files.clone();
    let fset = pass.fset().clone();
    let n = pass.files().len();

    for i in 0..n {
        let file = &pass.files()[i];
        let Some(path) = paths.get(i) else {
            continue;
        };
        let owned;
        let src: &[u8] = match pass.pkg().source_bytes(i) {
            Some(b) => b,
            None => match std::fs::read(path) {
                Ok(b) => {
                    owned = b;
                    &owned
                }
                Err(_) => continue,
            },
        };
        let reparsed = if scope == Scope::Declarations && bodies_are_invisible(file, Some(src)) {
            reparse_with_mode(path, Some(src), DECL_SCOPE_MODE)
        } else {
            reparse_with_comments(path, Some(src))
        };
        let Some((re_fset, parsed)) = reparsed else {
            continue;
        };
        if parsed.comments.is_empty() {
            continue;
        }
        let Some(ft) = fset.file(file.pos()) else {
            continue;
        };

        let mut lines: Vec<Vec<u8>> = src.split(|&b| b == b'\n').map(<[u8]>::to_vec).collect();
        let comments = get_comments(&re_fset, &parsed, &lines, scope, &excludes);
        let mut issues = Vec::new();
        for c in &comments {
            if options.period {
                issues.extend(check_period(c, &mut lines));
            }
            if options.capital {
                issues.extend(check_capital(c, &mut lines));
            }
        }
        // `sortIssues`: by line, then column.
        issues.sort_by_key(|iss| (iss.line, iss.column));

        for iss in issues {
            // `f.Pos(offset)` panics past the file upstream.
            if iss.offset < 0 || iss.offset > ft.size() {
                continue;
            }
            let pos = (ft.base() + iss.offset) as u32;
            // `goanalysis.EndOfLinePos(f, iss.Pos.Line)` — the adjusted line,
            // used as a physical one.
            let end = if iss.line < 1 {
                None
            } else if iss.line as usize >= ft.line_count() {
                Some((ft.base() + ft.size()) as u32)
            } else {
                Some(ft.line_start(iss.line as usize + 1).0 as u32 - 1)
            };
            let edit = end.filter(|&e| e >= pos).and_then(|end| {
                // A replacement that is not UTF-8 (upstream splices bytes) is
                // not offered as a fix.
                String::from_utf8(iss.replacement)
                    .ok()
                    .map(|new_text| TextEdit { pos, end, new_text, empty_non_nil: false })
            });
            diags.push(Diagnostic {
                pos,
                end: end.unwrap_or(0),
                message: iss.message.to_string(),
                suggested_fixes: edit
                    .map(|e| {
                        vec![SuggestedFix {
                            message: String::new(),
                            text_edits: vec![e],
                        }]
                    })
                    .unwrap_or_default(),
                ..Diagnostic::default()
            });
        }
    }

    for d in diags {
        pass.report(d);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "godot",
        doc: "Check if comments end in a period",
        url: "https://github.com/tetafro/godot",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    /// What the `declarations` scope sees: each group's position and text.
    fn decl_scope_groups(fset: &guff::FileSet, file: &guff::ast::File, src: &str) -> Vec<(i64, i64, String)> {
        let lines: Vec<Vec<u8>> = src.as_bytes().split(|&b| b == b'\n').map(<[u8]>::to_vec).collect();
        scope_groups(fset, file, &lines, Scope::Declarations)
            .into_iter()
            .map(|(g, _, _)| {
                let p = fset.position(g.pos());
                (p.line, p.column, get_text(g, &[]))
            })
            .collect()
    }

    /// The body-skipping reparse finds exactly the groups the full reparse
    /// finds, for every shape where a body sits next to what the scope reads.
    #[test]
    fn decl_scope_mode_sees_what_the_full_reparse_sees() {
        let sources = [
            // Doc right after a body whose last line is a comment.
            "package p\n\n// A does.\nfunc A() {\n\tx := 1\n\t_ = x\n\t// trailing\n}\n// B does\nfunc B() {}\n",
            // Comment on the `}` line, then a doc.
            "package p\n\nfunc A() {\n\t_ = 1\n} // after brace\n\n// B does\nfunc B() { /* inline */ }\n",
            // Bodies with braces in strings, runes, raw strings and comments.
            "package p\n\n// A\nfunc A() {\n\ts := \"}{\"\n\tr := '}'\n\tq := `}\n{`\n\t/* } */ // {\n\t_, _, _ = s, r, q\n}\n\n// B\nfunc B() {}\n",
            // Groups, with and without parens, and a method.
            "package p\n\n// Grouped consts\nconst (\n\t// A is a\n\tA = 1\n\t// free floating\n\n\tB = 2 // trailing\n)\n\nconst C = 3\n\n// T is\ntype T struct{}\n\n// M does\nfunc (T) M() {\n\t// body\n}\n",
            // Nested function literals in a body.
            "package p\n\n// F\nfunc F() {\n\tf := func() {\n\t\t// inside\n\t\tg := func() {}\n\t\t_ = g\n\t}\n\t_ = f\n}\n// G\nvar G = 1\n",
            // Function literal outside a group: its body is not in scope.
            "package p\n\n// V\nvar V = func() {\n\t// inside\n}\n\n// W\nfunc W() {}\n",
            // Doc separated by a blank line (not a doc), CRLF line ends.
            "package p\r\n\r\n// not a doc\r\n\r\nfunc A() {\r\n\t// x\r\n}\r\n\r\n// B\r\nfunc B() {}\r\n",
            // Generic function and a body with a label and goto.
            "package p\n\n// Map maps\nfunc Map[T any](xs []T) []T {\nL:\n\tfor range xs {\n\t\tgoto L\n\t}\n\treturn xs\n}\n",
        ];
        for src in sources {
            let path = Path::new("x.go");
            let (fset_full, full) = reparse_with_comments(path, Some(src.as_bytes())).unwrap();
            assert!(bodies_are_invisible(&full, Some(src.as_bytes())), "{src}");
            let (fset_skip, skip) =
                reparse_with_mode(path, Some(src.as_bytes()), DECL_SCOPE_MODE).unwrap();
            assert_eq!(
                decl_scope_groups(&fset_full, &full, src),
                decl_scope_groups(&fset_skip, &skip, src),
                "{src}"
            );
        }
    }

    /// The wrapper's `cmp.Or` makes an empty scope `declarations`; any other
    /// unknown string checks nothing (measured against golangci-lint 2.15.0:
    /// `scope: bogus` reports 0 on the godot-upstream tree).
    #[test]
    fn scope_parse_follows_the_wrapper_and_the_switch() {
        assert_eq!(Scope::parse(""), Scope::Declarations);
        assert_eq!(Scope::parse("declarations"), Scope::Declarations);
        assert_eq!(Scope::parse("toplevel"), Scope::TopLevel);
        assert_eq!(Scope::parse("noinline"), Scope::NoInline);
        assert_eq!(Scope::parse("all"), Scope::All);
        assert_eq!(Scope::parse("Declarations"), Scope::Unknown);
    }

    /// Go's predicates are general categories, not Rust's derived properties.
    #[test]
    fn unicode_predicates_are_gos() {
        assert!(is_go_lower('a') && is_go_lower('é') && is_go_lower('ǆ'));
        // Lo / Lm are Rust-lowercase but not Ll.
        assert!('ª'.is_lowercase() && !is_go_lower('ª'));
        assert!('ʰ'.is_lowercase() && !is_go_lower('ʰ'));
        assert!(is_go_letter('ª') && is_go_letter('ʰ') && is_go_letter('Ж'));
        // A combining mark is Alphabetic but not a letter.
        assert!('\u{0345}'.is_alphabetic() && !is_go_letter('\u{0345}'));
        // Simple titlecase mapping, not full uppercase.
        assert_eq!(go_to_title('a'), 'A');
        assert_eq!(go_to_title('ü'), 'Ü');
        assert_eq!(go_to_title('ǆ'), 'ǅ');
        assert_eq!(go_to_title('ß'), 'ß');
        assert_eq!(go_to_title('ა'), 'ა');
        assert_eq!(go_to_title('\u{1FB3}'), '\u{1FBC}');
        assert_eq!(go_to_title('\u{1F80}'), '\u{1F88}');
    }

    /// `runeToByteColumn` / `byteToRuneColumn` with Go's decoding: an invalid
    /// byte is one rune that re-encodes as three bytes.
    #[test]
    fn rune_byte_columns_match_go() {
        assert_eq!(rune_to_byte_column("aé b".as_bytes(), 4), Some(5));
        assert_eq!(byte_to_rune_column("aé b".as_bytes(), 5), Some(4));
        assert_eq!(rune_to_byte_column(b"a\xffb", 3), Some(5));
        assert_eq!(byte_to_rune_column(b"a\xffb", 3), Some(3));
        assert_eq!(rune_to_byte_column(b"ab", 4), None);
        assert_eq!(byte_to_rune_column(b"ab", 4), None);
    }

    /// The shapes the body skip would change go down the full reparse.
    #[test]
    fn bodies_that_matter_take_the_full_reparse() {
        let sources = [
            // A function literal in a `var (` group with a column-2 comment.
            "package p\n\nvar (\n\tf = func() {\n\t// in a body at column 2\n\t}\n)\n",
            "package p\n\nconst (\n\tA = len([1]func(){func() {}})\n)\n",
            // `//line` and `/*line` directives move every later line.
            "package p\n\nfunc A() {\n//line other.go:100\n}\n\n// B\nfunc B() {}\n",
            "package p\n\nfunc A() {\n\t/*line other.go:100*/ _ = 1\n}\n",
        ];
        for src in sources {
            let (_, full) = reparse_with_comments(Path::new("x.go"), Some(src.as_bytes())).unwrap();
            assert!(!bodies_are_invisible(&full, Some(src.as_bytes())), "{src}");
        }
        let (_, f) = reparse_with_comments(Path::new("x.go"), Some(b"package p\n")).unwrap();
        assert!(!bodies_are_invisible(&f, None));
    }
}
