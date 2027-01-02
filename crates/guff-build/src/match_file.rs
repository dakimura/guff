//! Build-tag matching for source files.
//!
//! Port of `matchFile`, `shouldBuild`, `matchTag`, and `goodOSArchFile` from
//! `go/build/build.go`.

use std::collections::HashSet;

use guff::constraint::{self, Expr};

use crate::context::Context;

/// Error while evaluating build constraints in a source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchError {
    /// More than one `//go:build` line in the file header.
    MultipleGoBuild,
    /// Failed to parse a build constraint expression.
    Parse(String),
}

impl std::fmt::Display for MatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MatchError::MultipleGoBuild => f.write_str("multiple //go:build comments"),
            MatchError::Parse(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for MatchError {}

impl Context {
    /// Reports whether the file `name` with contents `content` should be built.
    ///
    /// Equivalent to the build-tag portions of `build.Context.matchFile`.
    pub fn match_file(&self, name: &str, content: &[u8]) -> Result<bool, MatchError> {
        if name.starts_with('_') || name.starts_with('.') {
            return Ok(false);
        }

        let ext = name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
        if ext != "go" {
            return Ok(false);
        }

        if !self.good_os_arch_file(name, &mut None) && !self.use_all_files {
            return Ok(false);
        }

        let should_build = self.should_build(content, &mut None)?;
        Ok(should_build || self.use_all_files)
    }

    /// Reports whether build constraints in `content` are satisfied.
    ///
    /// Equivalent to `build.Context.shouldBuild`.
    pub fn should_build(
        &self,
        content: &[u8],
        all_tags: &mut Option<HashSet<String>>,
    ) -> Result<bool, MatchError> {
        // `newImportReader` drops a byte order mark before anything looks.
        let header = parse_file_header(content.strip_prefix(BOM).unwrap_or(content))?;
        self.eval_header(header, all_tags)
    }

    /// The part of `shouldBuild` after `parseFileHeader`. A `//go:build` line
    /// that does not parse is an error, a `+build` line that does not parse is
    /// skipped.
    fn eval_header(
        &self,
        (header, go_build, _saw_binary_only): (&[u8], Option<&[u8]>, bool),
        all_tags: &mut Option<HashSet<String>>,
    ) -> Result<bool, MatchError> {
        if let Some(line) = go_build {
            let expr = constraint::parse(&String::from_utf8_lossy(line)).map_err(|e| MatchError::Parse(e.to_string()))?;
            return Ok(self.eval(&expr, all_tags));
        }
        let mut should_build = true;
        for line in String::from_utf8_lossy(header).lines().map(str::trim) {
            if !constraint::is_plus_build(line) {
                continue;
            }
            if let Ok(expr) = constraint::parse(line) {
                // Not short-circuited: `all_tags` gets the tags of every line.
                should_build &= self.eval(&expr, all_tags);
            }
        }
        Ok(should_build)
    }

    /// Reports whether `name` is one of the satisfied build tags.
    ///
    /// Equivalent to `build.Context.matchTag`.
    pub fn match_tag(&self, name: &str, all_tags: &mut Option<HashSet<String>>) -> bool {
        if let Some(tags) = all_tags {
            tags.insert(name.to_string());
        }

        if self.cgo_enabled && name == "cgo" {
            return true;
        }
        if name == self.goos || name == self.goarch || name == self.compiler {
            return true;
        }
        if self.goos == "android" && name == "linux" {
            return true;
        }
        if self.goos == "illumos" && name == "solaris" {
            return true;
        }
        if self.goos == "ios" && name == "darwin" {
            return true;
        }
        if name == "unix" && is_unix_os(&self.goos) {
            return true;
        }

        let tag = if name == "boringcrypto" {
            "goexperiment.boringcrypto"
        } else {
            name
        };

        self.build_tags.iter().any(|t| t == tag)
            || self.tool_tags.iter().any(|t| t == tag)
            || self.release_tags.iter().any(|t| t == tag)
    }

    /// Reports whether the file name's `_$GOOS` / `_$GOARCH` suffixes match.
    ///
    /// Equivalent to `build.Context.goodOSArchFile`.
    pub fn good_os_arch_file(&self, name: &str, all_tags: &mut Option<HashSet<String>>) -> bool {
        let stem = name.split('.').next().unwrap_or(name);

        // Ignore everything before the first `_` (see Go 1.4+ behavior).
        let Some(suffix) = stem.split_once('_').map(|(_, rest)| rest) else {
            return true;
        };

        let mut parts: Vec<&str> = suffix.split('_').collect();
        if parts.last() == Some(&"test") {
            parts.pop();
        }

        let n = parts.len();
        if n >= 2 && is_known_os(parts[n - 2]) && is_known_arch(parts[n - 1]) {
            if let Some(tags) = all_tags {
                tags.insert(parts[n - 2].to_string());
            }
            return self.match_tag(parts[n - 1], all_tags) && self.match_tag(parts[n - 2], all_tags);
        }
        if n >= 1 && (is_known_os(parts[n - 1]) || is_known_arch(parts[n - 1])) {
            return self.match_tag(parts[n - 1], all_tags);
        }
        true
    }

    /// [`Self::should_build`] for a file that is not Go, the way `cmd/go` reads
    /// one (`modindex`: `getFileInfo`, then `IndexPackage.Import`). A file whose
    /// header it cannot read has no constraint. A `//go:build` line that does
    /// not parse is an error of the package.
    pub(crate) fn should_build_other(&self, content: &[u8]) -> Result<bool, MatchError> {
        match leading_comments(content).map(parse_file_header) {
            Some(Ok(header)) => self.eval_header(header, &mut None),
            _ => Ok(true),
        }
    }

    fn eval(&self, expr: &Expr, all_tags: &mut Option<HashSet<String>>) -> bool {
        expr.eval(&mut |tag| self.match_tag(tag, all_tags))
    }
}

const BOM: &[u8] = b"\xef\xbb\xbf";

/// What `readComments` returns: the file up to its first byte that is neither
/// space nor comment, without a byte order mark. `None` for its errors: a NUL
/// on the way, a comment that does not end, a lone `/`.
fn leading_comments(content: &[u8]) -> Option<&[u8]> {
    let content = content.strip_prefix(BOM).unwrap_or(content);
    let mut at = 0;
    while let Some(c) = content.get(at) {
        let rest = &content[at..];
        at += match c {
            b' ' | b'\x0c' | b'\t' | b'\r' | b'\n' | b';' => 1,
            b'/' if rest.starts_with(b"//") => rest.iter().position(|b| *b == b'\n').map_or(rest.len(), |i| i + 1),
            b'/' if rest.starts_with(b"/*") => find_subslice(&rest[2..], b"*/")? + 4,
            b'/' | 0 => return None,
            _ => break,
        };
    }
    (!content[..at].contains(&0)).then_some(&content[..at])
}

/// Parses the leading comment run of a Go source file.
///
/// Equivalent to `build.parseFileHeader`.
fn parse_file_header(content: &[u8]) -> Result<(&[u8], Option<&[u8]>, bool), MatchError> {
    let mut end = 0usize;
    let mut p = content;
    let mut ended = false;
    let mut in_slash_star = false;
    let mut go_build: Option<&[u8]> = None;
    let mut saw_binary_only = false;

    while !p.is_empty() {
        let (line, rest) = match p.iter().position(|&b| b == b'\n') {
            Some(i) => (&p[..i], &p[i + 1..]),
            None => (p, &[] as &[u8]),
        };
        p = rest;

        let trimmed = trim_space(line);
        if trimmed.is_empty() && !ended {
            end = content.len() - p.len();
            continue;
        }
        if !trimmed.starts_with(b"//") {
            ended = true;
        }

        if !in_slash_star && is_go_build_comment(trimmed) {
            if go_build.is_some() {
                return Err(MatchError::MultipleGoBuild);
            }
            go_build = Some(trimmed);
        }
        if !in_slash_star && trimmed == b"//go:binary-only-package" {
            saw_binary_only = true;
        }

        // A line that ends with its comment, or is blank after one, goes on to
        // the next: `//go:build` may stand below a `/* license */`.
        let mut line = trimmed;
        while !line.is_empty() {
            if in_slash_star {
                if let Some(i) = find_subslice(line, b"*/") {
                    in_slash_star = false;
                    line = trim_space(&line[i + 2..]);
                    continue;
                }
                break;
            }
            if line.starts_with(b"//") {
                break;
            }
            if line.starts_with(b"/*") {
                in_slash_star = true;
                line = trim_space(&line[2..]);
                continue;
            }
            return Ok((&content[..end], go_build, saw_binary_only));
        }
    }

    Ok((&content[..end], go_build, saw_binary_only))
}

fn is_go_build_comment(line: &[u8]) -> bool {
    if !line.starts_with(b"//go:build") {
        return false;
    }
    let line = trim_space(line);
    let rest = &line[b"//go:build".len()..];
    rest.is_empty() || trim_space(rest).len() < rest.len()
}

/// `bytes.TrimSpace`: `\v`, `\f` and the spaces of Unicode too.
fn trim_space(mut bytes: &[u8]) -> &[u8] {
    while let Some(n) = space_len(bytes.len(), |n| &bytes[..n]) {
        bytes = &bytes[n..];
    }
    while let Some(n) = space_len(bytes.len(), |n| &bytes[bytes.len() - n..]) {
        bytes = &bytes[..bytes.len() - n];
    }
    bytes
}

/// The length of the character at one end of `len` bytes, when it is a space.
/// `end` gives that many bytes of that end. No space takes more than three.
fn space_len<'a>(len: usize, end: impl Fn(usize) -> &'a [u8]) -> Option<usize> {
    (1..=len.min(3)).find_map(|n| Some((n, std::str::from_utf8(end(n)).ok()?.chars().next()?)))
        .and_then(|(n, c)| c.is_whitespace().then_some(n))
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn is_known_os(name: &str) -> bool {
    matches!(
        name,
        "aix"
            | "android"
            | "darwin"
            | "dragonfly"
            | "freebsd"
            | "hurd"
            | "illumos"
            | "ios"
            | "js"
            | "linux"
            | "nacl"
            | "netbsd"
            | "openbsd"
            | "plan9"
            | "solaris"
            | "wasip1"
            | "windows"
            | "zos"
    )
}

fn is_known_arch(name: &str) -> bool {
    matches!(
        name,
        "386"
            | "amd64"
            | "amd64p32"
            | "arm"
            | "armbe"
            | "arm64"
            | "arm64be"
            | "loong64"
            | "mips"
            | "mipsle"
            | "mips64"
            | "mips64le"
            | "mips64p32"
            | "mips64p32le"
            | "ppc"
            | "ppc64"
            | "ppc64le"
            | "riscv"
            | "riscv64"
            | "s390"
            | "s390x"
            | "sparc"
            | "sparc64"
            | "wasm"
    )
}

fn is_unix_os(goos: &str) -> bool {
    matches!(
        goos,
        "aix"
            | "android"
            | "darwin"
            | "dragonfly"
            | "freebsd"
            | "hurd"
            | "illumos"
            | "ios"
            | "linux"
            | "netbsd"
            | "openbsd"
            | "solaris"
    )
}
