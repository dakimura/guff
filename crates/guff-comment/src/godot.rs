//! Port of [`github.com/tetafro/godot`](https://github.com/tetafro/godot)
//! (golangci-lint wrapper in `pkg/golinters/godot`).
//!
//! Defaults match golangci-lint: `scope=declarations`, `period=true`,
//! `capital=false`, empty exclude list.
//!
//! Comments are re-parsed with [`PARSE_COMMENTS`] because production package
//! load uses `Mode::NONE`, which drops lead comments after the package clause.
//!
//! Settings: `linters.settings.godot` (`scope` / `exclude` / `period` / `capital`).
//! DEFERRED: SuggestedFix; block comments inside `const (` / `var (` groups;
//! full `toplevel` / `noinline` scopes (unknown → `declarations`).

use std::sync::OnceLock;

use guff::ast::{CommentGroup, Decl};
use guff::parser::{Mode, COMMENTS_ONLY, SKIP_FUNC_BODIES, SKIP_STAMP_NODE_IDS};
use guff::walk::{self, NodeRef};
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};
use regex::Regex;

use crate::options::GodotOptions;
use crate::util::{
    block_comments, comment_group_raw_text, declaration_docs, line_pos,
    reparse_with_comments, reparse_with_mode,
};

const NO_PERIOD: &str = "Comment should end in a period";
const NO_CAPITAL: &str = "Sentence should start with a capital letter";

const LAST_CHARS: &[&str] = &[
    ".", "?", "!", ".)", "?)", "!)", "。", "？", "！", "。）", "？）", "！）",
    "<godotSpecialReplacer>",
];

const ABBREVIATIONS: &[&str] = &[
    "i.e.", "i. e.", "e.g.", "e. g.", "etc.", "I.e.", "I. e.", "E.g.", "E. g.",
    "Etc.", "I.E.", "I. E.", "E.G.", "E. G.", "ETC.",
];

fn has_suffix(s: &str, suffixes: &[&str]) -> bool {
    suffixes.iter().any(|suf| s.ends_with(suf))
}

fn is_special_block(comment: &str) -> bool {
    if comment.starts_with("/*")
        && (comment.contains("#include") || comment.contains("#define"))
    {
        return true;
    }
    comment.starts_with("// Output:") || comment.starts_with("// Unordered output:")
}

fn is_special_line(line: &str) -> bool {
    if line.starts_with("//export ") {
        return true;
    }
    let mut body = line;
    if let Some(rest) = body.strip_prefix("//") {
        body = rest;
    } else if let Some(rest) = body.strip_prefix("/*") {
        body = rest;
    }
    if body.starts_with("  ") || body.starts_with(" \t") || body.starts_with('\t') {
        return true;
    }
    let trimmed = body.trim();
    let tag = trimmed.trim_start_matches('+');
    if let Some((name, _)) = tag.split_once(':') {
        if !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return true;
        }
    }
    if trimmed.starts_with('#') {
        let rest = &trimmed[1..];
        let end = rest
            .find(|c: char| !c.is_ascii_lowercase())
            .unwrap_or(rest.len());
        if end > 0 && (end == rest.len() || rest[end..].starts_with(char::is_whitespace)) {
            return true;
        }
    }
    if trimmed.contains("://") {
        if let Some(idx) = trimmed.rfind("://") {
            let before = &trimmed[..idx];
            if before
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_lowercase())
                .count()
                > 0
                && !trimmed[idx..].contains(char::is_whitespace)
            {
                return true;
            }
        }
    }
    trimmed.starts_with("+build")
}

fn compile_excludes(patterns: &[String]) -> Vec<Regex> {
    patterns
        .iter()
        .filter_map(|p| Regex::new(p).ok())
        .collect()
}

fn match_any(s: &str, excludes: &[Regex]) -> bool {
    excludes.iter().any(|re| re.is_match(s))
}

/// Build checkable comment text (special / excluded lines → replacer).
fn comment_check_text(cg: &CommentGroup, excludes: &[Regex]) -> String {
    if cg.list.is_empty() {
        return String::new();
    }
    if is_special_block(&cg.list[0].text) {
        return String::new();
    }

    let mut text_lines = Vec::new();
    for c in &cg.list {
        let raw = &c.text;
        let is_block = raw.starts_with("/*");
        let stripped = if is_block {
            let mut s = raw[2..].to_string();
            if s.ends_with("*/") {
                s.truncate(s.len() - 2);
            }
            s
        } else {
            raw.strip_prefix("//").unwrap_or(raw).to_string()
        };
        // A `//` comment is exactly one line, and `"".lines()` yields **zero**
        // items — so splitting dropped a bare `//` entirely and every line
        // after it in the group shifted up by one. Upstream joins one entry per
        // comment, blank included. The blank lines are not decoration here:
        // `check_period` reports the last non-empty line by index, and
        // `check_capital`'s state machine treats a newline as a sentence
        // boundary.
        let lines: Vec<&str> = if is_block {
            stripped.lines().collect()
        } else {
            vec![stripped.as_str()]
        };
        for line in lines {
            let check_line = if is_block {
                line.to_string()
            } else {
                format!("//{line}")
            };
            if is_special_line(&check_line) || match_any(line, excludes) {
                text_lines.push("<godotSpecialReplacer>".to_string());
            } else {
                text_lines.push(line.to_string());
            }
        }
    }
    text_lines.join("\n")
}

/// The **last non-empty line** of the comment, as a 1-based index into `text`,
/// when that line does not end a sentence.
///
/// Upstream reports there rather than at the comment's start, which for a
/// multi-line doc comment is a different line — `checkPeriod` walks the lines
/// backwards and builds its position from the one it stops on. guff reported
/// the comment's first line, so every multi-line comment godot flagged was
/// misplaced: 11 on cobra alone, counted once as a guff-only finding and again
/// as a golangci-only one.
fn check_period(text: &str) -> Option<usize> {
    if text.is_empty() {
        return None;
    }
    let has_letters = text.chars().any(|c| c.is_alphabetic());
    if !has_letters {
        return None;
    }

    let lines: Vec<&str> = text.lines().collect();
    let mut found: Option<(usize, &str)> = None;
    for (i, line) in lines.iter().enumerate().rev() {
        let trimmed = line.trim_end();
        if !trimmed.is_empty() {
            found = Some((i + 1, trimmed));
            break;
        }
    }
    let (idx, last) = found?;
    (!has_suffix(last, LAST_CHARS)).then_some(idx)
}

// godot also computes a *column* — one past the end of the offending line,
// shifted back out to the raw source by
// `pos.column += strings.Index(c.lines[…], …)` — and golangci-lint throws it
// away: its JSON reports column 1 for every godot finding, checked against
// cobra. Only the line survives, so only the line is computed here. `godox`
// carries the same note for the same reason, one function up.

/// The edit that inserts godot's missing period, and the line it rewrites.
///
/// godot builds `Issue.Replacement` as the whole *raw* line with a `.` spliced
/// in at the column it computed, and golangci replaces from the issue position
/// to the end of that line with it. The column matters: for `/* text */` the
/// period belongs after `text`, not after the closing marker, so appending to
/// the trimmed line would write `/* text */.`.
///
/// The column is recovered the way godot recovers it — by finding the comment's
/// own text inside the raw line (`strings.Index`) and stepping past its trimmed
/// end. A line that an `exclude` pattern replaced with godot's sentinel is not
/// findable that way, and gets no fix rather than a guessed one.
fn period_edit(raw_line: &str, text_line: &str) -> Option<String> {
    let trimmed = text_line.trim_end();
    if trimmed.is_empty() {
        return None;
    }
    let at = raw_line.find(trimmed)? + trimmed.len();
    Some(format!("{}.{}", &raw_line[..at], &raw_line[at..]))
}

/// The text of source line `line` (1-based), without its newline.
fn raw_source_line(src: &[u8], line: i64) -> Option<&str> {
    if line < 1 {
        return None;
    }
    std::str::from_utf8(src)
        .ok()?
        .split('\n')
        .nth((line - 1) as usize)
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
}

/// Returns true if any sentence after the first should start with a capital
/// and currently starts with lowercase (declaration docs skip the first word).
fn check_capital(text: &str, is_decl: bool) -> bool {
    if text.is_empty() {
        return false;
    }
    let mut cleaned = text.to_string();
    for abbr in ABBREVIATIONS {
        let repl = abbr.replace('.', "_");
        cleaned = cleaned.replace(abbr, &repl);
    }

    // empty=1, endChar=2, endOfSentence=3
    let mut state = if is_decl { 1 } else { 3 };
    for r in cleaned.chars() {
        match r {
            '\n' => {
                if state == 2 {
                    state = 3;
                }
            }
            '.' | '!' | '?' => state = 2,
            ')' if state == 2 => {}
            ' ' => {
                if state == 2 {
                    state = 3;
                }
            }
            c if state == 3 && c.is_lowercase() => return true,
            _ => state = 1,
        }
    }
    false
}

fn collect_comment_groups<'a>(
    fset: &guff::FileSet,
    parsed: &'a guff::ast::File,
    scope: &str,
) -> Vec<&'a CommentGroup> {
    match scope {
        "all" => parsed.comments.iter().collect(),
        // godot's `declarations` scope is `getBlockComments() ++
        // getDeclarationComments()` — the docs of top-level decls *and* the
        // comments inside `var (` / `const (` groups.
        //
        // DEFERRED: toplevel / noinline — fall back to declarations.
        _ => {
            let mut out = block_comments(fset, parsed);
            out.extend(declaration_docs(parsed));
            out
        }
    }
}

/// The reparse mode of the `declarations` scope: comments, but no function
/// bodies and no node ids.
///
/// That scope reads only the docs of top-level declarations and the comments
/// inside top-level `var (` / `const (` groups (`collect_comment_groups`), so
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
    let excludes = compile_excludes(&options.exclude);
    let is_decl_scope = options.scope != "all";

    let mut pending: Vec<(u32, String, Option<TextEdit>)> = Vec::new();
    let paths: Vec<_> = pass.pkg().compiled_go_files.clone();
    let fset = pass.fset().clone();
    let n = pass.files().len();

    for i in 0..n {
        let file = &pass.files()[i];
        let Some(path) = paths.get(i) else {
            continue;
        };
        let src = pass.pkg().source_bytes(i);
        let reparsed = if is_decl_scope && bodies_are_invisible(file, src) {
            reparse_with_mode(path, src, DECL_SCOPE_MODE)
        } else {
            reparse_with_comments(path, src)
        };
        let Some((re_fset, parsed)) = reparsed else {
            continue;
        };
        for doc in collect_comment_groups(&re_fset, &parsed, &options.scope) {
            if comment_group_raw_text(doc).trim().is_empty() {
                continue;
            }
            let text = comment_check_text(doc, &excludes);
            let start_line = re_fset.position(doc.pos()).line;
            let period_at = if options.period {
                check_period(&text)
            } else {
                None
            };
            // DEFERRED: `checkCapital` returns a position per sentence too;
            // `capital` is off by default, so this still reports it at the
            // comment's start.
            let capital = options.capital && check_capital(&text, is_decl_scope);
            if period_at.is_none() && !capital {
                continue;
            }
            if let Some(idx) = period_at {
                let line = start_line + idx as i64 - 1;
                if let Some(pos) = line_pos(&fset, file.pos(), line) {
                    // The replacement is the whole line, so the edit spans the
                    // whole line — up to but not including its newline, since
                    // godot's `Replacement` does not carry one.
                    let edit = pass
                        .pkg()
                        .source_bytes(i)
                        .and_then(|src| raw_source_line(src, line))
                        .zip(text.lines().nth(idx - 1))
                        .and_then(|(raw, text_line)| {
                            let replacement = period_edit(raw, text_line)?;
                            Some(TextEdit {
                                pos,
                                end: pos + raw.len() as u32,
                                new_text: replacement,
                            })
                        });
                    pending.push((pos, NO_PERIOD.to_string(), edit));
                }
            }
            if capital {
                if let Some(pos) = line_pos(&fset, file.pos(), start_line) {
                    // DEFERRED: `capital` is off by default and its position is
                    // already approximated (see above), so no fix is offered.
                    pending.push((pos, NO_CAPITAL.to_string(), None));
                }
            }
        }
    }

    for (pos, message, edit) in pending {
        let Some(edit) = edit else {
            pass.reportf(pos, message);
            continue;
        };
        pass.report(Diagnostic {
            pos,
            message: message.clone(),
            suggested_fixes: vec![SuggestedFix {
                message,
                text_edits: vec![edit],
            }],
            ..Diagnostic::default()
        });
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
    fn decl_scope_groups(fset: &guff::FileSet, file: &guff::ast::File) -> Vec<(i64, i64, String)> {
        collect_comment_groups(fset, file, "declarations")
            .into_iter()
            .map(|g| {
                let p = fset.position(g.pos());
                (p.line, p.column, comment_group_raw_text(g))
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
                decl_scope_groups(&fset_full, &full),
                decl_scope_groups(&fset_skip, &skip),
                "{src}"
            );
        }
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
