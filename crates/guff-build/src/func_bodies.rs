//! Top-level function declarations and the facts `cmd/compile` needs to say
//! `missing function body` about them.
//!
//! The compiler's unified-IR writer (`noder/writer.go funcExt`) rejects a
//! function without a body when the package is complete (`-complete`, set by
//! `cmd/go` when there are no non-Go files) unless a `//go:linkname` names it.
//! `go list -export` — which go/packages runs whenever golangci-lint's linters
//! need export data — compiles every listed package, so that error becomes the
//! package's `Error` and golangci-lint's one `typecheck` issue.
//!
//! This module only reads one file: which `func` declarations sit at the top
//! level, whether they have a body, the `//go:linkname` directives, whether the
//! file imports `"unsafe"`, and its top-level `var` names. Putting a package
//! together is `guff-golist`'s job.

use std::sync::Arc;

use guff::position::{File, FileSet};
use guff::scanner::{Scanner, SCAN_COMMENTS};
use guff::token::Token;

/// One top-level `func` declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuncDecl {
    pub name: String,
    /// Position the compiler reports: the token after `func` (the receiver's
    /// `(` for a method, otherwise the name). 1-based, byte column.
    pub line: usize,
    pub column: usize,
    pub has_body: bool,
    pub method: bool,
    /// The receiver's base type name (`T` of `(t *T[P])`), empty for a
    /// function. The compiler writes a type's methods with the type.
    pub recv_type: String,
    /// Declares type parameters (`func f[T any]()`), not a method of a
    /// generic type.
    pub generic: bool,
}

/// One `//go:linkname` or `//go:linknamestd` comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Linkname {
    /// `strings.Fields` of the comment text after `//`.
    pub fields: Vec<String>,
    /// Nothing but blanks before the `//` on its line. Otherwise the compiler
    /// says `misplaced compiler directive` instead of recording it.
    pub own_line: bool,
}

/// What [`scan`] found in one file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileFuncs {
    pub funcs: Vec<FuncDecl>,
    pub linknames: Vec<Linkname>,
    /// Names of top-level `var` specs (`//go:linkname` may name a variable).
    pub vars: Vec<String>,
    pub imports_unsafe: bool,
    /// A `//line` or `/*line` comment, which moves the compiler's positions.
    pub line_directive: bool,
}

impl FileFuncs {
    pub fn has_bodyless(&self) -> bool {
        self.funcs.iter().any(|f| !f.has_body)
    }
}

/// Cheap necessary condition for [`scan`] to find a body-less function.
///
/// Looks at lines that start with `func` (gofmt puts every top-level
/// declaration there) and passes the file when one of them does not end with
/// `{` or `}`: a body-less declaration, but also a signature that wraps or a
/// trailing comment, which the scan then settles. A body-less function that
/// does not start its line, or whose result type ends the line with `{`
/// (`func f() interface {`), is missed — and so reported by nobody, which is
/// where guff was before.
pub fn may_have_bodyless_func(src: &[u8]) -> bool {
    let mut rest = src;
    loop {
        if let Some(after) = rest.strip_prefix(b"func") {
            if matches!(after.first(), Some(b' ' | b'\t' | b'(')) {
                let end = after.iter().position(|&b| b == b'\n').unwrap_or(after.len());
                let line = after[..end].trim_ascii_end();
                if !matches!(line.last(), Some(b'{' | b'}')) {
                    return true;
                }
            }
        }
        match rest.iter().position(|&b| b == b'\n') {
            Some(i) => rest = &rest[i + 1..],
            None => return false,
        }
    }
}

/// The top-level declarations of one Go file, or `None` when the file does
/// not scan cleanly (the compiler would say something else first).
pub fn scan(src: &[u8]) -> Option<FileFuncs> {
    let fset = FileSet::new();
    let file = fset.add_file("x.go", -1, src.len() as i64);
    let errors = std::cell::Cell::new(0usize);
    let mut sc = Scanner::new();
    sc.init(
        Arc::clone(&file),
        src,
        Some(Box::new(|_, _| errors.set(errors.get() + 1))),
        SCAN_COMMENTS,
    );
    let mut st = State {
        sc,
        file,
        src,
        out: FileFuncs::default(),
    };
    st.run();
    let out = std::mem::take(&mut st.out);
    drop(st);
    (errors.get() == 0).then_some(out)
}

struct State<'a, 'eh> {
    sc: Scanner<'eh>,
    file: Arc<File>,
    src: &'a [u8],
    out: FileFuncs,
}

impl State<'_, '_> {
    /// The next non-comment token; comments are recorded on the way.
    fn next(&mut self) -> (guff::position::Pos, Token, String) {
        loop {
            let (pos, tok, lit) = self.sc.scan();
            if tok != Token::COMMENT {
                return (pos, tok, lit.into_owned());
            }
            self.comment(pos, &lit);
        }
    }

    fn comment(&mut self, pos: guff::position::Pos, text: &str) {
        if text.starts_with("//line ") || text.starts_with("/*line ") {
            self.out.line_directive = true;
            return;
        }
        let Some(body) = text.strip_prefix("//") else {
            return;
        };
        // `strings.HasPrefix(text, "go:linkname ")`; a tab or nothing after
        // the word is taken here too and makes a usage the caller refuses.
        if !matches!(
            body.split_whitespace().next(),
            Some("go:linkname" | "go:linknamestd")
        ) {
            return;
        }
        let off = self.file.offset(pos) as usize;
        let line_start = self.src[..off].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        let own_line = self.src[line_start..off].iter().all(|&b| b == b' ' || b == b'\t');
        self.out.linknames.push(Linkname {
            fields: body.split_whitespace().map(str::to_string).collect(),
            own_line,
        });
    }

    /// Skips to the token that closes the bracket just read, counting all
    /// three bracket kinds together (the file is assumed well formed).
    fn skip_balanced(&mut self) -> bool {
        let mut depth = 1usize;
        loop {
            match self.next().1 {
                Token::LPAREN | Token::LBRACK | Token::LBRACE => depth += 1,
                Token::RPAREN | Token::RBRACK | Token::RBRACE => {
                    depth -= 1;
                    if depth == 0 {
                        return true;
                    }
                }
                Token::EOF => return false,
                _ => {}
            }
        }
    }

    fn run(&mut self) {
        loop {
            let (_, tok, _) = self.next();
            match tok {
                Token::EOF => return,
                Token::LPAREN | Token::LBRACK | Token::LBRACE => {
                    if !self.skip_balanced() {
                        return;
                    }
                }
                Token::IMPORT => {
                    if !self.import_decl() {
                        return;
                    }
                }
                Token::VAR => {
                    if !self.var_decl() {
                        return;
                    }
                }
                Token::FUNC => {
                    if !self.func_decl() {
                        return;
                    }
                }
                _ => {}
            }
        }
    }

    fn import_decl(&mut self) -> bool {
        let is_unsafe = |lit: &str| lit == "\"unsafe\"" || lit == "`unsafe`";
        let (_, tok, lit) = self.next();
        match tok {
            Token::LPAREN => loop {
                let (_, tok, lit) = self.next();
                match tok {
                    Token::STRING if is_unsafe(&lit) => self.out.imports_unsafe = true,
                    Token::RPAREN => return true,
                    Token::EOF => return false,
                    _ => {}
                }
            },
            Token::STRING => self.out.imports_unsafe |= is_unsafe(&lit),
            _ => {
                // `import name "path"` / `import . "path"`
                let (_, tok, lit) = self.next();
                if tok == Token::STRING {
                    self.out.imports_unsafe |= is_unsafe(&lit);
                }
            }
        }
        true
    }

    /// Records the names of each spec: `var a, b T` or `var ( a T; b, c = … )`.
    fn var_decl(&mut self) -> bool {
        let (_, tok, lit) = self.next();
        match tok {
            Token::IDENT => self.var_names(lit),
            Token::LPAREN => loop {
                let (_, tok, lit) = self.next();
                match tok {
                    Token::RPAREN => return true,
                    Token::IDENT => {
                        if !self.var_names(lit) {
                            return false;
                        }
                    }
                    Token::SEMICOLON => {}
                    _ => return false,
                }
            },
            _ => false,
        }
    }

    /// From the first name of a spec to the end of the spec (`;` or the `)`
    /// of the group, which is left unread only when it closes the group).
    fn var_names(&mut self, first: String) -> bool {
        self.out.vars.push(first);
        loop {
            let (_, tok, lit) = self.next();
            match tok {
                Token::COMMA => {
                    let (_, tok, lit) = self.next();
                    if tok != Token::IDENT {
                        return false;
                    }
                    self.out.vars.push(lit);
                }
                _ => {
                    // Rest of the spec: type and/or values.
                    let mut tok = tok;
                    let _ = lit;
                    loop {
                        match tok {
                            Token::SEMICOLON => return true,
                            Token::EOF => return false,
                            Token::LPAREN | Token::LBRACK | Token::LBRACE => {
                                if !self.skip_balanced() {
                                    return false;
                                }
                            }
                            // `)` closing a `var ( … )` group without a `;`
                            // before it cannot happen: the scanner inserts one.
                            Token::RPAREN => return false,
                            _ => {}
                        }
                        tok = self.next().1;
                    }
                }
            }
        }
    }

    fn func_decl(&mut self) -> bool {
        let (pos, mut tok, mut lit) = self.next();
        let p = self.file.position_for(pos, false);
        let (line, column) = (p.line as usize, p.column as usize);
        let method = tok == Token::LPAREN;
        let mut recv_type = String::new();
        if method {
            // The base type is the identifier that `)` or `[` follows at
            // the receiver's own depth: `(t *T)`, `(T)`, `(t T[P])`.
            let mut last_ident = String::new();
            loop {
                let (_, t, l) = self.next();
                match t {
                    Token::IDENT => last_ident = l,
                    Token::LBRACK => {
                        recv_type = std::mem::take(&mut last_ident);
                        if !self.skip_balanced() {
                            return false;
                        }
                    }
                    Token::RPAREN => {
                        if recv_type.is_empty() {
                            recv_type = last_ident;
                        }
                        break;
                    }
                    Token::LPAREN | Token::LBRACE | Token::EOF => return false,
                    _ => {}
                }
            }
            (_, tok, lit) = self.next();
        }
        if tok != Token::IDENT {
            return false;
        }
        let name = lit;
        let mut generic = false;
        (_, tok, _) = self.next();
        if tok == Token::LBRACK {
            generic = true;
            if !self.skip_balanced() {
                return false;
            }
            (_, tok, _) = self.next();
        }
        if tok != Token::LPAREN || !self.skip_balanced() {
            return false;
        }
        // Result, then `{` for the body or `;` for none.
        let mut type_brace = false;
        let has_body = loop {
            let (_, tok, _) = self.next();
            match tok {
                Token::LBRACE if !type_brace => {
                    if !self.skip_balanced() {
                        return false;
                    }
                    break true;
                }
                Token::LPAREN | Token::LBRACK | Token::LBRACE => {
                    type_brace = false;
                    if !self.skip_balanced() {
                        return false;
                    }
                }
                Token::STRUCT | Token::INTERFACE => type_brace = true,
                Token::SEMICOLON | Token::EOF => break false,
                _ => {}
            }
        };
        self.out.funcs.push(FuncDecl {
            name,
            line,
            column,
            has_body,
            method,
            recv_type,
            generic,
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bodyless(src: &str) -> Vec<(String, usize, usize)> {
        scan(src.as_bytes())
            .unwrap()
            .funcs
            .into_iter()
            .filter(|f| !f.has_body)
            .map(|f| (f.name, f.line, f.column))
            .collect()
    }

    #[test]
    fn finds_declarations_without_a_body() {
        let src = "package a\n\nfunc f()\nfunc (T) m()\nfunc g() {}; func h()\nfunc i(\n\ta int,\n) (\n\tb int,\n)\n";
        assert_eq!(
            bodyless(src),
            vec![
                ("f".into(), 3, 6),
                ("m".into(), 4, 6),
                ("h".into(), 5, 19),
                ("i".into(), 6, 6),
            ]
        );
    }

    #[test]
    fn result_types_with_braces_are_not_bodies() {
        let src = "package a\n\nfunc f() interface {\n\tM()\n}\nfunc g() struct{ x int } { return struct{ x int }{} }\nfunc h() map[string]struct{}\nfunc i() func() { return nil }\nfunc j() func()\n";
        assert_eq!(
            bodyless(src),
            vec![("f".into(), 3, 6), ("h".into(), 7, 6), ("j".into(), 9, 6)]
        );
    }

    #[test]
    fn func_literals_and_types_inside_bodies_are_not_declarations() {
        let src = "package a\n\nvar v = func() {}\n\nfunc f() {\n\tg := func()\n\t_ = g\n}\n\ntype T interface{ m() }\n";
        let got = scan(src.as_bytes()).unwrap();
        assert_eq!(got.funcs.len(), 1);
        assert!(got.funcs[0].has_body);
        assert_eq!(got.vars, vec!["v".to_string()]);
    }

    #[test]
    fn generic_and_methods() {
        let got = scan(b"package a\n\nfunc f[T any]()\nfunc (T[P]) m()\nfunc (t *U) n()\nfunc (V) o()\n").unwrap();
        assert!(got.funcs[0].generic && !got.funcs[0].method);
        assert!(!got.funcs[1].generic && got.funcs[1].method);
        let recv: Vec<&str> = got.funcs.iter().map(|f| f.recv_type.as_str()).collect();
        assert_eq!(recv, vec!["", "T", "U", "V"]);
    }

    #[test]
    fn linknames_imports_and_vars() {
        let src = "package a\n\nimport (\n\t\"os\"\n\t_ \"unsafe\"\n)\n\nvar (\n\tx, y int\n\tz = []int{1}\n)\n\n//go:linkname f runtime.f\nfunc f()\nfunc g() //go:linkname g\n/*line x.go:1*/\n";
        let got = scan(src.as_bytes()).unwrap();
        assert!(got.imports_unsafe);
        assert_eq!(got.vars, vec!["x", "y", "z"]);
        assert_eq!(
            got.linknames,
            vec![
                Linkname {
                    fields: vec!["go:linkname".into(), "f".into(), "runtime.f".into()],
                    own_line: true
                },
                Linkname {
                    fields: vec!["go:linkname".into(), "g".into()],
                    own_line: false
                },
            ]
        );
        assert!(got.line_directive);
        let plain = scan(b"package a\n\nimport \"unsafe\"\nimport u \"unsafe\"\n").unwrap();
        assert!(plain.imports_unsafe && !plain.line_directive);
        assert!(!scan(b"package a\n\nimport \"os\"\n").unwrap().imports_unsafe);
    }

    #[test]
    fn crlf_and_comments_in_signatures() {
        assert_eq!(bodyless("package a\r\n\r\nfunc f() // x\r\n"), vec![("f".into(), 3, 6)]);
        assert_eq!(bodyless("package a\n\nfunc f() /* { */\n"), vec![("f".into(), 3, 6)]);
    }

    #[test]
    fn a_lexical_error_gives_up() {
        assert_eq!(scan(b"package a\n\nfunc f() { x := '' }\n"), None);
    }

    #[test]
    fn prefilter() {
        assert!(!may_have_bodyless_func(b"package a\n\nfunc f() {\n}\nfunc g() int { return 1 }\n"));
        assert!(may_have_bodyless_func(b"package a\n\nfunc f()\n"));
        assert!(may_have_bodyless_func(b"package a\n\nfunc f() int64 \r\n"));
        assert!(may_have_bodyless_func(b"func f(\n\ta int,\n) {\n}\n"));
        assert!(may_have_bodyless_func(b"package a\nfunc (T) m()"));
        // Not at the start of a line, or not the keyword.
        assert!(!may_have_bodyless_func(b"package a\n\tfunc f()\nfunctional()\n"));
    }
}
