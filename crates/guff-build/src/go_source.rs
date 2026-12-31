//! Lightweight parsing of Go source file headers for `go/build`.

/// Information extracted from the header of a `.go` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoFileInfo {
    pub package_name: String,
    pub imports_c: bool,
    /// Import paths in declaration order (including `"C"` when present).
    pub imports: Vec<String>,
    /// `//go:debug…` line comments above the `package` clause, in file order.
    pub debug_directives: Vec<DebugDirective>,
}

/// A `//go:debug…` comment from a file header: the subset of `build.Directive`
/// (`readGoInfo` collects every `//go:` comment that ends before `package`)
/// that `cmd/go`'s `checkDirectives` looks at — it skips the rest with
/// `strings.HasPrefix(d.Text, "//go:debug")`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DebugDirective {
    /// The comment text, `//` included, with carriage returns removed as
    /// go/scanner removes them from a `//` comment.
    pub text: String,
    /// 1-based line of the `//`.
    pub line: usize,
    /// 1-based byte column of the `//` (`token.Position.Column`).
    pub column: usize,
}

/// Parses `package` name, import paths, and whether the file imports `"C"`.
///
/// Port of the package/import scan in `build.readGoInfo` (simplified).
pub fn parse_go_file_info(content: &[u8]) -> Result<GoFileInfo, String> {
    let data = skip_space_and_comments(strip_bom(content));
    let debug_directives = debug_directives(content);

    let (word, rest) = parse_word(data).ok_or_else(|| "expected package clause".to_string())?;
    if word != b"package" {
        return Err("expected package clause".to_string());
    }

    let data = skip_space_and_comments(rest);
    let (pkg_bytes, mut data) = parse_word(data).ok_or_else(|| "expected package name".to_string())?;
    let package_name = std::str::from_utf8(pkg_bytes)
        .map_err(|_| "invalid package name".to_string())?
        .to_string();

    if package_name == "documentation" {
        return Ok(GoFileInfo {
            package_name,
            imports_c: false,
            imports: Vec::new(),
            debug_directives,
        });
    }

    let mut imports_c = false;
    let mut imports = Vec::new();
    loop {
        data = skip_space_and_comments(data);
        if data.is_empty() {
            break;
        }
        let (word, rest) = match parse_word(data) {
            Some(p) => p,
            None => break,
        };
        if word != b"import" {
            break;
        }
        data = skip_space_and_comments(rest);
        if data.first() == Some(&b'(') {
            data = &data[1..];
            loop {
                data = skip_space_and_comments(data);
                if data.first() == Some(&b')') {
                    data = &data[1..];
                    break;
                }
                if data.is_empty() {
                    break;
                }
                if let Some(path) = parse_import_path_spec(data) {
                    if path == "C" {
                        imports_c = true;
                    }
                    imports.push(path.to_string());
                }
                let rest = skip_import_spec(data);
                // A spec shape we cannot parse leaves `data` untouched; without
                // this guard the loop spins forever on it. go/build stops the
                // import scan at a syntax error, so stop here too.
                if rest.len() == data.len() {
                    break;
                }
                data = rest;
            }
        } else if let Some(path) = parse_import_path_spec(data) {
            if path == "C" {
                imports_c = true;
            }
            imports.push(path.to_string());
            data = skip_import_spec(data);
        } else {
            break;
        }
    }

    Ok(GoFileInfo {
        package_name,
        imports_c,
        imports,
        debug_directives,
    })
}

/// [`GoFileInfo::debug_directives`] of a file.
pub fn debug_directives(content: &[u8]) -> Vec<DebugDirective> {
    // Everything before `package` is space and comments; the directives are
    // among them. Most headers hold none, so look before scanning.
    let header = content.len() - skip_space_and_comments(strip_bom(content)).len();
    if find_subslice(&content[..header], b"//go:debug").is_some() {
        scan_debug_directives(content, header)
    } else {
        Vec::new()
    }
}

/// The `//go:debug…` line comments in `content[..end]`, which holds only
/// space and comments (the part of the file before `package`).
///
/// `readGoInfo` keeps a comment group when `group.Pos() < info.parsed.Package`,
/// i.e. every comment that starts before the clause, which is all of them here.
/// `/* … */` comments are skipped whole, so a `//go:debug` inside one is text.
fn scan_debug_directives(content: &[u8], end: usize) -> Vec<DebugDirective> {
    let mut out = Vec::new();
    let mut i = if content.starts_with(&[0xef, 0xbb, 0xbf]) { 3 } else { 0 };
    let mut line = 1;
    let mut line_start = 0;
    while i < end {
        match content[i] {
            b'\n' => {
                line += 1;
                i += 1;
                line_start = i;
            }
            b'/' if content.get(i + 1) == Some(&b'/') => {
                let stop = content[i..end]
                    .iter()
                    .position(|&b| b == b'\n')
                    .map_or(end, |n| i + n);
                let raw = &content[i..stop];
                if raw.starts_with(b"//go:debug") {
                    let text: Vec<u8> = raw.iter().copied().filter(|&b| b != b'\r').collect();
                    out.push(DebugDirective {
                        text: String::from_utf8_lossy(&text).into_owned(),
                        line,
                        column: i - line_start + 1,
                    });
                }
                i = stop;
            }
            b'/' if content.get(i + 1) == Some(&b'*') => {
                let close = find_subslice(&content[i + 2..end], b"*/").map_or(end, |n| i + 2 + n + 2);
                for &b in &content[i..close] {
                    if b == b'\n' {
                        line += 1;
                    }
                }
                if let Some(nl) = content[i..close].iter().rposition(|&b| b == b'\n') {
                    line_start = i + nl + 1;
                }
                i = close;
            }
            _ => i += 1,
        }
    }
    out
}

/// Whether `go/build` reads the package clause and imports of `content`
/// without an error, which would be the package's in `go list`.
///
/// `false` means "maybe not". [`parse_go_file_info`] is lenient, taking what it
/// understands from a file cut short by a conflict marker, say; here anything
/// out of the ordinary is refused, so that `go list` gets to judge it.
pub fn header_is_plain(content: &[u8]) -> bool {
    rest_after_plain_header(content).is_some()
}

/// What follows the imports of a [plain](header_is_plain) header, and the space
/// and comments after them.
pub(crate) fn rest_after_plain_header(content: &[u8]) -> Option<&[u8]> {
    let body = strip_bom(content);
    let mut s = HeaderScan { data: body };
    s.scan()?;
    let header = &body[..body.len() - s.data.len()];
    let clean = !header.contains(&0)
        && (header.is_ascii()
            || std::str::from_utf8(header).is_ok_and(|text| !text.contains('\u{feff}')));
    clean.then_some(s.data)
}

struct HeaderScan<'a> {
    data: &'a [u8],
}

/// What a run of space and comments separates its neighbours by.
struct Gap {
    newline: bool,
    semicolons: usize,
    /// `newline` was set when the first semicolon came: the scanner has
    /// inserted one there already.
    late_semicolon: bool,
    eof: bool,
}

impl Gap {
    /// Exactly one semicolon, written or inserted.
    fn ends_clause(&self) -> bool {
        match self.semicolons {
            0 => self.newline || self.eof,
            1 => !self.late_semicolon,
            _ => false,
        }
    }
}

impl<'a> HeaderScan<'a> {
    /// `None` at the first thing `go/parser` may object to. Stops after the
    /// imports.
    fn scan(&mut self) -> Option<()> {
        self.space()?;
        if self.word()? != b"package" {
            return None;
        }
        self.space()?;
        if !is_plain_name(self.word()?) || !self.gap()?.ends_clause() {
            return None;
        }
        while parse_word(self.data).is_some_and(|(word, _)| word == b"import") {
            self.word()?;
            self.space()?;
            if self.data.first() == Some(&b'(') {
                self.data = &self.data[1..];
                self.space()?;
                while self.data.first() != Some(&b')') {
                    self.import_spec()?;
                    let gap = self.gap()?;
                    let last = self.data.first() == Some(&b')') && gap.semicolons == 0;
                    if !last && !gap.ends_clause() {
                        return None;
                    }
                }
                self.data = &self.data[1..];
            } else {
                self.import_spec()?;
            }
            if !self.gap()?.ends_clause() {
                return None;
            }
        }
        // `go/build` reads one byte on. A form feed is space to it, and an
        // illegal character to `go/parser`.
        (!matches!(self.data.first(), Some(b'\0' | b'\x0c'))).then_some(())
    }

    fn import_spec(&mut self) -> Option<()> {
        if self.data.first() == Some(&b'.') {
            self.data = &self.data[1..];
            self.space()?;
        } else if !is_quote(self.data.first()) {
            let name = self.word()?;
            let gap = self.gap()?;
            if !(name == b"_" || is_plain_name(name)) || gap.newline || gap.semicolons > 0 {
                return None;
            }
        }
        let (path, len) = read_quoted(self.data)?;
        self.data = &self.data[len..];
        // `isValidImport`; the backslash also stands for the escapes, which are not
        // decoded here.
        let illegal = |c: char| {
            c.is_control() || c.is_whitespace() || "!\"#$%&'()*,:;<=>?[\\]^{|}`\u{fffd}".contains(c)
        };
        (!path.is_empty() && !path.contains(illegal)).then_some(())
    }

    fn word(&mut self) -> Option<&'a [u8]> {
        let (word, rest) = parse_word(self.data)?;
        self.data = rest;
        Some(word)
    }

    /// Space and comments where a semicolon is out of place.
    fn space(&mut self) -> Option<()> {
        (self.gap()?.semicolons == 0).then_some(())
    }

    /// `None` for a comment without an end.
    fn gap(&mut self) -> Option<Gap> {
        let mut gap = Gap { newline: false, semicolons: 0, late_semicolon: false, eof: false };
        loop {
            match self.data {
                [] => {
                    gap.eof = true;
                    return Some(gap);
                }
                [b' ' | b'\t' | b'\r', rest @ ..] => self.data = rest,
                [b'\n', rest @ ..] => {
                    gap.newline = true;
                    self.data = rest;
                }
                [b';', rest @ ..] => {
                    gap.late_semicolon |= gap.semicolons == 0 && gap.newline;
                    gap.semicolons += 1;
                    self.data = rest;
                }
                [b'/', b'/', rest @ ..] => {
                    let end = rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
                    self.data = &rest[end..];
                }
                [b'/', b'*', rest @ ..] => {
                    let end = find_subslice(rest, b"*/")?;
                    gap.newline |= rest[..end].contains(&b'\n');
                    self.data = &rest[end + 2..];
                }
                _ => return Some(gap),
            }
        }
    }
}

/// An identifier that can name a package: no keyword, and not `_`.
fn is_plain_name(word: &[u8]) -> bool {
    const KEYWORDS: [&str; 25] = [
        "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough",
        "for", "func", "go", "goto", "if", "import", "interface", "map", "package", "range",
        "return", "select", "struct", "switch", "type", "var",
    ];
    std::str::from_utf8(word).is_ok_and(|w| {
        w != "_"
            && !KEYWORDS.contains(&w)
            && w.starts_with(|c: char| c == '_' || c.is_alphabetic())
            && w.chars().all(|c| c == '_' || c.is_alphanumeric())
    })
}

/// Length of the part of `content` before the `package` clause: the BOM,
/// space and comments, which hold the build constraints and the `//go:debug`
/// directives `readGoInfo` collects.
pub fn leading_comments_len(content: &[u8]) -> usize {
    content.len() - skip_space_and_comments(strip_bom(content)).len()
}

fn strip_bom(content: &[u8]) -> &[u8] {
    if content.starts_with(&[0xef, 0xbb, 0xbf]) {
        &content[3..]
    } else {
        content
    }
}

fn skip_space_and_comments(mut data: &[u8]) -> &[u8] {
    loop {
        while let Some(&b) = data.first() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b';') {
                data = &data[1..];
            } else {
                break;
            }
        }
        if data.starts_with(b"//") {
            if let Some(i) = data.iter().position(|&b| b == b'\n') {
                data = &data[i + 1..];
                continue;
            }
            return &[];
        }
        if data.starts_with(b"/*") {
            if let Some(i) = find_subslice(&data[2..], b"*/") {
                data = &data[2 + i + 2..];
                continue;
            }
            return &[];
        }
        break;
    }
    data
}

fn parse_word(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let data = skip_space_and_comments(data);
    if data.is_empty() {
        return None;
    }
    let mut end = 0;
    while end < data.len() {
        let b = data[end];
        if b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80 {
            end += 1;
        } else {
            break;
        }
    }
    if end == 0 {
        return None;
    }
    Some((&data[..end], &data[end..]))
}

/// True for the two quote bytes that can open an import path.
fn is_quote(b: Option<&u8>) -> bool {
    matches!(b, Some(&b'"') | Some(&b'`'))
}

/// Reads a quoted import path at the start of `data`, returning the path and
/// the number of bytes it occupies (quotes included).
///
/// `importReader.readString` (go/build) accepts an interpreted string (`"p"`)
/// *and* a raw string literal (`` `p` ``); asm2asm-generated files write the
/// backquoted form.
fn read_quoted(data: &[u8]) -> Option<(&str, usize)> {
    let quote = *data.first()?;
    if quote != b'"' && quote != b'`' {
        return None;
    }
    let rest = &data[1..];
    let end = rest.iter().position(|&b| b == quote)?;
    Some((std::str::from_utf8(&rest[..end]).ok()?, end + 2))
}

fn parse_import_path(data: &[u8]) -> Option<&str> {
    let data = skip_space_and_comments(data);
    read_quoted(data).map(|(path, _)| path)
}

/// Parses an import spec path, allowing an optional identifier alias before the string.
fn parse_import_path_spec(data: &[u8]) -> Option<&str> {
    let data = skip_space_and_comments(data);
    if is_quote(data.first()) {
        return parse_import_path(data);
    }
    // Optional name / `.` / `_` before the path string.
    let rest = if data.first() == Some(&b'.') {
        &data[1..]
    } else if let Some((_, rest)) = parse_word(data) {
        rest
    } else {
        return None;
    };
    parse_import_path(rest)
}

fn skip_import_spec(mut data: &[u8]) -> &[u8] {
    data = skip_space_and_comments(data);
    // Do not treat identifiers that merely *start with* `import` (e.g. `importCmd`)
    // as the `import` keyword — that failed to advance and spun forever while
    // `parse_go_file_info` pushed the same path on every iteration (cli
    // `pkg/cmd/alias` OOM).
    if is_quote(data.first()) {
        return match read_quoted(data) {
            Some((_, len)) => &data[len..],
            None => &[],
        };
    }
    // Skip optional name / `.` / `_` before path.
    let after_name = if data.first() == Some(&b'.') {
        &data[1..]
    } else if let Some((_, rest)) = parse_word(data) {
        rest
    } else {
        return data;
    };
    let rest = skip_space_and_comments(after_name);
    if is_quote(rest.first()) {
        return match read_quoted(rest) {
            Some((_, len)) => &rest[len..],
            None => &[],
        };
    }
    data
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}
