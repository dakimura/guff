//! Port of [`github.com/MirrexOne/unqueryvet`](https://github.com/MirrexOne/unqueryvet)
//! v1.5.4 (golangci-lint wrapper in `pkg/golinters/unqueryvet`).
//!
//! Detects `SELECT *` in SQL string literals (assignments, const/var decls, call
//! arguments), in the format of `fmt.Sprintf` and the like, and in what the
//! literals of a `+` chain join to; and what SQL builders make a `SELECT *` of
//! ([`crate::unqueryvet_builders`]). Default `allowed-patterns` skip `COUNT(*)` /
//! system catalogs.
//!
//! The name behind a constant is found as go/parser finds it (`ident.Obj`), with
//! no types: upstream runs in the syntax load mode. The builders are the one
//! thing that needs them, and upstream reports those only when another enabled
//! linter has the package type-checked; guff-lint turns them off otherwise.
//!
//! DEFERRED: the detectors golangci-lint has off by default: N+1, SQL injection,
//! tx-leak.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use guff::ast::{BinaryExpr, CallExpr, Expr, File, GenDecl, Ident, Spec, ValueSpec};
use guff::parser_resolver::resolved_copy;
use guff::scope::{ObjDecl, ObjKind};
use guff::token::Token;
use guff::walk::{preorder, NodeRef};
use guff_analysis::passes::inspect;
use guff_analysis::regex_cache::cached_go_regex;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use regex::Regex;

use crate::options::UnqueryvetOptions;
use crate::unqueryvet_builders;

const MESSAGE: &str = "avoid SELECT * - explicitly specify needed columns for better performance, maintainability and stability";
const CONCAT_MESSAGE: &str =
    "avoid SELECT * in concatenated query - explicitly specify needed columns";
const FORMAT_MESSAGE: &str =
    "avoid SELECT * in format string - explicitly specify needed columns";

/// Upstream `formatFunctions`: the call as it is spelled, and which argument is
/// the format.
fn format_argument(name: &str) -> Option<usize> {
    Some(match name {
        "fmt.Sprintf" | "fmt.Printf" | "fmt.Errorf" | "Sprintf" | "Printf" | "Errorf" => 0,
        "fmt.Fprintf" | "fmt.Fscanf" | "fmt.Sscanf" => 1,
        "log.Printf" | "log.Fatalf" | "log.Panicf" => 0,
        "log.Logf" => 1,
        "Logger.Printf" | "Logger.Fatalf" | "Logger.Panicf" => 0,
        "testing.T.Logf" | "testing.T.Errorf" | "testing.T.Fatalf" | "testing.T.Skipf"
        | "testing.B.Logf" | "testing.B.Errorf" | "testing.B.Fatalf" | "T.Logf" | "T.Errorf"
        | "T.Fatalf" | "B.Logf" | "B.Errorf" | "B.Fatalf" => 0,
        "errors.Errorf" => 0,
        "errors.Wrapf" | "errors.WithMessagef" => 1,
        "logrus.Infof" | "logrus.Warnf" | "logrus.Errorf" | "logrus.Debugf" | "logrus.Fatalf"
        | "logrus.Panicf" | "logrus.Tracef" | "logrus.Printf" | "Entry.Infof" | "Entry.Warnf"
        | "Entry.Errorf" | "Entry.Debugf" => 0,
        "zap.S.Infof" | "zap.S.Warnf" | "zap.S.Errorf" | "zap.S.Debugf" | "zap.S.Fatalf"
        | "zap.S.Panicf" | "SugaredLogger.Infof" | "SugaredLogger.Warnf"
        | "SugaredLogger.Errorf" | "SugaredLogger.Debugf" => 0,
        _ => return None,
    })
}

const DEFAULT_ALLOWED_PATTERNS: &[&str] = &[
    r"(?i)COUNT\(\s*\*\s*\)",
    r"(?i)MAX\(\s*\*\s*\)",
    r"(?i)MIN\(\s*\*\s*\)",
    r"(?i)SELECT \* FROM information_schema\..*",
    r"(?i)SELECT \* FROM pg_catalog\..*",
    r"(?i)SELECT \* FROM sys\..*",
];

fn aliased_wildcard_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        cached_go_regex(r"(?i)SELECT\s+(?:[A-Za-z_][A-Za-z0-9_]*\s*\.\s*\*\s*,?\s*)+")
            .expect("aliased wildcard")
    })
}

fn subquery_select_star_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| cached_go_regex(r"(?i)\(\s*SELECT\s+\*").expect("subquery select star"))
}

/// Go's `\s`.
fn is_go_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0c' | '\r' | ' ')
}

/// `unicode.ToUpper` as far as it can matter here: a letter whose upper case is
/// more than one (`ß`) stays, where `char::to_uppercase` makes ASCII of it.
pub(crate) fn to_upper(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

/// The value of a literal, `raw` being it with its quotes.
fn literal_text(raw: &str) -> String {
    let inner = &raw[1..raw.len() - 1];
    if raw.starts_with('"') && raw.contains('\\') {
        // What does not unquote (upstream also puts quotes around text it
        // joined) is read as it is written.
        if let Some(value) = crate::tagalign::go_unquote_bytes(raw.as_bytes()) {
            return crate::gosec::bytes_to_text(value);
        }
    }
    inner.to_string()
}

/// Upstream `normalizeSQLQuery`: strip quotes, drop `--` comments, collapse
/// whitespace, uppercase.
fn normalize_sql_query(raw: &str) -> String {
    let query = literal_text(raw);
    let mut parts: Vec<&str> = Vec::new();
    for line in query.split('\n') {
        let line = line.find("--").map_or(line, |idx| &line[..idx]).trim();
        if !line.is_empty() {
            parts.push(line);
        }
    }

    let mut out = String::with_capacity(query.len());
    let mut in_space = false;
    for c in parts.join(" ").chars() {
        let space = is_go_space(c);
        if !space {
            out.push(to_upper(c));
        } else if !in_space {
            out.push(' ');
        }
        in_space = space;
    }
    out.trim().to_string()
}

/// The value of the escape `text` starts with, a backslash, and its length.
/// `None` for what is none in a string literal.
fn escape_at(text: &[u8]) -> Option<(u32, usize)> {
    let digits = |from: usize, n: usize, radix: u32| {
        let value = text.get(from..from + n)?.iter().try_fold(0u32, |v, &d| {
            Some(v.wrapping_mul(radix).wrapping_add((d as char).to_digit(radix)?))
        })?;
        Some((value, from + n))
    };
    let simple = |c: u8| Some((u32::from(c), 2));
    match text.get(1)? {
        b'x' => digits(2, 2, 16),
        b'u' => digits(2, 4, 16),
        b'U' => digits(2, 8, 16),
        b'0'..=b'7' => digits(1, 3, 8),
        b'n' => simple(b'\n'),
        b't' => simple(b'\t'),
        b'r' => simple(b'\r'),
        b'v' => simple(0x0b),
        b'f' => simple(0x0c),
        b'a' => simple(7),
        b'b' => simple(8),
        &c @ (b'\\' | b'"') => simple(c),
        _ => None,
    }
}

/// `text` with its escapes replaced, and what is no escape left as it is.
fn unescape(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = memchr::memchr(b'\\', rest) {
        out.extend_from_slice(&rest[..i]);
        rest = &rest[i..];
        let Some((value, len)) = escape_at(rest) else {
            out.push(b'\\');
            rest = &rest[1..];
            continue;
        };
        match (u8::try_from(value), char::from_u32(value)) {
            (Ok(byte), _) if !matches!(rest[1], b'u' | b'U') => out.push(byte),
            (_, Some(c)) => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
            _ => {}
        }
        rest = &rest[len..];
    }
    out.extend_from_slice(rest);
    out
}

/// Whether text with this piece in it can have a `*`, which every hit does. A
/// backslash at its end may make an escape with what follows.
fn may_have_star(piece: &str) -> bool {
    let bytes = piece.as_bytes();
    memchr::memchr(b'*', bytes).is_some()
        || bytes.ends_with(b"\\")
        || memchr::memchr_iter(b'\\', bytes)
            .any(|i| escape_at(&bytes[i..]).is_some_and(|(value, _)| value == u32::from(b'*')))
}

/// Whether [`normalize_sql_query`] of `raw` can be a hit. In each there is a
/// `SELECT`, white space, and then a `*` with no more than a name, a dot, white
/// space and comments before it.
///
/// The words are next to each other, so a chain this says no to has no part that
/// can be a hit ([`FileWalk::ruled_out`]). The one protoc-gen-go writes for a
/// descriptor, of thousands of lines and full of `*` and escapes, would otherwise
/// be joined again for each line.
fn may_select(raw: &str) -> bool {
    if !may_have_star(raw) {
        return false;
    }
    let bytes = raw.as_bytes();
    if raw.starts_with('"') && memchr::memchr(b'\\', bytes).is_some() {
        select_before_star(&unescape(bytes))
    } else {
        select_before_star(bytes)
    }
}

fn select_before_star(text: &[u8]) -> bool {
    let is_space = |c: u8| c.is_ascii_whitespace() || c == 0x0b || !c.is_ascii();
    let after_select = |i: usize| {
        // `ſ` is the one letter outside ASCII whose upper case is in `SELECT`.
        let rest = match &text[i..] {
            [0xc5, 0xbf, rest @ ..] | [b's' | b'S', rest @ ..] => rest,
            _ => return None,
        };
        rest.get(..5).filter(|w| w.eq_ignore_ascii_case(b"elect"))?;
        Some(&rest[5..])
    };
    memchr::memchr3_iter(b's', b'S', 0xc5, text).filter_map(after_select).any(|rest| {
        if !rest.first().is_some_and(|&c| is_space(c) || c == b'-') {
            return false;
        }
        let end = rest
            .iter()
            .position(|&c| !(is_space(c) || c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.')));
        end.is_some_and(|end| rest[end] == b'*' || rest[end..].starts_with(b"--"))
    })
}

/// The settings, compiled.
struct Checker<'o> {
    opts: &'o UnqueryvetOptions,
    allowed: Vec<Regex>,
    ignored_functions: Vec<Regex>,
}

impl<'o> Checker<'o> {
    fn new(opts: &'o UnqueryvetOptions) -> Self {
        let allowed: Vec<_> = if opts.allowed_patterns.is_empty() {
            DEFAULT_ALLOWED_PATTERNS.iter().map(|p| cached_go_regex(p)).collect()
        } else {
            opts.allowed_patterns.iter().map(|p| cached_go_regex(p)).collect()
        };
        // One pattern that does not compile, of either list, and upstream goes
        // on with no ignored function at all.
        let ignored: Result<Vec<_>, _> = if allowed.iter().all(Result::is_ok) {
            opts.ignored_functions.iter().map(|p| cached_go_regex(p)).collect()
        } else {
            Ok(Vec::new())
        };
        Self {
            opts,
            allowed: allowed.into_iter().flatten().collect(),
            ignored_functions: ignored.unwrap_or_default(),
        }
    }

    /// Upstream `isSelectStarQuery` of a literal, `raw` being it with its quotes.
    /// It asks for the allowed patterns first; the answers are pure, and almost
    /// no string is a hit, so they are asked last here.
    fn is_select_star(&self, raw: &str) -> bool {
        if !may_select(raw) {
            return false;
        }
        let query = normalize_sql_query(raw);
        self.has_select_star(&query) && !self.allowed.iter().any(|re| re.is_match(&query))
    }

    /// `query` is in upper case already.
    fn has_select_star(&self, query: &str) -> bool {
        const KEYWORDS: &[&str] = &[
            "FROM", "WHERE", "JOIN", "GROUP", "ORDER", "HAVING", "UNION", "LIMIT",
        ];
        (query.contains("SELECT *")
            && (query == "SELECT *" || KEYWORDS.iter().any(|k| query.contains(k))))
            || (self.opts.check_aliased_wildcard && aliased_wildcard_re().is_match(query))
            || (self.opts.check_subqueries && subquery_select_star_re().is_match(query))
    }

    fn is_ignored(&self, call: &CallExpr) -> bool {
        !self.ignored_functions.is_empty()
            && call_name(call, false)
                .is_some_and(|name| self.ignored_functions.iter().any(|re| re.is_match(&name)))
    }
}

/// The callee as it is spelled: `pkg.Func`, `a.b.Method`, or `Method` for a
/// receiver that is neither. `format` tells upstream's two copies of this apart:
/// `getFunctionName` keeps the field in front (`b.Method` for `a().b.Method`),
/// `extractFunctionName` does not.
fn call_name(call: &CallExpr, format: bool) -> Option<String> {
    let sel = match &*call.fun {
        Expr::Ident(id) => return Some(id.name.clone()),
        Expr::SelectorExpr(sel) => sel,
        _ => return None,
    };
    let method = &sel.sel.name;
    Some(match &*sel.x {
        Expr::Ident(x) => format!("{}.{method}", x.name),
        Expr::SelectorExpr(x) => match &*x.x {
            Expr::Ident(first) => format!("{}.{}.{method}", first.name, x.sel.name),
            _ if format => format!("{}.{method}", x.sel.name),
            _ => method.clone(),
        },
        _ => method.clone(),
    })
}

pub(crate) fn string_literal(e: &Expr) -> Option<&str> {
    match e {
        Expr::BasicLit(lit) if lit.kind == Some(Token::STRING) => Some(&lit.value),
        _ => None,
    }
}

/// Upstream `strings.Trim(value, "`\"")`: also a quote of the text itself, at its
/// ends.
pub(crate) fn trim_quotes(raw: &str) -> &str {
    raw.trim_matches(['`', '"'])
}

fn spec_strings(spec: &ValueSpec) -> impl Iterator<Item = &str> {
    spec.values.iter().filter_map(string_literal).map(trim_quotes)
}

/// The constants of a file that are declared next to a string literal.
struct Constants<'a> {
    file: &'a File,
    /// The text of every declaration a name may stand for, whatever its scope.
    by_name: OnceLock<HashMap<&'a str, Vec<&'a str>>>,
    /// The declaration each identifier stands for (`ident.Obj.Decl`), by
    /// position. Made from a copy of the file, so only for a query that depends
    /// on it.
    by_use: OnceLock<HashMap<i64, Arc<ValueSpec>>>,
}

impl<'a> Constants<'a> {
    fn new(file: &'a File) -> Self {
        Self { file, by_name: OnceLock::new(), by_use: OnceLock::new() }
    }

    fn candidates(&self, name: &str) -> &[&'a str] {
        let by_name = self.by_name.get_or_init(|| {
            let mut map: HashMap<&str, Vec<&str>> = HashMap::new();
            preorder(NodeRef::File(self.file), |n| {
                let NodeRef::GenDecl(gd) = n else { return true };
                if gd.tok == Some(Token::CONST) {
                    for spec in &gd.specs {
                        let Spec::ValueSpec(vs) = spec else { continue };
                        for name in &vs.names {
                            let texts = spec_strings(vs);
                            map.entry(name.name.as_str()).or_default().extend(texts);
                        }
                    }
                }
                true
            });
            map.retain(|_, texts| !texts.is_empty());
            map
        });
        by_name.get(name).map_or(&[], Vec::as_slice)
    }

    fn spec(&self, id: &Ident) -> Option<&ValueSpec> {
        let by_use = self.by_use.get_or_init(|| {
            let mut map = HashMap::new();
            preorder(NodeRef::File(&resolved_copy(self.file)), |n| {
                if let NodeRef::Ident(id) = n {
                    let obj = id.obj.lock().unwrap();
                    if let Some(obj) = obj.as_ref().filter(|o| o.kind == ObjKind::Con) {
                        if let ObjDecl::ValueSpec(spec) = &obj.decl {
                            map.insert(id.name_pos.0, Arc::clone(spec));
                        }
                    }
                }
                true
            });
            map
        });
        by_use.get(&id.name_pos.0).map(Arc::as_ref)
    }
}

/// A piece of a `+` chain upstream may know the text of.
enum Piece<'a> {
    Text(&'a str),
    Name(&'a Ident),
}

/// Upstream `extractStringParts`, with the names left to be looked up. Every
/// chain inside goes to `nested`: its pieces are among those of the whole.
fn chain_pieces<'a>(
    e: &'a Expr,
    pieces: &mut Vec<Piece<'a>>,
    nested: &mut Vec<*const BinaryExpr>,
) {
    match e {
        Expr::BasicLit(_) => pieces.extend(string_literal(e).map(trim_quotes).map(Piece::Text)),
        Expr::BinaryExpr(b) if b.op == Token::ADD => {
            nested.push(b);
            chain_pieces(&b.x, pieces, nested);
            chain_pieces(&b.y, pieces, nested);
        }
        Expr::Ident(id) => pieces.push(Piece::Name(id)),
        Expr::ParenExpr(p) => chain_pieces(&p.x, pieces, nested),
        _ => {}
    }
}

type Pending = Vec<(u32, Cow<'static, str>)>;

struct FileWalk<'a, 'c> {
    pass: Option<&'c Pass<'c>>,
    checker: &'c Checker<'c>,
    constants: Constants<'a>,
    /// Chains inside of one that cannot be a hit, and neither can its parts.
    ruled_out: HashSet<*const BinaryExpr>,
    pending: &'c mut Pending,
}

impl<'a> FileWalk<'a, '_> {
    fn check_expr(&mut self, e: &Expr) {
        if string_literal(e).is_some_and(|raw| self.checker.is_select_star(raw)) {
            self.pending.push((e.pos().0 as u32, MESSAGE.into()));
        }
    }

    fn check_gen_decl(&mut self, gd: &GenDecl) {
        if gd.tok != Some(Token::CONST) && gd.tok != Some(Token::VAR) {
            return;
        }
        for spec in &gd.specs {
            if let Spec::ValueSpec(vs) = spec {
                vs.values.iter().for_each(|v| self.check_expr(v));
            }
        }
    }

    fn check_call(&mut self, call: &CallExpr) {
        if self.checker.is_ignored(call) {
            return;
        }
        if self.checker.opts.check_format_strings && self.is_format_hit(call) {
            self.pending.push((call.fun.pos().0 as u32, FORMAT_MESSAGE.into()));
            return;
        }
        if let Some(pass) = self.pass.filter(|_| self.checker.opts.check_sql_builders) {
            let found = unqueryvet_builders::check(pass, &self.checker.opts.sql_builders, call);
            if !found.is_empty() {
                let pos = call.fun.pos().0 as u32;
                self.pending.extend(found.into_iter().map(|message| (pos, message)));
                return;
            }
        }
        call.args.iter().for_each(|arg| self.check_expr(arg));
    }

    /// Upstream `CheckFormatFunction`.
    fn is_format_hit(&self, call: &CallExpr) -> bool {
        let Some(format) = call_name(call, true)
            .and_then(|name| format_argument(&name))
            .and_then(|i| call.args.get(i))
        else {
            return false;
        };
        let is_hit = |text: &str| self.checker.is_select_star(&format!("\"{text}\""));
        if let Some(raw) = string_literal(format) {
            return is_hit(trim_quotes(raw));
        }
        let Expr::Ident(id) = format else { return false };
        self.constants.candidates(&id.name).iter().any(|text| is_hit(text))
            && self.constants.spec(id).and_then(|s| spec_strings(s).next()).is_some_and(is_hit)
    }

    /// Upstream `CheckConcatenation`.
    fn check_chain(&mut self, b: &'a BinaryExpr) {
        if b.op != Token::ADD || self.ruled_out.contains(&std::ptr::from_ref(b)) {
            return;
        }
        let mut pieces = Vec::new();
        let mut nested = Vec::new();
        chain_pieces(&b.x, &mut pieces, &mut nested);
        chain_pieces(&b.y, &mut pieces, &mut nested);
        // A backslash at the end of a piece takes the next one's first character,
        // which the chain that starts there has not lost.
        let aligned = !pieces.iter().any(|p| matches!(p, Piece::Text(t) if t.ends_with('\\')));
        let may_hit = pieces.iter().any(|piece| match piece {
            Piece::Text(text) => may_have_star(text),
            Piece::Name(id) => {
                self.constants.candidates(&id.name).iter().any(|text| may_have_star(text))
            }
        });
        if !may_hit {
            self.ruled_out.extend(nested);
            return;
        }

        let mut query = String::from('"');
        for piece in pieces {
            match piece {
                Piece::Text(text) => query.push_str(text),
                Piece::Name(id) if self.constants.candidates(&id.name).is_empty() => {}
                Piece::Name(id) => {
                    self.constants.spec(id).into_iter().flat_map(spec_strings).for_each(|text| {
                        query.push_str(text);
                    });
                }
            }
        }
        query.push('"');
        if aligned && !may_select(&query) {
            self.ruled_out.extend(nested);
        } else if self.checker.is_select_star(&query) {
            self.pending.push((b.x.pos().0 as u32, CONCAT_MESSAGE.into()));
        }
    }
}

/// Without a `pass` there are no types, and so no builders.
fn check_file(
    pass: Option<&Pass<'_>>,
    file: &File,
    checker: &Checker<'_>,
    pending: &mut Pending,
) {
    let mut walk = FileWalk {
        pass,
        checker,
        constants: Constants::new(file),
        ruled_out: HashSet::new(),
        pending,
    };
    preorder(NodeRef::File(file), |n| {
        match n {
            NodeRef::AssignStmt(assign) => assign.rhs.iter().for_each(|e| walk.check_expr(e)),
            NodeRef::GenDecl(gd) => walk.check_gen_decl(gd),
            NodeRef::CallExpr(call) => walk.check_call(call),
            NodeRef::BinaryExpr(b) if checker.opts.check_string_concat => walk.check_chain(b),
            _ => {}
        }
        true
    });
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "unqueryvet requires inspect analyzer".to_string())?;

    let opts = pass
        .settings::<UnqueryvetOptions>("unqueryvet")
        .cloned()
        .unwrap_or_default();
    let checker = Checker::new(&opts);

    let mut pending = Pending::new();
    for file in pass.files() {
        check_file(Some(pass), file, &checker, &mut pending);
    }

    for (pos, msg) in pending {
        pass.reportf(pos, msg);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "unqueryvet",
        doc: "Detects SELECT * in SQL queries and encourages explicit column selection.",
        url: "https://github.com/MirrexOne/unqueryvet",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(raw: &str) -> bool {
        Checker::new(&UnqueryvetOptions::default()).is_select_star(raw)
    }

    #[test]
    fn screen_keeps_every_literal_that_can_hit() {
        let opts = UnqueryvetOptions::default();
        let checker = Checker::new(&opts);
        for raw in [
            r#""SELECT * FROM t""#,
            r#""select * from t""#,
            r#""(sElEcT *)""#,
            r#""select t.* from t""#,
            r#""select\t*\tfrom t""#,
            r#""\x53ELECT * from t""#,
            r#""\123ELECT * from t""#,
            r#""select \x2a from t""#,
            r#""\xc5\xbfelect * from t""#,
            r#""select a_1 . * from t""#,
            r#""select--all\n* from t""#,
            r#""select\v\n* from t""#,
            r#""select * from \q""#,
            "`\n\tselect -- all\n\t* from t`",
            "\"\u{17f}elect * from t\"",
        ] {
            assert!(checker.has_select_star(&normalize_sql_query(raw)), "{raw}");
            assert!(may_select(raw), "{raw}");
        }
        assert!(!may_select(r#""sel ect * from t""#));
        assert!(!may_select(r#""select\nid from t""#));
        assert!(!may_select(r#""\x12\x05*\x04selection""#));
        assert!(!may_select(r#""\x06select\x18\xc5\x02 \x01(\tR\x01*""#));
    }

    #[test]
    fn default_patterns_are_allowed() {
        assert!(!hit(r#""SELECT COUNT(*) FROM users""#));
        assert!(!hit(r#""SELECT * FROM information_schema.tables""#));
        assert!(hit(r#""SELECT * FROM users""#));
    }

    #[test]
    fn text_is_read_as_go_reads_it() {
        // `ß` has no upper case of one letter, and `\v` is no `\s` in Go.
        assert!(!hit("\"\u{df}ELECT * FROM t\""));
        assert!(!hit(r#""SELECT\v* FROM t""#));
        // No escape, so the text stays as it is written.
        assert!(!hit(r#""SELECT\n* FROM \q""#));
        assert!(hit(r#""SELECT * FROM \q""#));
    }

    #[test]
    fn aliased_can_be_disabled() {
        let raw = r#""SELECT t.* FROM users t""#;
        assert!(hit(raw));
        let opts = UnqueryvetOptions {
            check_aliased_wildcard: false,
            ..UnqueryvetOptions::default()
        };
        assert!(!Checker::new(&opts).is_select_star(raw));
    }

    /// A chain as protoc-gen-go writes it. Joined for each of its lines, one of
    /// 25,000 lines takes a minute.
    #[test]
    fn a_long_chain_is_joined_once() {
        let line = " +\n\t\"\\n\\x06select\\x18\\xc5\\x02 \\x01(\\tR\\x01*\"";
        let src = format!("package p\n\nconst d = \"\"{}\n", line.repeat(200));
        let fset = guff::position::FileSet::new();
        let mode = guff::parser::SKIP_OBJECT_RESOLUTION;
        let file = guff::parser::parse_file(&fset, "d.go", src.as_bytes(), mode).unwrap();
        let opts = UnqueryvetOptions::default();
        let checker = Checker::new(&opts);
        let mut pending = Vec::new();
        let mut walk = FileWalk {
            pass: None,
            checker: &checker,
            constants: Constants::new(&file),
            ruled_out: HashSet::new(),
            pending: &mut pending,
        };
        let mut chains = Vec::new();
        preorder(NodeRef::File(&file), |n| {
            if let NodeRef::BinaryExpr(b) = n {
                chains.push(b);
            }
            true
        });
        walk.check_chain(chains[0]);
        assert_eq!((chains.len(), walk.ruled_out.len()), (200, 199));
    }

    /// The file of the golden case, with the names unresolved as in a lint run.
    #[test]
    fn chains_and_formats_need_no_types() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/testdata/unqueryvet-concat-format/a.go"
        );
        let src = std::fs::read(path).unwrap();
        let fset = guff::position::FileSet::new();
        let mode = guff::parser::SKIP_OBJECT_RESOLUTION;
        let file = guff::parser::parse_file(&fset, "a.go", &src, mode).unwrap();

        let opts = UnqueryvetOptions::default();
        let mut found = Vec::new();
        check_file(None, &file, &Checker::new(&opts), &mut found);
        let found: HashSet<_> = found.into_iter().collect();
        let count = |message| found.iter().filter(|(_, m)| *m == message).count();
        assert_eq!(
            (count(MESSAGE), count(CONCAT_MESSAGE), count(FORMAT_MESSAGE)),
            (25, 41, 18),
            "{found:?}"
        );
    }

    #[test]
    fn a_pattern_that_does_not_compile_turns_the_ignored_functions_off() {
        for (allowed, ignored, n) in [("x", "y", 1), ("(", "y", 0), ("x", "(", 0)] {
            let opts = UnqueryvetOptions {
                allowed_patterns: vec![allowed.to_string()],
                ignored_functions: vec![ignored.to_string()],
                ..UnqueryvetOptions::default()
            };
            assert_eq!(Checker::new(&opts).ignored_functions.len(), n, "{allowed} {ignored}");
        }
    }
}
