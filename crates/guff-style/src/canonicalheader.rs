//! Port of [`github.com/golangci/canonicalheader`](https://github.com/golangci/canonicalheader),
//! the fork golangci-lint 2.14.0 moved to from lasiar/canonicalheader
//! (golangci-lint wrapper in `pkg/golinters/canonicalheader`).
//!
//! Reports non-canonical header keys passed to `net/http.Header` methods
//! (`Get` / `Set` / `Add` / `Del` / `Values`). The well-known initialisms
//! (ETag, WWW-Authenticate, X-Request-ID, …) and any configured `exclusions`
//! are the canonical spelling. SuggestedFix for string literals only.
//!
//! Method values called through a local (`get := h.Get; get("x")`) are
//! reported the way upstream's `*types.Var` branch finds them: through
//! go/parser's per-file `Ident.Obj.Decl` (see [`assigned_header_method`]).

use std::cell::OnceCell;
use std::collections::HashMap;
use std::sync::OnceLock;

use guff::ast::{AssignStmt, BasicLit, CallExpr, Expr, File, Ident};
use guff::token::Token;
use guff::walk::{preorder, NodeRef};
use guff_analysis::code::{expr_to_string, type_func_name};
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};
use guff_types::alias::unalias_readonly;
use guff_types::arena::TypeData;
use guff_types::arena::ObjectId;
use guff_types::{ObjectData, TypeId};

use crate::options::CanonicalheaderOptions;

const METHODS: &[&str] = &["Get", "Set", "Add", "Del", "Values"];

/// Port of Go's `net/textproto.CanonicalMIMEHeaderKey` /
/// `net/http.CanonicalHeaderKey` (without the special-case table).
fn canonical_mime_header_key(s: &str) -> String {
    let mut upper = true;
    let mut out = Vec::with_capacity(s.len());
    for &c in s.as_bytes() {
        if !valid_header_field_byte(c) {
            return s.to_string();
        }
        let mut c = c;
        if upper && c.is_ascii_lowercase() {
            c -= b'a' - b'A';
        } else if !upper && c.is_ascii_uppercase() {
            c += b'a' - b'A';
        }
        upper = c == b'-';
        out.push(c);
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

fn valid_header_field_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric()
        || c == b'!'
        || c == b'#'
        || c == b'$'
        || c == b'%'
        || c == b'&'
        || c == b'\''
        || c == b'*'
        || c == b'+'
        || c == b'-'
        || c == b'.'
        || c == b'^'
        || c == b'_'
        || c == b'`'
        || c == b'|'
        || c == b'~'
}

/// Upstream `initialism()` well-known non-MIME-canonical spellings.
fn initialism() -> &'static HashMap<&'static str, &'static str> {
    static M: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    M.get_or_init(|| {
        HashMap::from([
            ("A-Im", "A-IM"),
            ("Accept-Ch", "Accept-CH"),
            ("Alpn", "ALPN"),
            ("Amp-Cache-Transform", "AMP-Cache-Transform"),
            ("C-Pep", "C-PEP"),
            ("C-Pep-Info", "C-PEP-Info"),
            ("Cal-Managed-Id", "Cal-Managed-ID"),
            ("Caldav-Timezones", "CalDAV-Timezones"),
            ("Cdn-Cache-Control", "CDN-Cache-Control"),
            ("Cdn-Loop", "CDN-Loop"),
            ("Content-Id", "Content-ID"),
            ("Content-Md5", "Content-MD5"),
            ("Dasl", "DASL"),
            ("Dav", "DAV"),
            ("Differential-Id", "Differential-ID"),
            ("Dnt", "DNT"),
            ("Dpop", "DPoP"),
            ("Dpop-Nonce", "DPoP-Nonce"),
            ("Ediint-Features", "EDIINT-Features"),
            ("Etag", "ETag"),
            ("Expect-Ct", "Expect-CT"),
            ("Getprofile", "GetProfile"),
            ("Http2-Settings", "HTTP2-Settings"),
            ("Im", "IM"),
            (
                "Include-Referred-Token-Binding-Id",
                "Include-Referred-Token-Binding-ID",
            ),
            ("Last-Event-Id", "Last-Event-ID"),
            ("Mime-Version", "MIME-Version"),
            ("Nel", "NEL"),
            ("Odata-Entityid", "OData-EntityId"),
            ("Odata-Isolation", "OData-Isolation"),
            ("Odata-Maxversion", "OData-MaxVersion"),
            ("Odata-Version", "OData-Version"),
            ("Optional-Www-Authenticate", "Optional-WWW-Authenticate"),
            ("Oscore", "OSCORE"),
            ("Oslc-Core-Version", "OSLC-Core-Version"),
            ("P3p", "P3P"),
            ("Pep", "PEP"),
            ("Pep-Info", "PEP-Info"),
            ("Pics-Label", "PICS-Label"),
            ("Profileobject", "ProfileObject"),
            ("Repeatability-Client-Id", "Repeatability-Client-ID"),
            ("Repeatability-Request-Id", "Repeatability-Request-ID"),
            ("Sec-Gpc", "Sec-GPC"),
            ("Sec-Websocket-Accept", "Sec-WebSocket-Accept"),
            ("Sec-Websocket-Extensions", "Sec-WebSocket-Extensions"),
            ("Sec-Websocket-Key", "Sec-WebSocket-Key"),
            ("Sec-Websocket-Protocol", "Sec-WebSocket-Protocol"),
            ("Sec-Websocket-Version", "Sec-WebSocket-Version"),
            ("Setprofile", "SetProfile"),
            ("Slug", "SLUG"),
            ("Soapaction", "SoapAction"),
            ("Status-Uri", "Status-URI"),
            ("Tcn", "TCN"),
            ("Te", "TE"),
            ("Ttl", "TTL"),
            ("Uri", "URI"),
            ("Www-Authenticate", "WWW-Authenticate"),
            ("X-Correlation-Id", "X-Correlation-ID"),
            ("X-Dns-Prefetch-Control", "X-DNS-Prefetch-Control"),
            ("X-Real-Ip", "X-Real-IP"),
            ("X-Request-Id", "X-Request-ID"),
            ("X-Ua-Compatible", "X-UA-Compatible"),
            ("X-Webkit-Csp", "X-WebKit-CSP"),
            ("X-Xss", "X-XSS"),
            ("X-Xss-Protection", "X-XSS-Protection"),
        ])
    })
}

/// `buildExclusions`: canonical form → accepted spelling. The initialism
/// table unless `use-default-exclusions` is off, then each configured
/// exclusion keyed by its own MIME-canonical form (overriding the table).
/// golangci-lint joins the list with commas and the fork's flag splits on
/// them again, trimming and dropping empties — reproduced here.
fn build_exclusions(opts: &CanonicalheaderOptions) -> HashMap<String, String> {
    let mut out: HashMap<String, String> = HashMap::new();
    if opts.use_default_exclusions {
        for (canonical, spelling) in initialism() {
            out.insert((*canonical).to_string(), (*spelling).to_string());
        }
    }
    for ex in opts.exclusions.iter().flat_map(|e| e.split(',')) {
        let ex = ex.trim();
        if ex.is_empty() {
            continue;
        }
        out.insert(canonical_mime_header_key(ex), ex.to_string());
    }
    out
}

/// The fork's `canonicalHeaderKey`: the table's spelling when the
/// MIME-canonical form is in it, else the MIME-canonical form.
///
/// lasiar's version (golangci-lint 2.12.2) also returned whether the key was
/// in the table and treated that as a reason to stay silent, and returned
/// early when the argument was already MIME-canonical: `x-request-id` and
/// `X-Request-Id` were both fine. The fork suggests `X-Request-ID` for both.
fn canonical_header_key(s: &str, exclusions: &HashMap<String, String>) -> String {
    let canonical = canonical_mime_header_key(s);
    match exclusions.get(&canonical) {
        Some(spelling) => spelling.clone(),
        None => canonical,
    }
}

/// The direct-call branch (`typeutil.Callee` is a `*types.Func`): a method
/// whose receiver is `net/http.Header`, named by `call.Fun`'s selector.
fn is_header_method(pass: &Pass<'_>, call: &CallExpr) -> bool {
    let Some(info) = pass.types_info() else {
        return false;
    };
    let Expr::SelectorExpr(sel) = call.fun.as_ref() else {
        return false;
    };
    if !METHODS.contains(&sel.sel.name.as_str()) {
        return false;
    }
    let Some(obj_id) = info.uses.get(&sel.sel.id).copied() else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    if !matches!(artifacts.objects.get(obj_id), ObjectData::Func(_)) {
        return false;
    }
    let name = type_func_name(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        obj_id,
    );
    name == format!("(net/http.Header).{}", sel.sel.name)
}

enum KeyArg {
    Literal {
        value: String,
        quote: char,
        pos: u32,
        end: u32,
    },
    Const {
        value: String,
        pos: u32,
        end: u32,
    },
}

impl KeyArg {
    fn value(&self) -> &str {
        match self {
            KeyArg::Literal { value, .. } | KeyArg::Const { value, .. } => value,
        }
    }

    fn pos(&self) -> u32 {
        match self {
            KeyArg::Literal { pos, .. } | KeyArg::Const { pos, .. } => *pos,
        }
    }

    fn end(&self) -> u32 {
        match self {
            KeyArg::Literal { end, .. } | KeyArg::Const { end, .. } => *end,
        }
    }
}

/// The cast peel: `Get(string(string(myString)))` reaches `myString`.
/// Upstream stops — and drops the call, `None` here — when the inner call has
/// no arguments or its callee's *recorded* type is a `*types.Signature` (a
/// func or a plain func-typed variable). The assertion neither unaliases nor
/// takes the underlying type, so a variable of a named or aliased func type
/// and a builtin (`Typ[Invalid]`) are peeled like a conversion. A callee that
/// is not an identifier ends the peel on the call itself, which no key matches.
fn peel_string_casts<'a>(pass: &Pass<'_>, mut expr: &'a Expr) -> Option<&'a Expr> {
    loop {
        let Expr::CallExpr(c) = expr else {
            break;
        };
        if c.args.is_empty() {
            return None;
        }
        let Expr::Ident(fun) = c.fun.as_ref() else {
            break;
        };
        let Some(obj_id) = object_of(pass, fun) else {
            break;
        };
        let artifacts = pass.pkg().type_artifacts.as_ref()?;
        if obj_id
            .typ(&artifacts.objects)
            .is_some_and(|t| matches!(artifacts.types.get(t), TypeData::Signature(_)))
        {
            return None;
        }
        expr = &c.args[0];
    }
    Some(expr)
}

fn key_arg(pass: &Pass<'_>, expr: &Expr) -> Option<KeyArg> {
    let expr = peel_string_casts(pass, expr)?;
    match expr {
        Expr::BasicLit(BasicLit {
            kind: Some(Token::STRING),
            value,
            value_pos,
            ..
        }) => {
            if value.len() < 2 {
                return None;
            }
            let quote = value.chars().next()?;
            if quote != '"' && quote != '`' {
                return None;
            }
            let unquoted = expr_to_string(pass, expr)?;
            Some(KeyArg::Literal {
                value: unquoted,
                quote,
                pos: value_pos.0 as u32,
                end: expr.end().0 as u32,
            })
        }
        Expr::Ident(id) => {
            let value = expr_to_string(pass, expr)?;
            Some(KeyArg::Const {
                value,
                pos: id.name_pos.0 as u32,
                end: id.end().0 as u32,
            })
        }
        _ => None,
    }
}

struct Pending {
    diag: Diagnostic,
}

fn object_of(pass: &Pass<'_>, ident: &Ident) -> Option<ObjectId> {
    let info = pass.types_info()?;
    info.uses
        .get(&ident.id)
        .copied()
        .or_else(|| info.defs.get(&ident.id).copied().flatten())
}

/// `isHTTPHeader`: the type, unaliased (but not its underlying), is the named
/// `net/http.Header`. A `*http.Header` is not.
fn is_http_header(pass: &Pass<'_>, t: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let TypeData::Named(n) = artifacts.types.get(unalias_readonly(&artifacts.types, t)) else {
        return false;
    };
    let obj = n.obj();
    obj.name(&artifacts.objects) == "Header"
        && obj
            .pkg(&artifacts.objects)
            .is_some_and(|p| artifacts.packages.get(p).path() == "net/http")
}

/// Every `:=` of one file, keyed by the position of each identifier it
/// declares — the position go/types gives the declared `*types.Var`.
/// Built on the first call through a variable in the file.
struct DefineIndex<'a> {
    file: &'a File,
    cell: OnceCell<HashMap<i64, &'a AssignStmt>>,
}

impl<'a> DefineIndex<'a> {
    fn get(&self) -> &HashMap<i64, &'a AssignStmt> {
        self.cell.get_or_init(|| {
            let mut out = HashMap::new();
            preorder(NodeRef::File(self.file), |n| {
                if let NodeRef::AssignStmt(a) = n {
                    if a.tok == Some(Token::DEFINE) {
                        for lhs in &a.lhs {
                            if let Expr::Ident(id) = lhs {
                                out.entry(id.name_pos.0).or_insert(a);
                            }
                        }
                    }
                }
                true
            });
            out
        })
    }
}

/// Upstream's `*types.Var` branch: `get := h.Get; get("x")`. It reads
/// `ident.Obj.Decl`, go/parser's per-file resolution — guff parses lint
/// inputs with `SKIP_OBJECT_RESOLUTION`, so the parser's answer is rebuilt
/// from the type checker's object:
///
/// * `Obj` is set only for a declaration in the same file; a package-level
///   variable is never declared by `:=`, so "the object is declared by a `:=`
///   of this file" covers it.
/// * `Obj.Decl` is the `:=` that first declared the name — a redeclaring
///   `get, err := …` keeps both the parser's `Obj` and go/types' object on the
///   first one, so the object's position finds the same statement.
/// * A `var` spec, a parameter, a named result and a `range` variable have a
///   `Decl` that is not an `*ast.AssignStmt`: no `:=` is indexed at their
///   position.
///
/// The rest is upstream's: the *last* LHS with the callee's name picks the
/// RHS (none when the RHS is shorter, as in `a, b := f()`), which must be a
/// bare selector whose `X` is an identifier of (an alias of) `http.Header`.
/// The method name is the selector's, checked against the five methods later.
fn assigned_header_method<'a>(
    pass: &Pass<'_>,
    call: &CallExpr,
    defines: &DefineIndex<'a>,
) -> Option<&'a str> {
    let Expr::Ident(fun) = call.fun.as_ref() else {
        return None;
    };
    let info = pass.types_info()?;
    let obj = info.uses.get(&fun.id).copied()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    if !matches!(artifacts.objects.get(obj), ObjectData::Var(_)) {
        return None;
    }
    let decl = i64::from(obj.pos(&artifacts.objects));
    if !(defines.file.file_start.0 <= decl && decl <= defines.file.file_end.0) {
        return None;
    }
    let assign = *defines.get().get(&decl)?;
    let idx = assign
        .lhs
        .iter()
        .rposition(|lhs| matches!(lhs, Expr::Ident(id) if id.name == fun.name))?;
    let Expr::SelectorExpr(sel) = assign.rhs.get(idx)? else {
        return None;
    };
    let Expr::Ident(x) = sel.x.as_ref() else {
        return None;
    };
    let x_obj = object_of(pass, x)?;
    let t = x_obj.typ(&artifacts.objects)?;
    if !is_http_header(pass, t) {
        return None;
    }
    Some(sel.sel.name.as_str())
}

fn check_call(
    pass: &Pass<'_>,
    call: &CallExpr,
    defines: &DefineIndex<'_>,
    exclusions: &HashMap<String, String>,
    pending: &mut Vec<Pending>,
) {
    let header_call = is_header_method(pass, call)
        || assigned_header_method(pass, call, defines)
            .is_some_and(|method| METHODS.contains(&method));
    if !header_call || call.args.is_empty() {
        return;
    }
    let Some(arg) = key_arg(pass, &call.args[0]) else {
        return;
    };
    let canonical = canonical_header_key(arg.value(), exclusions);
    if arg.value() == canonical {
        return;
    }
    // One message for literals and constants in the fork; lasiar had
    // "non-canonical header %q, instead use: %q" and a third for constants.
    let message = format!("use {canonical:?} instead of {:?}", arg.value());
    let suggested_fixes = match &arg {
        KeyArg::Literal { quote, .. } => {
            let new_text = format!("{quote}{canonical}{quote}");
            vec![SuggestedFix {
                message: format!("should be replaced {:?} with {canonical:?}", arg.value()),
                text_edits: vec![TextEdit {
                    pos: arg.pos(),
                    end: arg.end(),
                    new_text,
                    empty_non_nil: false,
                }],
            }]
        }
        KeyArg::Const { .. } => Vec::new(),
    };
    pending.push(Pending {
        diag: Diagnostic {
            pos: arg.pos(),
            end: arg.end(),
            message,
            suggested_fixes,
            ..Diagnostic::default()
        },
    });
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "canonicalheader requires inspect analyzer".to_string())?;

    let opts = pass
        .settings::<CanonicalheaderOptions>("canonicalheader")
        .cloned()
        .unwrap_or_default();
    let exclusions = build_exclusions(&opts);
    let mut pending = Vec::new();
    for file in pass.files() {
        let defines = DefineIndex {
            file,
            cell: OnceCell::new(),
        };
        preorder(NodeRef::File(file), |n| {
            if let NodeRef::CallExpr(call) = n {
                check_call(pass, call, &defines, &exclusions, &mut pending);
            }
            true
        });
    }

    for p in pending {
        pass.report(p.diag);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "canonicalheader",
        doc: "canonicalheader checks whether net/http.Header uses canonical header",
        url: "https://github.com/lasiar/canonicalheader",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_mime_matches_go() {
        assert_eq!(canonical_mime_header_key("foo"), "Foo");
        assert_eq!(canonical_mime_header_key("etag"), "Etag");
        assert_eq!(canonical_mime_header_key("content-type"), "Content-Type");
        assert_eq!(canonical_mime_header_key("Test-HEader"), "Test-Header");
    }

    #[test]
    fn initialism_overrides_etag() {
        let ex = build_exclusions(&CanonicalheaderOptions::default());
        assert_eq!(canonical_header_key("etag", &ex), "ETag");
        assert_eq!(canonical_header_key("www-authenticate", &ex), "WWW-Authenticate");
        assert_eq!(canonical_header_key("Test-HEader", &ex), "Test-Header");
    }

    #[test]
    fn exclusions_override_and_split_like_the_fork() {
        let ex = build_exclusions(&CanonicalheaderOptions {
            exclusions: vec!["X-ID, x-custom-TOKEN".into(), "".into()],
            use_default_exclusions: false,
        });
        assert_eq!(canonical_header_key("x-id", &ex), "X-ID");
        assert_eq!(canonical_header_key("X-Custom-Token", &ex), "x-custom-TOKEN");
        // The table is off.
        assert_eq!(canonical_header_key("etag", &ex), "Etag");
    }
}
