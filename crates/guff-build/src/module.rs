//! `go.mod` parsing and module root discovery.

use std::fs;
use std::path::{Path, PathBuf};

use crate::package::BuildError;

/// Parsed contents of a `go.mod` file (subset).
///
/// Equivalent to the fields `go/build` reads via `go list` in module mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModFile {
    pub module_path: String,
    pub go_version: Option<String>,
    pub requires: Vec<Require>,
    /// `replace` directives (old path[/version] → new path[/version or local]).
    pub replaces: Vec<Replace>,
    /// True when the file contains an `exclude` directive (native lister bails).
    pub has_exclude: bool,
    /// True when the file contains a `retract` directive (native lister bails).
    pub has_retract: bool,
    /// `godebug` entries, one per line, as the text after the verb (or the
    /// whole line inside a `godebug ( … )` block). Kept raw: the native
    /// lister only decides whether `cmd/go` would accept them, and leaves
    /// every rejection — and its wording — to `go list`.
    pub godebugs: Vec<String>,
    /// `ignore` directives (go1.25): directories a `...` pattern skips.
    pub ignores: IgnorePatterns,
}

/// `cmd/go`'s `search.IgnorePatterns`: `./dir` is that directory of the
/// module, `dir` one of that name (or path) anywhere in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IgnorePatterns {
    relative: Vec<String>,
    any: Vec<String>,
    /// An entry `x/mod` refuses (`ignore directive expects exactly one
    /// argument`), or one this parser does not read. Left to `go list`.
    pub unsupported: bool,
}

impl IgnorePatterns {
    fn add(&mut self, entry: &str) {
        let pattern = entry.trim_matches(['"', '`']);
        if pattern.is_empty() || pattern.contains([' ', '\t', '(', ')', '"', '`', '\\']) {
            self.unsupported = true;
            return;
        }
        match pattern.strip_prefix("./") {
            Some(rel) => self.relative.push(slashed(rel)),
            None => self.any.push(slashed(pattern)),
        }
    }

    /// Whether a walk skips `dir`, given relative to the module root.
    pub fn should_ignore(&self, dir: &Path) -> bool {
        if self.relative.is_empty() && self.any.is_empty() {
            return false;
        }
        let dir = slashed(&dir.to_string_lossy().replace('\\', "/"));
        self.relative.iter().any(|p| dir.starts_with(p)) || self.any.iter().any(|p| dir.contains(p))
    }
}

/// `search.normalizePath`: a slash at either end.
fn slashed(path: &str) -> String {
    let start = if path.starts_with('/') { "" } else { "/" };
    let end = if path.ends_with('/') { "" } else { "/" };
    format!("{start}{path}{end}")
}

/// A `require` directive entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Require {
    pub path: String,
    pub version: String,
    pub indirect: bool,
}

/// A `replace` directive entry.
///
/// `new_version` empty means a local filesystem replace (`=> ../foo`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replace {
    pub old_path: String,
    pub old_version: String,
    pub new_path: String,
    pub new_version: String,
}

/// Walks upward from `start` to find a directory containing `go.mod`.
pub fn find_module_root(start: &Path) -> Option<PathBuf> {
    // Lexical, like `modload.findModuleRoot` walking up from `base.Cwd()`:
    // a module reached through a symlink keeps the path it was reached by.
    let dir = crate::wd::abs_path(start).ok()?;
    if !dir.is_dir() {
        return None;
    }
    let mut dir = dir;
    loop {
        if dir.join("go.mod").is_file() {
            return Some(dir.to_path_buf());
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// Parses a `go.mod` file at `path`.
pub fn parse_mod_file(path: &Path) -> Result<ModFile, BuildError> {
    let data = fs::read_to_string(path)?;
    parse_mod_contents(&data)
}

/// Parses `go.mod` contents.
pub fn parse_mod_contents(data: &str) -> Result<ModFile, BuildError> {
    let mut module_path = String::new();
    let mut go_version = None;
    let mut requires = Vec::new();
    let mut replaces = Vec::new();
    let mut has_exclude = false;
    let mut has_retract = false;
    let mut godebugs = Vec::new();
    let mut ignores = IgnorePatterns::default();
    let mut block: Option<BlockKind> = None;

    for raw in data.lines() {
        let indirect_hint = raw.contains("//") && raw.contains("indirect");
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line == ")" {
            block = None;
            continue;
        }
        if is_empty_block(line) {
            continue;
        }
        // Every line of an `ignore (` block is an entry: `require` is a directory
        // there, not a directive.
        if matches!(block, Some(BlockKind::IgnoreDirs)) {
            ignores.add(line);
            continue;
        }
        if let Some(rest) = directive(line, "ignore") {
            match rest {
                "(" => block = Some(BlockKind::IgnoreDirs),
                "()" => {}
                _ => ignores.add(rest),
            }
            continue;
        }
        if line.starts_with("module ") {
            module_path = line["module ".len()..].trim().to_string();
            continue;
        }
        if line.starts_with("go ") {
            go_version = Some(line["go ".len()..].trim().to_string());
            continue;
        }
        if line.starts_with("toolchain ") {
            continue;
        }
        if starts_directive(line, "exclude") {
            has_exclude = true;
            if line.contains('(') && !line.contains(')') {
                block = Some(BlockKind::Ignore);
            }
            continue;
        }
        if starts_directive(line, "retract") {
            has_retract = true;
            if line.contains('(') && !line.contains(')') {
                block = Some(BlockKind::Ignore);
            }
            continue;
        }
        // Inside a `godebug (` block every line is an entry, even one that
        // reads like a directive: `x/mod` takes it as a multi-argument entry
        // and refuses it, so it must reach validation.
        if matches!(block, Some(BlockKind::Godebug)) {
            godebugs.push(line.to_string());
            continue;
        }
        if let Some(rest) = godebug_directive(line) {
            // `godebug ( … )` on one line is not a block `x/mod` reads the
            // way this parser would: keep the paren so the entry fails
            // validation and the lister defers to `go list`.
            match rest.strip_prefix('(').map(str::trim) {
                Some("") => block = Some(BlockKind::Godebug),
                Some(")") => {}
                _ => godebugs.push(rest.to_string()),
            }
            continue;
        }
        if starts_directive(line, "require") {
            if let Some(rest) = open_block(line, "require") {
                block = Some(BlockKind::Require);
                if !rest.is_empty() {
                    if let Some(mut req) = parse_require_line(rest) {
                        req.indirect = req.indirect || indirect_hint;
                        requires.push(req);
                    }
                }
            } else if let Some(mut req) =
                parse_require_line(line.strip_prefix("require ").unwrap_or(line))
            {
                req.indirect = req.indirect || indirect_hint;
                requires.push(req);
            }
            continue;
        }
        if starts_directive(line, "replace") {
            if let Some(rest) = open_block(line, "replace") {
                block = Some(BlockKind::Replace);
                if !rest.is_empty() {
                    if let Some(r) = parse_replace_line(rest) {
                        replaces.push(r);
                    }
                }
            } else if let Some(r) = parse_replace_line(line.strip_prefix("replace ").unwrap_or(line))
            {
                replaces.push(r);
            }
            continue;
        }
        match block {
            Some(BlockKind::Require) => {
                if let Some(mut req) = parse_require_line(line) {
                    req.indirect = req.indirect || indirect_hint;
                    requires.push(req);
                }
            }
            Some(BlockKind::Replace) => {
                if let Some(r) = parse_replace_line(line) {
                    replaces.push(r);
                }
            }
            Some(BlockKind::Godebug) => unreachable!("handled before the directives"),
            Some(BlockKind::IgnoreDirs) => unreachable!("handled before the directives"),
            Some(BlockKind::Ignore) => {}
            None => {}
        }
    }

    if module_path.is_empty() {
        return Err(BuildError::Import("go.mod: missing module directive".into()));
    }

    Ok(ModFile {
        module_path,
        go_version,
        requires,
        replaces,
        has_exclude,
        has_retract,
        godebugs,
        ignores,
    })
}

#[derive(Clone, Copy)]
enum BlockKind {
    Require,
    Replace,
    Godebug,
    IgnoreDirs,
    Ignore,
}

/// `require ()`: a block that is closed where it is opened, with nothing in it.
pub fn is_empty_block(line: &str) -> bool {
    line.strip_suffix(')').is_some_and(|open| open.trim_end().ends_with('('))
}

/// The text after a `godebug` verb, which `x/mod`'s lexer separates from it
/// by a space, a tab or a `(`. `None` when the line is another directive.
pub fn godebug_directive(line: &str) -> Option<&str> {
    directive(line, "godebug")
}

fn directive<'a>(line: &'a str, verb: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(verb)?;
    match rest.chars().next() {
        None => Some(""),
        Some(' ' | '\t' | '\r') => Some(rest.trim_start_matches([' ', '\t', '\r'])),
        Some('(') => Some(rest),
        Some(_) => None,
    }
}

fn starts_directive(line: &str, name: &str) -> bool {
    line.strip_prefix(name)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '(']))
}

/// Returns `Some(rest)` when `line` opens a parenthesized block (`name (`).
fn open_block<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(name)?.trim_start();
    let rest = rest.strip_prefix('(')?.trim();
    if rest == ")" {
        return Some("");
    }
    Some(rest)
}

/// Maps `import_path` within a module to a filesystem directory.
pub fn module_import_dir(module_root: &Path, module_path: &str, import_path: &str) -> Option<PathBuf> {
    if import_path == module_path {
        return Some(module_root.to_path_buf());
    }
    let prefix = format!("{module_path}/");
    if !import_path.starts_with(&prefix) {
        return None;
    }
    let rel = &import_path[prefix.len()..];
    if rel.is_empty() || rel.contains("..") {
        return None;
    }
    Some(module_root.join(rel))
}

fn parse_require_line(line: &str) -> Option<Require> {
    let indirect = line.contains("indirect");
    let line = line.trim().trim_end_matches(')');
    if line.is_empty() {
        return None;
    }
    let mut parts = line.split_whitespace();
    let path = parts.next()?;
    let version = parts.next().unwrap_or("").to_string();
    Some(Require {
        path: path.to_string(),
        version,
        indirect,
    })
}

fn parse_replace_line(line: &str) -> Option<Replace> {
    let line = line.trim().trim_end_matches(')');
    if line.is_empty() {
        return None;
    }
    let (left, right) = line.split_once("=>")?;
    let mut left = left.split_whitespace();
    let old_path = left.next()?.to_string();
    let old_version = left.next().unwrap_or("").to_string();
    let mut right = right.split_whitespace();
    let new_path = right.next()?.to_string();
    let new_version = right.next().unwrap_or("").to_string();
    Some(Replace {
        old_path,
        old_version,
        new_path,
        new_version,
    })
}

fn strip_comment(line: &str) -> &str {
    match line.find("//") {
        Some(i) => &line[..i],
        None => line,
    }
}
