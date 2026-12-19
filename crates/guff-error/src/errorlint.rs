//! Port of [`github.com/polyfloyd/go-errorlint`](https://github.com/polyfloyd/go-errorlint).
//!
//! Default flags match upstream analyzer defaults: comparison + asserts on,
//! errorf off. The allowed-errors table is upstream's, verbatim, and is keyed
//! the way upstream keys it: on the (sentinel, producing function) *pair*.

use std::collections::{HashMap, HashSet};
use std::cell::OnceCell;
use std::sync::OnceLock;

use guff::ast::{
    BinaryExpr, CallExpr, CaseClause, Expr, FuncDecl, Ident, Stmt, SwitchStmt, TypeAssertExpr,
    TypeSwitchStmt,
};
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::code;
use guff_types::arena::ObjectId;
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};

use guff_types::signature::{signature_params, signature_recv, signature_results};
use guff_types::tuple::{tuple_at, tuple_len};
use crate::util::{expr_string, is_pure_error, type_of, unparen, implements_error};

/// Upstream's `setDefaultAllowedErrors` table, verbatim: a sentinel is only
/// exempt from the comparison check when the error being compared came out of
/// one of *these* functions. Comparing `io.EOF` against something a random
/// function returned is still a finding.
static ALLOWED_ERRORS: &[(&str, &str)] = &[
    ("io.EOF", "(*archive/tar.Reader).Next"),
    ("io.EOF", "(*archive/tar.Reader).Read"),
    ("io.EOF", "(*bufio.Reader).Discard"),
    ("io.EOF", "(*bufio.Reader).Peek"),
    ("io.EOF", "(*bufio.Reader).Read"),
    ("io.EOF", "(*bufio.Reader).ReadByte"),
    ("io.EOF", "(*bufio.Reader).ReadBytes"),
    ("io.EOF", "(*bufio.Reader).ReadLine"),
    ("io.EOF", "(*bufio.Reader).ReadSlice"),
    ("io.EOF", "(*bufio.Reader).ReadString"),
    ("io.EOF", "(*bufio.Scanner).Scan"),
    ("io.EOF", "(*bytes.Buffer).Read"),
    ("io.EOF", "(*bytes.Buffer).ReadByte"),
    ("io.EOF", "(*bytes.Buffer).ReadBytes"),
    ("io.EOF", "(*bytes.Buffer).ReadRune"),
    ("io.EOF", "(*bytes.Buffer).ReadString"),
    ("io.EOF", "(*bytes.Reader).Read"),
    ("io.EOF", "(*bytes.Reader).ReadAt"),
    ("io.EOF", "(*bytes.Reader).ReadByte"),
    ("io.EOF", "(*bytes.Reader).ReadRune"),
    ("io.EOF", "(*bytes.Reader).ReadString"),
    ("database/sql.ErrNoRows", "(*database/sql.Row).Scan"),
    ("io.EOF", "debug/elf.Open"),
    ("io.EOF", "debug/elf.NewFile"),
    ("io.EOF", "(io.ReadCloser).Read"),
    ("io.EOF", "(io.Reader).Read"),
    ("io.EOF", "(io.ReaderAt).ReadAt"),
    ("io.EOF", "(*io.LimitedReader).Read"),
    ("io.EOF", "(*io.SectionReader).Read"),
    ("io.EOF", "(*io.SectionReader).ReadAt"),
    ("io.ErrClosedPipe", "(*io.PipeWriter).Write"),
    ("io.EOF", "io.ReadAtLeast"),
    ("io.ErrShortBuffer", "io.ReadAtLeast"),
    ("io.ErrUnexpectedEOF", "io.ReadAtLeast"),
    ("io.EOF", "io.ReadFull"),
    ("io.ErrUnexpectedEOF", "io.ReadFull"),
    ("mime.ErrInvalidMediaParameter", "mime.ParseMediaType"),
    ("net/http.ErrServerClosed", "(*net/http.Server).ListenAndServe"),
    ("net/http.ErrServerClosed", "(*net/http.Server).ListenAndServeTLS"),
    ("net/http.ErrServerClosed", "(*net/http.Server).Serve"),
    ("net/http.ErrServerClosed", "(*net/http.Server).ServeTLS"),
    ("net/http.ErrServerClosed", "net/http.ListenAndServe"),
    ("net/http.ErrServerClosed", "net/http.ListenAndServeTLS"),
    ("net/http.ErrServerClosed", "net/http.Serve"),
    ("net/http.ErrServerClosed", "net/http.ServeTLS"),
    ("io.EOF", "(*os.File).Read"),
    ("io.EOF", "(*os.File).ReadAt"),
    ("io.EOF", "(*os.File).ReadDir"),
    ("io.EOF", "(*os.File).Readdir"),
    ("io.EOF", "(*os.File).Readdirnames"),
    ("io.EOF", "(*strings.Reader).Read"),
    ("io.EOF", "(*strings.Reader).ReadAt"),
    ("io.EOF", "(*strings.Reader).ReadByte"),
    ("io.EOF", "(*strings.Reader).ReadRune"),
    ("context.DeadlineExceeded", "(context.Context).Err"),
    ("context.Canceled", "(context.Context).Err"),
    ("io.EOF", "(*encoding/json.Decoder).Decode"),
    ("io.EOF", "(*encoding/json.Decoder).Token"),
    // pkg/encoding/jsontext and encoding/json/v2 (go-errorlint v1.9.1).
    ("io.EOF", "(*encoding/json/jsontext.Decoder).ReadToken"),
    ("io.EOF", "(*encoding/json/jsontext.Decoder).ReadValue"),
    ("io.EOF", "encoding/json/v2.UnmarshalDecode"),
    ("io.EOF", "(*encoding/csv.Reader).Read"),
    ("io.EOF", "(*mime/multipart.Reader).NextPart"),
    ("io.EOF", "(*mime/multipart.Reader).NextRawPart"),
    ("mime/multipart.ErrMessageTooLarge", "(*mime/multipart.Reader).ReadForm"),
];

/// `allowedErrorWildcards`: prefix match on both halves. `syscall.Errno` values
/// are never wrapped, so any `syscall.E*` compared against the result of any
/// `syscall.*` function is fine.
static ALLOWED_WILDCARDS: &[(&str, &str)] = &[
    ("syscall.E", "syscall."),
    ("golang.org/x/sys/unix.E", "golang.org/x/sys/unix."),
];

/// Upstream's `isNil` is `ex.(*ast.Ident) && ident.Name == "nil"` — a bare type
/// assertion, so a parenthesized `(nil)` is **not** a nil comparison to it and
/// `err != (nil)` is reported. Unparenthesizing here is more sensible and less
/// compatible; all three of upstream's call sites (binary comparison, value
/// switch, type switch) share this one function, so all three follow it.
///
/// The rule is per-matcher, not per-project: `switchComparesNonNil` two
/// functions down asks the same question and answers it the same way, while
/// honnef's `pattern.match` strips parens on both sides and its `astutil.Equal`
/// does not. Read the matcher being ported; there is no general policy.
fn is_nil_ident(e: &Expr) -> bool {
    matches!(e, Expr::Ident(Ident { name, .. }) if name == "nil")
}

fn is_error_type(pass: &Pass<'_>, e: &Expr) -> bool {
    is_pure_error(pass, e)
}

/// Package-wide index that `isAllowedErrorComparison` needs: upstream reads it
/// off `TypesInfoExt` (`IdentifiersForObject` + `NodeParent`), which is built
/// once per package.
struct AllowIndex<'a> {
    /// Ident node id -> the RHS expression assigned to it, when that ident is
    /// the LHS of an assignment (`pass.NodeParent[ident]` being an `AssignStmt`
    /// is the only parent kind upstream looks at).
    assigned_rhs: HashMap<u32, &'a Expr>,
    /// Object -> every ident node in the package that denotes it.
    obj_idents: HashMap<ObjectId, Vec<u32>>,
}

impl<'a> AllowIndex<'a> {
    fn build(pass: &Pass<'_>, files: &'a [guff::ast::File]) -> Self {
        let mut idx = AllowIndex {
            assigned_rhs: HashMap::new(),
            obj_idents: HashMap::new(),
        };
        for file in files {
            walk::inspect(NodeRef::File(file), |n| {
                match n {
                    Some(NodeRef::Ident(id)) => {
                        if let Some(obj) = object_of(pass, id) {
                            idx.obj_idents.entry(obj).or_default().push(id.id);
                        }
                    }
                    Some(NodeRef::AssignStmt(a)) => {
                        // Upstream keys on `NodeParent[ident]` being the
                        // `AssignStmt`, which holds for an identifier directly
                        // on *either* side: `n, e := g(), err` makes `err`'s
                        // "assigning expression" `Rhs[0]` (no LHS shares its
                        // name), so `g()` counts against the allowlist.
                        for side in [&a.lhs, &a.rhs] {
                            for operand in side.iter() {
                                let Expr::Ident(name) = operand else {
                                    continue;
                                };
                                // `Rhs[0]` unless the two lists have the same
                                // length and an LHS identifier has this name —
                                // which is what makes `a, b := f()` (2 vs 1)
                                // still trace back to the single call.
                                let mut rhs = a.rhs.first();
                                if a.lhs.len() == a.rhs.len() {
                                    if let Some(j) = a.lhs.iter().position(|l| {
                                        matches!(l, Expr::Ident(other) if other.name == name.name)
                                    }) {
                                        rhs = a.rhs.get(j);
                                    }
                                }
                                if let Some(rhs) = rhs {
                                    idx.assigned_rhs.insert(name.id, rhs);
                                }
                            }
                        }
                    }
                    _ => {}
                }
                true
            });
        }
        idx
    }
}

/// [`AllowIndex`], built on first use.
///
/// The index walks every file of the package and records every identifier,
/// but only the allowlist check of an error comparison whose one side is a
/// selector and the other an identifier ever reads it. Most packages have no
/// such comparison, so building it up front was a whole-package walk plus a
/// map entry per identifier for nothing (V9-37). The index is a function of
/// the files alone, so building it later yields the same contents.
struct LazyAllowIndex<'a> {
    files: &'a [guff::ast::File],
    cell: OnceCell<AllowIndex<'a>>,
}

impl<'a> LazyAllowIndex<'a> {
    fn new(files: &'a [guff::ast::File]) -> Self {
        LazyAllowIndex {
            files,
            cell: OnceCell::new(),
        }
    }

    fn get(&self, pass: &Pass<'_>) -> &AllowIndex<'a> {
        self.cell.get_or_init(|| AllowIndex::build(pass, self.files))
    }
}

fn object_of(pass: &Pass<'_>, ident: &Ident) -> Option<ObjectId> {
    let info = pass.types_info()?;
    info.uses
        .get(&ident.id)
        .copied()
        .or_else(|| info.defs.get(&ident.id).copied().flatten())
}

/// Whether `obj` is a `*types.Var`: upstream's `assigningCallExprs` opens with
/// `sobj, ok := pass.TypesInfo.ObjectOf(subject).(*types.Var)` ("only
/// variables can be assigned to") and traces nothing else — a constant, a
/// function or a type name compared against an allowed sentinel is reported.
fn is_var_object(pass: &Pass<'_>, obj: ObjectId) -> bool {
    pass.pkg()
        .type_artifacts
        .as_ref()
        .is_some_and(|a| matches!(a.objects.get(obj), guff_types::arena::ObjectData::Var(_)))
}

/// `assigningCallExprs`: every call whose result was assigned to `subject`,
/// following assignments through intermediate identifiers.
fn assigning_call_exprs<'a>(
    pass: &Pass<'_>,
    idx: &AllowIndex<'a>,
    subject: &Ident,
    visited: &mut HashSet<ObjectId>,
    out: &mut Vec<&'a Expr>,
) {
    let Some(obj) = object_of(pass, subject) else {
        return;
    };
    // go-errorlint v1.9.1 resolves the subject through the type checker
    // (`ObjectOf(subject).(*types.Var)`). v1.9.0 stopped at go/parser's
    // per-file `subject.Obj`, so a package-level variable declared in another
    // file of the package was never traced; now it is followed to its
    // assignments like any other variable.
    if !is_var_object(pass, obj) {
        return;
    }
    if !visited.insert(obj) {
        return;
    }
    let Some(idents) = idx.obj_idents.get(&obj) else {
        return;
    };
    for &ident_id in idents {
        if ident_id == subject.id {
            continue;
        }
        let Some(rhs) = idx.assigned_rhs.get(&ident_id) else {
            continue;
        };
        match rhs {
            Expr::CallExpr(_) => out.push(rhs),
            Expr::Ident(next) => {
                if object_of(pass, next) != Some(obj) {
                    assigning_call_exprs(pass, idx, next, visited, out);
                }
            }
            _ => {}
        }
    }
}

/// `(recv).Method` for a method call, `pkg/path.Func` for a package function,
/// and `None` for anything whose callee is not a selector — upstream treats
/// that last case as "not a stdlib function", i.e. not allowed.
fn call_function_name(pass: &Pass<'_>, call: &Expr) -> Option<String> {
    let Expr::CallExpr(call) = call else {
        return None;
    };
    // `callExpr.Fun.(*ast.SelectorExpr)` with no unparen: `(r.ReadByte)()`
    // is "not a selector", i.e. not allowed.
    let Expr::SelectorExpr(sel) = &*call.fun else {
        return None;
    };
    let info = pass.types_info()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    if let Some(selection) = info.selections.get(&sel.id) {
        let recv = guff_types::typestring::type_string(
            &artifacts.types,
            &artifacts.objects,
            &artifacts.packages,
            selection.recv(),
            None,
        );
        let name = selection.obj().name(&artifacts.objects);
        return Some(format!("({recv}).{name}"));
    }
    selector_to_string(pass, sel)
}

/// `selectorToString`: `Uses[sel.Sel]`'s *declaring* package path and name.
/// It is not "the package on the left": `s.ErrX` (a field of a struct declared
/// in `example.com/m`) is `example.com/m.ErrX`, which a user's
/// `allowed-errors` pair can name. `None` where upstream would dereference a
/// nil object or package (it panics there; nothing can match).
fn selector_to_string(pass: &Pass<'_>, sel: &guff::ast::SelectorExpr) -> Option<String> {
    let obj = *pass.types_info()?.uses.get(&sel.sel.id)?;
    let path = code::object_pkg_path(pass, obj)?;
    Some(format!("{path}.{}", sel.sel.name))
}

fn is_allowed_err_and_func(opts: &ErrorlintOptions, err: &str, fun: &str) -> bool {
    // Upstream keeps one global `allowedErrorsMap` and one global
    // `allowedErrorWildcards`: `NewAnalyzer` runs the options first
    // (`WithAllowedErrors` / `WithAllowedWildcard` *append*), then seeds the
    // defaults. golangci-lint forwards `allowed-errors` /
    // `allowed-errors-wildcard` as those options, so a user's pairs widen the
    // built-in tables and never replace them.
    if ALLOWED_ERRORS
        .iter()
        .any(|(e, f)| *e == err && *f == fun)
        || opts.allowed_errors.iter().any(|(e, f)| e == err && f == fun)
    {
        return true;
    }
    ALLOWED_WILDCARDS
        .iter()
        .any(|(e, f)| fun.starts_with(f) && err.starts_with(e))
        || opts
            .allowed_wildcards
            .iter()
            .any(|(e, f)| fun.starts_with(f.as_str()) && err.starts_with(e.as_str()))
}

/// Port of `isAllowedErrorComparison`. The exemption is a *pair*: the sentinel
/// on one side and the function that produced the error on the other. guff used
/// to allow four sentinels no matter where the error came from, which both let
/// `net/http.ErrServerClosed` through as a diff (it was not in the four) and
/// silently dropped findings upstream reports (`err == io.EOF` on an error from
/// a function that is not on the list).
fn is_allowed_error_comparison<'a>(
    pass: &Pass<'_>,
    opts: &ErrorlintOptions,
    idx: &LazyAllowIndex<'a>,
    a: &'a Expr,
    b: &'a Expr,
) -> bool {
    // The sentinel's name first: without it the answer is `false` whatever
    // the calls are, so the identifier side need not be traced (nor the
    // package index built). Upstream fills both in one loop; the last
    // selector wins either way.
    let mut err_name = String::new();
    for expr in [a, b] {
        if let Expr::SelectorExpr(sel) = expr {
            err_name = selector_to_string(pass, sel).unwrap_or_default();
        }
    }
    if err_name.is_empty() {
        return false;
    }
    let mut calls: Vec<&Expr> = Vec::new();
    for expr in [a, b] {
        match expr {
            Expr::Ident(id) => {
                let mut visited = HashSet::new();
                assigning_call_exprs(pass, idx.get(pass), id, &mut visited, &mut calls);
            }
            Expr::CallExpr(_) => calls.push(expr),
            _ => {}
        }
    }
    if calls.is_empty() {
        return false;
    }
    calls.iter().all(|call| {
        call_function_name(pass, call).is_some_and(|fun| is_allowed_err_and_func(opts, &err_name, &fun))
    })
}

/// `isNodeInErrorIsFunc`: the innermost enclosing `FuncDecl` is a method
/// `Is` whose signature is exactly `(error) bool`. go-errorlint v1.9.1 reads
/// the signature from the type checker (`Defs[funcDecl.Name].(*types.Func)`),
/// not the AST: a `FieldList` counts fields, not names, so `Is(a, b error)
/// bool` (one field, two parameters) is *not* an `Is` method, and a method
/// with no results is not one either (v1.9.0 dereferenced the nil result list
/// there and panicked). Both types are compared by `Type().String()`, so an
/// alias or a defined type spelled differently does not count.
fn in_error_is_method(stack: &[NodeRef<'_>], pass: &Pass<'_>) -> bool {
    let Some(FuncDecl { name, .. }) = stack.iter().rev().find_map(|n| match n {
        NodeRef::FuncDecl(fd) => Some(*fd),
        _ => None,
    }) else {
        return false;
    };
    if name.name != "Is" {
        return false;
    }
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref()) else {
        return false;
    };
    let Some(Some(func)) = info.defs.get(&name.id).copied() else {
        return false;
    };
    if !matches!(artifacts.objects.get(func), guff_types::arena::ObjectData::Func(_)) {
        return false;
    }
    let Some(sig) = func.typ(&artifacts.objects) else {
        return false;
    };
    let types = &artifacts.types;
    if !matches!(types.get(sig), guff_types::arena::TypeData::Signature(_)) {
        return false;
    }
    if signature_recv(types, sig).is_none() {
        return false;
    }
    let only_type_is = |tuple: Option<guff_types::arena::TypeId>, want: &str| {
        if tuple_len(types, tuple) != 1 {
            return false;
        }
        let Some(tuple) = tuple else {
            return false;
        };
        let var = tuple_at(types, tuple, 0);
        let Some(t) = var.typ(&artifacts.objects) else {
            return false;
        };
        guff_types::typestring::type_string(
            types,
            &artifacts.objects,
            &artifacts.packages,
            t,
            None,
        ) == want
    };
    only_type_is(signature_params(types, sig), "error")
        && only_type_is(signature_results(types, sig), "bool")
}

/// `isPackageLevelVar`: `Uses[ident]` (of an `Ident`, or of a selector's
/// `Sel`, after unparen) is a non-field `*types.Var` declared in its package's
/// scope — `io.EOF`, `ErrSentinel`.
fn is_package_level_var(pass: &Pass<'_>, e: &Expr) -> bool {
    let ident = match unparen(e) {
        Expr::Ident(id) => id,
        Expr::SelectorExpr(sel) => &sel.sel,
        _ => return false,
    };
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref()) else {
        return false;
    };
    let Some(&obj) = info.uses.get(&ident.id) else {
        return false;
    };
    let guff_types::arena::ObjectData::Var(v) = artifacts.objects.get(obj) else {
        return false;
    };
    if v.is_field() {
        return false;
    }
    let (Some(pkg), Some(parent)) = (obj.pkg(&artifacts.objects), obj.parent(&artifacts.objects)) else {
        return false;
    };
    parent == artifacts.packages.get(pkg).scope()
}

/// Pass-time options from `linters.settings.errorlint`.
///
/// The defaults here are **golangci-lint's**, not the analyzer's. errorlint
/// ships `errorf` off (`a.Flags.BoolVar(&checkErrorf, "errorf", false, …)`),
/// and golangci-lint overwrites it: `pkg/config/linters_settings.go` seeds
/// `ErrorLint{Errorf: true, ErrorfMulti: true, Asserts: true, Comparison: true}`
/// and always forwards all four. Reading the analyzer's default here would
/// have left the `fmt.Errorf` half switched off in every corpus run — which is
/// exactly what it did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorlintOptions {
    /// `comparison`: plain `==` / `!=` against an error.
    pub comparison: bool,
    /// `asserts`: plain type assertions and type switches on an error.
    pub asserts: bool,
    /// `errorf`: `fmt.Errorf` must use `%w` for an error argument.
    pub errorf: bool,
    /// `errorf-multi`: more than one `%w` is permitted (valid since Go 1.20).
    /// It also selects a *different* traversal — see [`check_errorf`].
    pub errorf_multi: bool,
    /// `allowed-errors`: extra `(err, fun)` pairs, matched exactly, on top of
    /// upstream's built-in table (`WithAllowedErrors`).
    pub allowed_errors: Vec<(String, String)>,
    /// `allowed-errors-wildcard`: extra `(err, fun)` prefix pairs, on top of
    /// the built-in wildcards (`WithAllowedWildcard`).
    pub allowed_wildcards: Vec<(String, String)>,
}

impl Default for ErrorlintOptions {
    fn default() -> Self {
        Self {
            comparison: true,
            asserts: true,
            errorf: true,
            errorf_multi: true,
            allowed_errors: Vec::new(),
            allowed_wildcards: Vec::new(),
        }
    }
}

fn check_comparison<'a>(
    pass: &Pass<'_>,
    opts: &ErrorlintOptions,
    idx: &LazyAllowIndex<'a>,
    be: &'a BinaryExpr,
    stack: &[NodeRef<'_>],
    pending: &mut Vec<Diagnostic>,
) {
    if be.op != Token::EQL && be.op != Token::NEQ {
        return;
    }
    if is_nil_ident(&be.x) || is_nil_ident(&be.y) {
        return;
    }
    if !is_error_type(pass, &be.x) && !is_error_type(pass, &be.y) {
        return;
    }
    if is_allowed_error_comparison(pass, opts, idx, &be.x, &be.y) {
        return;
    }
    if in_error_is_method(stack, pass) {
        return;
    }

    let (err_var, target) = if is_error_type(pass, &be.y) && !is_error_type(pass, &be.x) {
        (&be.y, &be.x)
    } else if is_package_level_var(pass, &be.x) && !is_package_level_var(pass, &be.y) {
        // Both are errors but X is the sentinel (`io.EOF == err`): v1.9.1
        // puts the error variable first. Only the fix changes.
        (&be.y, &be.x)
    } else {
        (&be.x, &be.y)
    };
    let mut replacement = format!(
        "errors.Is({}, {})",
        expr_string(err_var),
        expr_string(target)
    );
    if be.op == Token::NEQ {
        replacement = format!("!{replacement}");
    }
    let start = be.x.pos().0 as u32;
    let end = be.y.end().0 as u32;
    pending.push(Diagnostic {
        pos: start,
        end,
        message: format!(
            "comparing with {} will fail on wrapped errors. Use errors.Is to check for a specific error",
            be.op
        ),
        suggested_fixes: vec![SuggestedFix {
            message: "Use errors.Is() to compare errors".into(),
            text_edits: vec![TextEdit {
                pos: start,
                end,
                new_text: replacement,
                empty_non_nil: false,
            }],
        }],
        ..Diagnostic::default()
    });
}

fn check_type_assert(
    pass: &Pass<'_>,
    ta: &TypeAssertExpr,
    stack: &[NodeRef<'_>],
    pending: &mut Vec<Diagnostic>,
) {
    let Some(ty) = ta.ty.as_deref() else {
        return;
    };
    if !is_error_type(pass, &ta.x) {
        return;
    }
    if in_error_is_method(stack, pass) {
        return;
    }
    let Some(target_typ) = type_of(pass, ty) else {
        return;
    };
    if !implements_error(pass, target_typ) {
        return;
    }
    let message =
        "type assertion on error will fail on wrapped errors. Use errors.As to check for specific errors";
    let fix = type_assert_fix(ta, ty, stack);
    pending.push(Diagnostic {
        // `typeAssert.Pos()`, and a `TypeAssertExpr` starts at its `X` — the
        // error being asserted, not the `(` four columns over. Only the golden
        // tier compares columns, and it had no shape that reached this line.
        pos: ta.x.pos().0 as u32,
        message: message.into(),
        suggested_fixes: fix.into_iter().collect(),
        ..Diagnostic::default()
    });
}

/// `generateErrorVarName`: keep the name the code already used, and invent one
/// from the type only when it was `_`.
fn generate_error_var_name(original: &str, type_name: &str) -> String {
    if original != "_" {
        return original.to_string();
    }
    let bare = match type_name.rfind('.') {
        Some(i) => &type_name[i + 1..],
        None => type_name,
    };
    let mut chars = bare.chars();
    match chars.next() {
        Some(c) => c.to_lowercase().collect::<String>() + chars.as_str(),
        None => "anErr".into(),
    }
}

/// errorlint's `errors.As` rewrite for a type assertion on an error.
///
/// Four shapes, in upstream's order (v1.9.1 `lint.go` ~510-630). All of them render
/// the type and the asserted expression with [`expr_string`] — errorlint's own
/// walker, *not* `go/printer` — so the spelling of the replacement follows
/// that walker's arms.
fn type_assert_fix(
    ta: &TypeAssertExpr,
    ty: &Expr,
    stack: &[NodeRef<'_>],
) -> Option<SuggestedFix> {
    const FIX_MESSAGE: &str = "Use errors.As() for type assertions on errors";

    let target_type = expr_string(ty);
    let err_expr = expr_string(&ta.x);
    let (base_type, is_pointer) = match target_type.strip_prefix('*') {
        Some(rest) => (rest.to_string(), true),
        None => (target_type.clone(), false),
    };
    let decl = |var: &str| {
        if is_pointer {
            format!("{var} := &{base_type}{{}}")
        } else {
            format!("var {var} {base_type}")
        }
    };

    let parent = stack.last();

    // `targetErr, ok := err.(*SomeError)` — with or without an enclosing `if`.
    if let Some(NodeRef::AssignStmt(assign)) = parent {
        if assign.lhs.len() == 2 {
            if let Expr::Ident(id) = &assign.lhs[0] {
                let var = generate_error_var_name(&id.name, &base_type);

                // `if targetErr, ok := err.(*SomeError); <cond> {` — v1.9.1
                // replaces only the type assertion with `errors.AsType[T](err)`,
                // which keeps the condition, the variables' scope and any else
                // branch intact. Upstream does not gate this on the Go version.
                if let Some(NodeRef::IfStmt(if_stmt)) = stack.get(stack.len().wrapping_sub(2)) {
                    // Upstream's condition is `ifParent.Init == assign`, i.e.
                    // this very statement is the if's initializer — not merely
                    // some assignment inside it.
                    let is_init = matches!(
                        if_stmt.init.as_deref(),
                        Some(Stmt::AssignStmt(init)) if std::ptr::eq(init, *assign)
                    );
                    if is_init {
                        return Some(SuggestedFix {
                            message: "Use errors.AsType() for type assertions on errors".into(),
                            text_edits: vec![TextEdit {
                                // `TypeAssertExpr.Pos()` is `X.Pos()`, `End()` is `Rparen + 1`.
                                pos: ta.x.pos().0 as u32,
                                end: (ta.rparen.0 + 1) as u32,
                                new_text: format!("errors.AsType[{target_type}]({err_expr})"),
                                empty_non_nil: false,
                            }],
                        });
                    }
                }

                // Upstream keeps whatever the second variable was called.
                let ok_name = match assign.lhs.get(1) {
                    Some(Expr::Ident(ok)) if ok.name != "_" => ok.name.clone(),
                    _ => "ok".to_string(),
                };
                return Some(SuggestedFix {
                    message: FIX_MESSAGE.into(),
                    text_edits: vec![TextEdit {
                        // `AssignStmt.Pos()` is `Lhs[0].Pos()` and `End()` is
                        // `Rhs[len-1].End()`.
                        pos: assign.lhs[0].pos().0 as u32,
                        end: assign
                            .rhs
                            .last()
                            .map(|e| e.end().0 as u32)
                            .unwrap_or(assign.tok_pos.0 as u32),
                        new_text: format!(
                            "{}\n{ok_name} := errors.As({err_expr}, &{var})",
                            decl(&var)
                        ),
                        empty_non_nil: false,
                    }],
                });
            }
        }
    }

    // A type assertion sitting directly in an `if` condition. Ported for
    // fidelity; it needs the asserted type to be `bool`, which cannot also
    // implement `error`, so upstream's branch looks unreachable too.
    if let Some(NodeRef::IfStmt(_)) = parent {
        let var = generate_error_var_name("target", &base_type);
        return Some(SuggestedFix {
            message: FIX_MESSAGE.into(),
            text_edits: vec![TextEdit {
                pos: ta.x.pos().0 as u32,
                end: (ta.rparen.0 + 1) as u32,
                new_text: format!("{}\nif errors.As({err_expr}, &{var})", decl(&var)),
                empty_non_nil: false,
            }],
        });
    }

    // Standalone: wrap the assertion in an immediately-called function.
    let var = generate_error_var_name("target", &base_type);
    Some(SuggestedFix {
        message: FIX_MESSAGE.into(),
        text_edits: vec![TextEdit {
            // `TypeAssertExpr.Pos()` is `X.Pos()`, `End()` is `Rparen + 1`.
            pos: ta.x.pos().0 as u32,
            end: (ta.rparen.0 + 1) as u32,
            new_text: format!(
                "func() {target_type} {{\n\t{}\n\t_ = errors.As({err_expr}, &{var})\n\treturn {var}\n}}()",
                decl(&var)
            ),
            empty_non_nil: false,
        }],
    })
}

fn check_type_switch(
    pass: &Pass<'_>,
    ts: &TypeSwitchStmt,
    stack: &[NodeRef<'_>],
    pending: &mut Vec<Diagnostic>,
) {
    if in_error_is_method(stack, pass) {
        return;
    }
    // extract assert from assign
    let assert_x = match &*ts.assign {
        Stmt::ExprStmt(es) => match unparen(&es.x) {
            Expr::TypeAssertExpr(ta) => &ta.x,
            _ => return,
        },
        Stmt::AssignStmt(asgn) => match asgn.rhs.first().map(unparen) {
            Some(Expr::TypeAssertExpr(ta)) => &ta.x,
            _ => return,
        },
        _ => return,
    };
    if !is_error_type(pass, assert_x) {
        return;
    }
    // There is no "and some case must implement error" test upstream: the
    // switched value being an error is the whole condition. guff had one, and
    // it silenced two measured shapes — `case someNonErrorInterface:` and
    // `case nil:` — both of which upstream reports.
    pending.push(Diagnostic {
        // `typeAssert.Pos()` again: the error being switched on. For
        // `switch e := err.(type)` that is `err`, not the `switch` keyword.
        pos: assert_x.pos().0 as u32,
        message: "type switch on error will fail on wrapped errors. Use errors.As to check for specific errors"
            .into(),
        suggested_fixes: crate::errorlint_switch_fix::type_switch_fix(pass, ts, assert_x)
            .into_iter()
            .collect(),
        ..Diagnostic::default()
    });
}

/// `switchComparesNonNil`: a `default` clause (empty list) and `case nil` are
/// safe; anything else — including an identifier that is not `nil` — is not.
fn switch_compares_non_nil(sw: &SwitchStmt) -> bool {
    for stmt in &sw.body.list {
        let Stmt::CaseClause(CaseClause { list, .. }) = stmt else {
            continue;
        };
        for clause in list {
            if let Expr::Ident(id) = clause {
                if id.name == "nil" {
                    continue;
                }
            }
            return true;
        }
    }
    false
}

fn check_value_switch<'a>(
    pass: &Pass<'_>,
    opts: &ErrorlintOptions,
    idx: &LazyAllowIndex<'a>,
    sw: &'a SwitchStmt,
    stack: &[NodeRef<'_>],
    pending: &mut Vec<Diagnostic>,
) {
    let Some(tag) = sw.tag.as_ref() else {
        return;
    };
    if !is_error_type(pass, tag) {
        return;
    }
    if in_error_is_method(stack, pass) {
        return;
    }
    // Upstream keeps two questions apart, and they answer differently: *which*
    // clause is problematic (the first non-nil case the allowlist does not
    // exempt) and *whether* the switch compares against anything but `nil` at
    // all (purely syntactic, allowlist not consulted). The finding is reported
    // at the problematic clause's `case` keyword, not at the `switch`.
    let mut problematic: Option<u32> = None;
    'outer: for stmt in &sw.body.list {
        let Stmt::CaseClause(CaseClause { case, list, .. }) = stmt else {
            continue;
        };
        for e in list {
            if is_nil_ident(e) {
                continue;
            }
            if !is_allowed_error_comparison(pass, opts, idx, tag, e) {
                problematic = Some(case.0 as u32);
                break 'outer;
            }
        }
    }
    let Some(case_pos) = problematic else {
        return;
    };
    if !switch_compares_non_nil(sw) {
        return;
    }
    pending.push(Diagnostic {
        pos: case_pos,
        message: "switch on an error will fail on wrapped errors. Use errors.Is to check for specific errors"
            .into(),
        suggested_fixes: crate::errorlint_switch_fix::value_switch_fix(sw).into_iter().collect(),
        ..Diagnostic::default()
    });
}

/// One verb parsed out of a format string: the letter, its byte offset inside
/// the string literal's *contents*, and an explicit `[n]` argument index (`-1`
/// when the verb did not carry one).
///
/// Upstream's `printf.go` `verb`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Verb {
    format: String,
    format_offset: usize,
    index: i32,
}

/// Upstream's `printfParser`, transcribed.
///
/// It is not a correct printf parser and it is not trying to be — what it has
/// to be is the *same* parser, because which verbs it finds and where it says
/// they are decides both the finding and the byte the fix rewrites. Two of its
/// habits are worth naming, and both are pinned by the fixture:
///
/// - a flag it does not know ends the verb. `%-10v` parses as the verb `-`,
///   not `v`, and `-` is neither `w` nor `T`, so the call is still reported —
///   at the argument, with the fix aiming at the `-`.
/// - `%%` restarts the scan (`return pp.parseVerb()`), so an escaped percent
///   consumes no argument.
struct PrintfParser<'a> {
    str: &'a str,
    at: usize,
}

impl<'a> PrintfParser<'a> {
    fn new(s: &'a str) -> Self {
        PrintfParser { str: s, at: 0 }
    }

    /// `ParseAllVerbs`: every verb, or `None` if the string is malformed —
    /// upstream drops the whole call in that case.
    fn parse_all_verbs(&mut self) -> Option<Vec<Verb>> {
        let mut verbs = Vec::new();
        loop {
            match self.parse_verb() {
                ParseStep::Verb(v) => verbs.push(v),
                ParseStep::Eof => break,
                ParseStep::Err => return None,
            }
        }
        Some(verbs)
    }

    fn parse_verb(&mut self) -> ParseStep {
        // Recursion in upstream (`%%` restarts); a loop here, same effect.
        loop {
            if self.skip_to_percent().is_none() {
                return ParseStep::Eof;
            }
            if self.next() != Some('%') {
                return ParseStep::Err;
            }
            let mut index = -1i32;
            let mut restart = false;
            loop {
                match self.peek() {
                    Some('%') => {
                        self.next();
                        restart = true;
                    }
                    Some('+') | Some('#') => {
                        self.next();
                        continue;
                    }
                    Some('[') => match self.parse_index() {
                        Some(i) => index = i,
                        None => return ParseStep::Err,
                    },
                    Some(c) if c.is_ascii_digit() || c == '.' => self.parse_precision(),
                    None => return ParseStep::Eof,
                    _ => {}
                }
                break;
            }
            if restart {
                continue;
            }
            let format = match self.next() {
                Some(c) => c,
                None => '\0',
            };
            return ParseStep::Verb(Verb {
                format: format.to_string(),
                format_offset: self.at - 1,
                index,
            });
        }
    }

    fn parse_index(&mut self) -> Option<i32> {
        if self.next() != Some('[') {
            return None;
        }
        let end = self.str.find(']')?;
        let index = self.str[..end].parse::<i32>().ok()?;
        self.str = &self.str[end + 1..];
        self.at += end + 1;
        Some(index)
    }

    fn parse_precision(&mut self) {
        while let Some(r) = self.peek() {
            if !r.is_ascii_digit() && r != '.' {
                break;
            }
            self.next();
        }
    }

    fn skip_to_percent(&mut self) -> Option<()> {
        let i = self.str.find('%')?;
        self.str = &self.str[i..];
        self.at += i;
        Some(())
    }

    /// Upstream indexes bytes (`rune(pp.str[0])`), so a multi-byte rune is
    /// walked one byte at a time and the offsets stay byte offsets.
    fn peek(&self) -> Option<char> {
        self.str.as_bytes().first().map(|&b| b as char)
    }

    fn next(&mut self) -> Option<char> {
        let b = *self.str.as_bytes().first()?;
        self.str = &self.str[1..];
        self.at += 1;
        Some(b as char)
    }
}

enum ParseStep {
    Verb(Verb),
    Eof,
    Err,
}

/// `isFmtErrorfCallExpr`: is this a call of `fmt.Errorf`, named through a
/// selector?
fn is_fmt_errorf_call(pass: &Pass<'_>, call: &CallExpr) -> Option<()> {
    // "TODO: Support fmt.Errorf variable aliases?" — upstream needs a selector,
    // and `call.Fun.(*ast.SelectorExpr)` does not unparen: `(fmt.Errorf)(…)`
    // is not checked.
    let Expr::SelectorExpr(sel) = &*call.fun else {
        return None;
    };
    let info = pass.types_info()?;
    let obj = *info.uses.get(&sel.sel.id)?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    if obj.name(&artifacts.objects) != "Errorf" {
        return None;
    }
    let pkg = obj.pkg(&artifacts.objects)?;
    if artifacts.packages.get(pkg).name() != "fmt" {
        return None;
    }
    Some(())
}

/// `printfFormatStringVerbs`: the verbs of a call whose first argument is a
/// string literal. A format string that is not a literal is ignored, which is
/// why `fmt.Errorf(f, err)` is silent in both tools.
fn format_string_verbs(pass: &Pass<'_>, call: &CallExpr) -> Option<Vec<Verb>> {
    if call.args.len() <= 1 {
        return None;
    }
    let Expr::BasicLit(_) = &call.args[0] else {
        return None;
    };
    let info = pass.types_info()?;
    let tv = info.types.get(&call.args[0].id())?;
    // `constant.StringVal` yields bytes; the parser and the fix offsets are
    // byte offsets into them. A format string that is not valid UTF-8 is
    // dropped rather than repaired, because repairing it would move every
    // offset the fix depends on.
    let text = String::from_utf8(guff_constant::string_val(tv.val.as_ref()?)).ok()?;
    PrintfParser::new(&text).parse_all_verbs()
}

/// `LintFmtErrorfCalls`.
///
/// golangci-lint pins `errorf: true` and `errorf-multi: true` (its own
/// defaults, not the analyzer's — the analyzer ships `errorf` **off**), so the
/// `multiple_wraps` branch is the one every corpus run takes. Both are here
/// because the setting is readable from `linters.settings.errorlint`.
fn check_errorf(
    pass: &Pass<'_>,
    call: &CallExpr,
    multiple_wraps: bool,
    diags: &mut Vec<Diagnostic>,
) {
    const MSG: &str = "non-wrapping format verb for fmt.Errorf. Use `%w` to format errors";

    let Some(verbs) = format_string_verbs(pass, call) else {
        return;
    };
    let args = &call.args[1..];

    if !multiple_wraps {
        let mut wrap_count = 0;
        for (i, arg) in args.iter().enumerate() {
            let Some(verb) = verbs.get(i) else { break };
            let Some(t) = type_of(pass, arg) else { continue };
            if !implements_error(pass, t) {
                continue;
            }
            if verb.format == "w" {
                wrap_count += 1;
                if wrap_count > 1 {
                    diags.push(Diagnostic {
                        pos: arg.pos().0 as u32,
                        end: 0,
                        message: "only one %w verb is permitted per format string".into(),
                        suggested_fixes: Vec::new(),
                        ..Default::default()
                    });
                    break;
                }
            }
            if wrap_count == 0 {
                diags.push(Diagnostic {
                    pos: arg.pos().0 as u32,
                    end: 0,
                    message: MSG.into(),
                    suggested_fixes: Vec::new(),
                    ..Default::default()
                });
                break;
            }
        }
        return;
    }

    // One diagnostic per call, carrying one suggested fix per offending verb.
    let str_start = call.args[0].pos().0 as u32;
    let mut lint: Option<Diagnostic> = None;
    let mut arg_index: i32 = 0;
    for verb in &verbs {
        if verb.index != -1 {
            arg_index = verb.index;
        } else {
            arg_index += 1;
        }
        if verb.format == "w" || verb.format == "T" {
            continue;
        }
        if arg_index - 1 >= args.len() as i32 || arg_index - 1 < 0 {
            continue;
        }
        let arg = &args[(arg_index - 1) as usize];
        let Some(t) = type_of(pass, arg) else { continue };
        if !implements_error(pass, t) {
            continue;
        }
        let d = lint.get_or_insert_with(|| Diagnostic {
            pos: arg.pos().0 as u32,
            end: 0,
            message: MSG.into(),
            suggested_fixes: Vec::new(),
            ..Default::default()
        });
        let mut fix_message = "Use `%w` to format errors".to_string();
        if !d.suggested_fixes.is_empty() {
            fix_message = format!("{fix_message} ({})", d.suggested_fixes.len() + 1);
        }
        // `strStart` is the opening quote, so +1 lands on the first byte of the
        // string's contents and the verb letter is one past its offset.
        d.suggested_fixes.push(SuggestedFix {
            message: fix_message,
            text_edits: vec![TextEdit {
                pos: str_start + verb.format_offset as u32 + 1,
                end: str_start + verb.format_offset as u32 + 2,
                new_text: "w".into(),
                empty_non_nil: false,
            }],
        });
    }
    if let Some(d) = lint {
        diags.push(d);
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "errorlint requires inspect analyzer".to_string())?;

    let opts = pass
        .settings::<ErrorlintOptions>("errorlint")
        .cloned()
        .unwrap_or_default();

    let mut diags = Vec::new();
    let mut msgs = Vec::new();
    {
        let files = pass.files();
        let idx = LazyAllowIndex::new(files);
        for file in files {
            let mut stack = Vec::new();
            walk::preorder_stack(NodeRef::File(file), &mut stack, |n, stack| {
                match n {
                    NodeRef::BinaryExpr(be) if opts.comparison => {
                        check_comparison(pass, &opts, &idx, be, stack, &mut diags)
                    }
                    NodeRef::TypeAssertExpr(ta) if opts.asserts => {
                        check_type_assert(pass, ta, stack, &mut diags)
                    }
                    NodeRef::TypeSwitchStmt(ts) if opts.asserts => {
                        check_type_switch(pass, ts, stack, &mut msgs)
                    }
                    NodeRef::SwitchStmt(sw) if opts.comparison => {
                        check_value_switch(pass, &opts, &idx, sw, stack, &mut msgs)
                    }
                    // Upstream walks `info.Types` for expressions whose type is
                    // exactly `error`; every such expression that is a call is
                    // reached by this walk too, and a call whose type is not
                    // `error` is dropped by `fmt_errorf_call` anyway.
                    NodeRef::CallExpr(call) if opts.errorf => {
                        if is_fmt_errorf_call(pass, call).is_some() {
                            check_errorf(pass, call, opts.errorf_multi, &mut diags);
                        }
                    }
                    _ => {}
                }
                true
            });
        }
    }
    for d in diags {
        pass.report(d);
    }
    // The switch findings went out after the others before they carried a
    // fix; keep that order.
    for d in msgs {
        pass.report(d);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "errorlint",
        doc: "Linter for error wrapping issues (comparisons and type assertions)",
        url: "https://github.com/polyfloyd/go-errorlint",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}
