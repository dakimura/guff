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
    /// Names of top-level `type` specs, and which of them are aliases
    /// (`type A = T`: a method on `A` is written with `T`).
    pub types: Vec<String>,
    pub aliases: Vec<String>,
    /// How often each identifier occurs in the file, declarations included.
    /// An object named somewhere else is written by whatever names it first,
    /// which moves its errors in the compiler's visit order.
    pub idents: std::collections::HashMap<String, u32>,
    pub imports_unsafe: bool,
    /// A `//line` or `/*line` comment, which moves the compiler's positions.
    pub line_directive: bool,
    /// A `//go:` comment after code on its line: `misplaced compiler
    /// directive`, which the compiler reports instead.
    pub misplaced_directive: bool,
}

impl FileFuncs {
    pub fn has_bodyless(&self) -> bool {
        self.funcs.iter().any(|f| !f.has_body)
    }
}

/// Cheap necessary condition for [`scan`] to find a body-less function.
///
/// Looks at lines that start with `func` (gofmt puts every top-level
/// declaration there). A trailing `//` comment is cut, and a line that ends
/// in `(` or `,` — a wrapped signature — is followed to the line that
/// doesn't. The file passes when such a signature does not end with `{` or
/// `}`: a body-less declaration, or something the scan then settles. A
/// body-less function that does not start its line, or whose result type
/// ends a line with `{` (`func f() interface {`), is missed — and so
/// reported by nobody, which is where guff was before.
pub fn may_have_bodyless_func(src: &[u8]) -> bool {
    fn code(line: &[u8]) -> &[u8] {
        let end = line.windows(2).position(|w| w == b"//").unwrap_or(line.len());
        line[..end].trim_ascii_end()
    }
    let mut lines = src.split(|&b| b == b'\n');
    while let Some(line) = lines.next() {
        let Some(after) = line.strip_prefix(b"func") else {
            continue;
        };
        if !matches!(after.first(), Some(b' ' | b'\t' | b'(')) {
            continue;
        }
        let mut last = code(line);
        while matches!(last.last(), Some(b'(' | b',')) {
            match lines.next() {
                Some(next) => last = code(next),
                None => return true,
            }
        }
        if !matches!(last.last(), Some(b'{' | b'}')) {
            return true;
        }
    }
    false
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
        prev: Token::ILLEGAL,
    };
    let ok = st.run();
    let out = std::mem::take(&mut st.out);
    drop(st);
    (ok && errors.get() == 0).then_some(out)
}

/// How a spec ended.
#[derive(PartialEq, Eq)]
enum SpecEnd {
    /// `;` (written, or inserted at a newline or EOF).
    Semi,
    /// The `)` of the enclosing group, on the same line as the spec.
    Close,
    Fail,
}

struct State<'a, 'eh> {
    sc: Scanner<'eh>,
    file: Arc<File>,
    src: &'a [u8],
    out: FileFuncs,
    prev: Token,
}

impl State<'_, '_> {
    /// The next non-comment token; comments are recorded on the way.
    fn next(&mut self) -> (guff::position::Pos, Token, String) {
        loop {
            let (pos, tok, lit) = self.sc.scan();
            // `x.T` names a field, a method or another package's `T`.
            if tok == Token::IDENT && self.prev != Token::PERIOD {
                *self.out.idents.entry(lit.to_string()).or_insert(0) += 1;
            }
            if tok != Token::COMMENT {
                self.prev = tok;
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
        // The parser hands `//go:…` comments to the noder's pragma handler.
        let Some(body) = text.strip_prefix("//").filter(|b| b.starts_with("go:")) else {
            return;
        };
        let off = self.file.offset(pos) as usize;
        let line_start = self.src[..off].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        let own_line = self.src[line_start..off].iter().all(|&b| b == b' ' || b == b'\t');
        if !own_line {
            self.out.misplaced_directive = true;
        }
        // `strings.HasPrefix(text, "go:linkname ")`; a tab or nothing after
        // the word is taken here too and makes a usage the caller refuses.
        if !body.starts_with("go:linkname") {
            return;
        }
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

    /// Walks the top-level declarations; `false` when one does not have the
    /// shape this scanner expects.
    fn run(&mut self) -> bool {
        loop {
            let (_, tok, _) = self.next();
            let ok = match tok {
                Token::EOF => return true,
                Token::LPAREN | Token::LBRACK | Token::LBRACE => self.skip_balanced(),
                Token::IMPORT => self.import_decl(),
                Token::VAR => self.var_decl(),
                Token::TYPE => self.type_decl(),
                Token::FUNC => self.func_decl(),
                _ => true,
            };
            if !ok {
                return false;
            }
        }
    }

    /// Reads to the end of the current spec: `;`, or the `)` that closes its
    /// group on the same line.
    fn skip_spec(&mut self, mut tok: Token) -> SpecEnd {
        loop {
            match tok {
                Token::SEMICOLON => return SpecEnd::Semi,
                Token::RPAREN => return SpecEnd::Close,
                Token::EOF => return SpecEnd::Fail,
                Token::LPAREN | Token::LBRACK | Token::LBRACE => {
                    if !self.skip_balanced() {
                        return SpecEnd::Fail;
                    }
                }
                _ => {}
            }
            tok = self.next().1;
        }
    }

    /// `type T …`, `type A = T` or a group of those.
    fn type_decl(&mut self) -> bool {
        let (_, tok, lit) = self.next();
        match tok {
            Token::IDENT => self.type_spec(lit) == SpecEnd::Semi,
            Token::LPAREN => loop {
                let (_, tok, lit) = self.next();
                match tok {
                    Token::RPAREN => return true,
                    Token::SEMICOLON => {}
                    Token::IDENT => match self.type_spec(lit) {
                        SpecEnd::Semi => {}
                        SpecEnd::Close => return true,
                        SpecEnd::Fail => return false,
                    },
                    _ => return false,
                }
            },
            _ => false,
        }
    }

    fn type_spec(&mut self, name: String) -> SpecEnd {
        let (_, mut tok, _) = self.next();
        // Type parameters, or an array type: skipped alike.
        if tok == Token::LBRACK {
            if !self.skip_balanced() {
                return SpecEnd::Fail;
            }
            tok = self.next().1;
        }
        if tok == Token::ASSIGN {
            self.out.aliases.push(name.clone());
            tok = self.next().1;
        }
        self.out.types.push(name);
        self.skip_spec(tok)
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
            Token::IDENT => self.var_spec(lit) == SpecEnd::Semi,
            Token::LPAREN => loop {
                let (_, tok, lit) = self.next();
                match tok {
                    Token::RPAREN => return true,
                    Token::SEMICOLON => {}
                    Token::IDENT => match self.var_spec(lit) {
                        SpecEnd::Semi => {}
                        SpecEnd::Close => return true,
                        SpecEnd::Fail => return false,
                    },
                    _ => return false,
                }
            },
            _ => false,
        }
    }

    fn var_spec(&mut self, first: String) -> SpecEnd {
        self.out.vars.push(first);
        loop {
            let (_, tok, _) = self.next();
            if tok != Token::COMMA {
                return self.skip_spec(tok);
            }
            let (_, tok, lit) = self.next();
            if tok != Token::IDENT {
                return SpecEnd::Fail;
            }
            self.out.vars.push(lit);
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
    fn type_and_var_declarations_do_not_derail_the_walk() {
        let src = "package a\n\ntype F func(int)\ntype (\n\tG func() error\n\tA = F\n\tS struct{ f func() }\n)\ntype P[T any] func(T)\nvar (x int)\nvar y, z = func() {}, 1\n\nfunc f()\n";
        let got = scan(src.as_bytes()).unwrap();
        assert_eq!(got.types, vec!["F", "G", "A", "S", "P"]);
        assert_eq!(got.aliases, vec!["A"]);
        assert_eq!(got.vars, vec!["x", "y", "z"]);
        assert_eq!(bodyless(src), vec![("f".into(), 13, 6)]);
        assert_eq!(got.idents["F"], 2);
        let got = scan(b"package a\n\nfunc f(t *testing.T) { _ = x.T }\n").unwrap();
        assert!(!got.idents.contains_key("T"));
    }

    #[test]
    fn a_declaration_it_cannot_read_gives_up() {
        assert_eq!(scan(b"package a\n\nfunc (T) ()\n"), None);
        assert_eq!(scan(b"package a\n\nvar (\n\t1\n)\n"), None);
    }

    #[test]
    fn directives_after_code_and_lookalikes() {
        let got = scan(b"package a\n\nfunc f() {} //go:noinline\n// go:linkname f\n").unwrap();
        assert!(got.misplaced_directive);
        assert!(got.linknames.is_empty());
        let got = scan(b"package a\n\n\t//go:linkname f\n/* //go:linkname g */\n").unwrap();
        assert!(!got.misplaced_directive);
        assert_eq!(got.linknames.len(), 1);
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
        assert!(!may_have_bodyless_func(b"func f(\n\ta int, // x\n\tb int,\n) (\n\tc int,\n) {\n}\n"));
        assert!(!may_have_bodyless_func(b"func f() { // x\n}\n"));
        assert!(may_have_bodyless_func(b"func f(\n\ta int,\n)\n"));
        assert!(may_have_bodyless_func(b"func f() // x {\n"));
        assert!(may_have_bodyless_func(b"func f(\n"));
        assert!(may_have_bodyless_func(b"package a\nfunc (T) m()"));
        // Not at the start of a line, or not the keyword.
        assert!(!may_have_bodyless_func(b"package a\n\tfunc f()\nfunctional()\n"));
    }
}
