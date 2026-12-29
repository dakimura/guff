//! Shared helpers for revive rules.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use guff::ast::{
    BasicLit, CommentGroup, Decl, Expr, File, FuncDecl, Ident, SelectorExpr,
};
use guff::parser::{parse_file, Mode, COMMENTS_ONLY, SKIP_FUNC_BODIES, SKIP_STAMP_NODE_IDS};
use guff::position::FileSet;
use guff::scanner::comment_tokens;
use guff::token::Token;
use guff_analysis::Pass;
use guff_types::arena::TypeData;
use guff_types::basic::{BasicKind, IS_INTEGER};
use guff_types::TypeId;

use crate::names::to_lower;

/// Can revive's own type check see the package at `path`?
///
/// revive type-checks with `importer.Default()`, which reads gc export data.
/// Since golangci-lint 2.15.0 (`goutil.Env.Discover` keeps the `go env
/// GOROOT` it runs) the standard library resolves and nothing else does — not
/// another package of the same module, not a dependency. A package `go list`
/// put in this package's imports answers by its module (the standard library
/// has none); any other falls back to the import-path rule (no dot in the
/// first element) minus the main module's own prefix.
pub fn revive_can_import(pass: &Pass<'_>, path: &str) -> bool {
    let pkg = pass.pkg();
    if let Some(imp) = pkg.imports.get(path) {
        return imp.module.is_none();
    }
    if let Some(m) = &pkg.module {
        if path == m.path || path.starts_with(&format!("{}/", m.path)) {
            return false;
        }
    }
    let first = path.split('/').next().unwrap_or(path);
    !first.is_empty() && !first.contains('.')
}

pub fn unparen<'a>(expr: &'a Expr) -> &'a Expr {
    match expr {
        Expr::ParenExpr(p) => unparen(&p.x),
        other => other,
    }
}

pub fn is_blank(ident: &Ident) -> bool {
    ident.name == "_"
}

/// `astutils.IsPkgDotName`. Parentheses are not looked through, here or in
/// [`is_ident`]: upstream asserts on the node it is given.
pub fn is_pkg_dot_name(fun: &Expr, pkg: &str, name: &str) -> bool {
    let Expr::SelectorExpr(SelectorExpr { x, sel, .. }) = fun else {
        return false;
    };
    is_ident(x, pkg) && sel.name == name
}

pub fn type_of(pass: &Pass<'_>, expr: &Expr) -> Option<TypeId> {
    let info = pass.types_info()?;
    if let Some(tv) = info.types.get(&expr.id()) {
        return Some(tv.typ);
    }
    let Expr::Ident(id) = expr else {
        return None;
    };
    let obj = match info.defs.get(&id.id) {
        Some(Some(obj)) => *obj,
        _ => *info.uses.get(&id.id)?,
    };
    obj.typ(&pass.pkg().type_artifacts.as_ref()?.objects)
}

pub fn is_duration_type(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let s = guff_types::typestring::type_string(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        typ,
        None,
    );
    s == "time.Duration" || s == "*time.Duration"
}

/// Port of upstream `internal/typeparams.ReceiverType`: the receiver's type
/// name **without** the `*` and **without** the type arguments, or the literal
/// `"invalid-type"` for anything else.
///
/// The two omissions are load-bearing. `exported` and `receiver-naming` put
/// this string in their messages (`exported method Plain.Method …`, never
/// `*Plain.Method`), `exported` asks `ast.IsExported` of it to decide whether a
/// private receiver skips the rule, and `Sortable()` keys its Len/Less/Swap
/// table by it — so a value receiver and a pointer receiver on the same type
/// have to land on the same key.
///
/// Upstream matches on the bare node, so a parenthesized receiver
/// (`func (t (*T)) M()`, which `go vet` accepts) falls through to
/// `"invalid-type"`; not unwrapping the parens here is deliberate.
pub fn receiver_type_key(recv_ty: &Expr) -> String {
    let stripped = match recv_ty {
        Expr::StarExpr(star) => star.x.as_ref(),
        other => other,
    };
    let unpacked = match stripped {
        Expr::IndexExpr(ix) => ix.x.as_ref(),
        Expr::IndexListExpr(ix) => ix.x.as_ref(),
        other => other,
    };
    match unpacked {
        Expr::Ident(id) => id.name.clone(),
        _ => "invalid-type".to_string(),
    }
}

/// Port of upstream `rule.getStructName` (confusing-naming), which is *not*
/// `typeparams.ReceiverType`: it falls back to `"_"` — the same key it uses for
/// package-level functions — and it unpacks `IndexExpr` but **not**
/// `IndexListExpr`, so a method on a two-parameter generic type
/// (`func (p *Pair[K, V]) M()`) is filed with the package-level functions.
pub fn confusing_naming_holder(recv_ty: &Expr) -> String {
    let unpacked = match recv_ty {
        Expr::StarExpr(star) => match star.x.as_ref() {
            Expr::IndexExpr(ix) => ix.x.as_ref(),
            other => other,
        },
        Expr::IndexExpr(ix) => ix.x.as_ref(),
        other => other,
    };
    match unpacked {
        Expr::Ident(id) => id.name.clone(),
        _ => "_".to_string(),
    }
}

/// `astutils.IsIdent`.
pub fn is_ident(expr: &Expr, name: &str) -> bool {
    matches!(expr, Expr::Ident(Ident { name: n, .. }) if n == name)
}

pub fn is_blank_ident(expr: &Expr) -> bool {
    matches!(expr, Expr::Ident(id) if is_blank(id))
}

pub fn is_pkg_dot_type(expr: &Expr, pkg: &str, name: &str) -> bool {
    is_pkg_dot_name(expr, pkg, name)
}

/// revive's `lint.File.IsTest`, which is a **filename** check:
///
/// ```go
/// func (f *File) IsTest() bool { return strings.HasSuffix(f.Name, "_test.go") }
/// ```
///
/// Not the package name. `foo_test.go` declaring `package foo` — the ordinary
/// internal test file — is a test file to every rule that asks, and `foo.go`
/// declaring `package foo_test` is none. Asking the package name goes wrong both
/// ways: rules that *skip* test files stopped skipping (unsecure-url-scheme,
/// deep-exit), and a rule that only *runs* on them stopped running
/// (redundant-test-main-exit).
pub fn file_is_test(pass: &Pass<'_>, file: &guff::ast::File) -> bool {
    let Some(ft) = pass.fset().file(file.pos()) else {
        return false;
    };
    Path::new(ft.name())
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|name| name.ends_with("_test.go"))
}

/// The package half of `lint.File.IsImportable`; the other is [`file_is_test`].
pub fn is_importable_package(pkg_name: &str) -> bool {
    pkg_name != "main"
}

pub fn first_comment_line(doc: Option<&guff::ast::CommentGroup>) -> String {
    let Some(doc) = doc else {
        return String::new();
    };
    for line in doc.text().lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("Deprecated: ") {
            break;
        }
        return line.to_string();
    }
    String::new()
}

/// `strings.HasPrefix(strings.ToLower(s), strings.ToLower(prefix))`.
pub fn has_prefix_insensitive(s: &str, prefix: &str) -> bool {
    let mut s = s.chars().map(to_lower);
    prefix.chars().all(|p| s.next() == Some(to_lower(p)))
}

/// Render `typ` the way a revive message does.
///
/// Upstream formats types with `%s`, i.e. `types.Type.String()`. Its packages
/// were type-checked by revive itself with the package *name* as the import
/// path (`lint.Package.TypeCheck` hands `config.Check` the name off the first
/// file), so the qualifier a user sees is `revivetest.unexported`, never the
/// module-relative `example.com/…/revivetest.unexported` that guff's real
/// import paths would otherwise produce.
pub fn type_string(pass: &Pass<'_>, typ: TypeId) -> String {
    pass.pkg()
        .type_artifacts
        .as_ref()
        .map(|a| {
            let qf = |pkg: guff_types::PackageId,
                      parena: &guff_types::arena::PackageArena|
             -> String { parena.get(pkg).name().to_string() };
            guff_types::typestring::type_string(
                &a.types,
                &a.objects,
                &a.packages,
                typ,
                Some(&qf),
            )
        })
        .unwrap_or_else(|| "<type>".into())
}

pub fn is_error_ident_type(expr: &Expr) -> bool {
    is_ident(expr, "error")
}

pub fn is_interface_type_expr(expr: &Expr) -> bool {
    matches!(expr, Expr::InterfaceType(_))
}

pub fn is_named_type(pass: &Pass<'_>, typ: TypeId, pkg: &str, name: &str) -> bool {
    type_string(pass, typ) == format!("{pkg}.{name}")
}

pub fn is_string_type(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    matches!(
        artifacts.types.get(typ.underlying(&artifacts.types)),
        TypeData::Basic(b) if b.kind() == BasicKind::String
    )
}

pub fn is_integer_type(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let TypeData::Basic(b) = artifacts.types.get(typ.underlying(&artifacts.types)) else {
        return false;
    };
    if !b.info().contains(IS_INTEGER) {
        return false;
    }
    !matches!(
        b.kind(),
        BasicKind::Uint8 | BasicKind::Int32 | BasicKind::UntypedRune
    )
}

/// `regexp.Compile` of a pattern out of the settings, matching as Go does.
///
/// `None` is a pattern Go refuses, which the settings check has reported, or one
/// that is too large for the `regex` crate, which nothing reports.
pub fn go_regex(pattern: &str) -> Option<GoRegex> {
    let regex = guff_analysis::regex_cache::cached_go_regex(pattern).ok()?;
    Some(GoRegex { regex, source: pattern.to_string() })
}

/// A compiled [`go_regex`], which prints as it was written.
#[derive(Clone, Debug)]
pub struct GoRegex {
    regex: regex::Regex,
    source: String,
}

impl GoRegex {
    pub fn is_match(&self, text: &str) -> bool {
        self.regex.is_match(text)
    }

    /// `Regexp.FindString`, with `None` for no match.
    pub fn find<'t>(&self, text: &'t str) -> Option<regex::Match<'t>> {
        self.regex.find(text)
    }

    /// `Regexp.String`.
    pub fn as_str(&self) -> &str {
        &self.source
    }
}

pub fn basic_lit_string_value(lit: &BasicLit) -> Option<&str> {
    if lit.kind != Some(Token::STRING) {
        return None;
    }
    let raw = lit.value.as_str();
    if raw.len() < 2 {
        return None;
    }
    Some(&raw[1..raw.len() - 1])
}

pub fn imports_package(pass: &Pass<'_>, import_path: &str) -> bool {
    if pass.pkg().imports.contains_key(import_path) {
        return true;
    }
    for file in pass.files() {
        for decl in &file.decls {
            let guff::ast::Decl::GenDecl(g) = decl else {
                continue;
            };
            if g.tok != Some(Token::IMPORT) {
                continue;
            }
            for spec in &g.specs {
                let guff::ast::Spec::ImportSpec(is) = spec else {
                    continue;
                };
                if is.path.value.trim_matches('"') == import_path {
                    return true;
                }
            }
        }
    }
    false
}

/// A `PARSE_COMMENTS` reparse of one file, in its own private [`FileSet`].
///
/// Positions belong to `fset`, not to `pass.fset()`. Line numbers agree because
/// the bytes are the same, but a `Pos` does not: to report at one of these, map
/// it with [`map_reparsed_pos`].
pub struct Reparsed {
    pub fset: Arc<FileSet>,
    pub file: File,
}

thread_local! {
    /// Reparses for the package currently being linted, keyed by path.
    static REPARSE_CACHE: RefCell<HashMap<PathBuf, Option<Arc<Reparsed>>>> =
        RefCell::new(HashMap::new());
    /// [`reparse_decls_with_comments`] results, keyed by path. Kept apart from
    /// `REPARSE_CACHE` so a rule that reads body comments never gets one.
    static DECL_REPARSE_CACHE: RefCell<HashMap<PathBuf, Option<Arc<Reparsed>>>> =
        RefCell::new(HashMap::new());
}

/// The mode of [`reparse_decls_with_comments`]: comments, but function bodies
/// skipped byte by byte (PERF_TASKS_V9 §V9-51, as godot's `DECL_SCOPE_MODE`
/// and gocritic's `DECL_REPARSE_MODE`). Docs of top-level declarations, their
/// specs and fields come out the same, and the next declaration's doc group is
/// still formed after the body's `}` token. Comments *inside* a body are not
/// in `File.comments`, and no node id is stamped.
const DECL_REPARSE_MODE: Mode =
    Mode(COMMENTS_ONLY.0 | SKIP_FUNC_BODIES.0 | SKIP_STAMP_NODE_IDS.0);

/// Like [`reparse_with_comments`], for a rule that reads only declaration-level
/// comments (docs of top-level declarations, specs and fields) and never a
/// node id: the reparse skips function bodies.
///
/// The body skipper does not register a `//line` or `/*line` directive inside
/// a body, so a position after one would land on another line; such a file
/// takes the full reparse. A full reparse already in the cache is reused (it
/// is a superset).
pub fn reparse_decls_with_comments(path: &Path, cached: Option<&[u8]>) -> Option<Arc<Reparsed>> {
    if let Some(hit) = REPARSE_CACHE.with(|c| c.borrow().get(path).cloned()) {
        return hit;
    }
    if let Some(hit) = DECL_REPARSE_CACHE.with(|c| c.borrow().get(path).cloned()) {
        return hit;
    }
    let owned;
    let src: &[u8] = if let Some(b) = cached {
        b
    } else {
        match fs::read(path) {
            Ok(b) => {
                owned = b;
                &owned
            }
            Err(_) => return reparse_with_comments(path, None),
        }
    };
    if has_line_directive(src) {
        return reparse_with_comments(path, Some(src));
    }
    let parsed = parse_with_mode(path, Some(src), DECL_REPARSE_MODE).map(Arc::new);
    DECL_REPARSE_CACHE.with(|c| {
        c.borrow_mut().insert(path.to_path_buf(), parsed.clone());
    });
    parsed
}

/// Whether `src` may hold a `//line` or `/*line` directive (godot's
/// `bodies_are_invisible` test: a byte search, so a match in a string literal
/// only costs the full reparse).
fn has_line_directive(src: &[u8]) -> bool {
    memchr::memmem::find(src, b"//line ").is_some() || memchr::memmem::find(src, b"/*line ").is_some()
}

/// `astutils.IsCgoExported` for the functions of one file: the names a
/// `//export` line of their own doc comment exports to C.
///
/// The analysis load keeps no comments, so the answer takes a reparse; it is
/// made on the first question, and only for a file with `//export ` in it.
#[derive(Default)]
pub struct CgoExports {
    /// Name positions, in the pass's position space.
    names: Option<HashSet<u32>>,
}

impl CgoExports {
    /// Whether the naming rules leave the name of `f` alone: exported to C, but
    /// not exported in the Go API. `file` is the file of the pass `f` is in.
    pub fn exempts(&mut self, pass: &Pass<'_>, file: &File, f: &FuncDecl) -> bool {
        if f.recv.is_some() || guff::token::is_exported(&f.name.name) {
            return false;
        }
        self.names
            .get_or_insert_with(|| cgo_exported_names(pass, file).unwrap_or_default())
            .contains(&(f.name.name_pos.0 as u32))
    }
}

fn cgo_exported_names(pass: &Pass<'_>, file: &File) -> Option<HashSet<u32>> {
    let pkg = pass.pkg();
    let index = pass.files().iter().position(|f| std::ptr::eq(f, file))?;
    let path = pkg.compiled_go_files.get(index)?;
    let owned;
    let src: &[u8] = match pkg.source_bytes(index) {
        Some(b) => b,
        None => {
            owned = fs::read(path).ok()?;
            &owned
        }
    };
    memchr::memmem::find(src, b"//export ")?;
    let reparsed = reparse_decls_with_comments(path, Some(src))?;
    let mut names = HashSet::new();
    for decl in &reparsed.file.decls {
        let Decl::FuncDecl(f) = decl else {
            continue;
        };
        if f.recv.is_none() && f.doc.as_ref().is_some_and(|doc| exports(doc, &f.name.name)) {
            names.extend(map_reparsed_pos(pass, file, &reparsed.fset, f.name.name_pos.0));
        }
    }
    Some(names)
}

/// `(?m)^//export <name>$` in the text of one comment: a whole line, which in a
/// block comment may be any of its lines.
fn exports(doc: &CommentGroup, name: &str) -> bool {
    doc.list
        .iter()
        .any(|c| c.text.split('\n').any(|line| line.strip_prefix("//export ") == Some(name)))
}

/// Re-parse `path` with `PARSE_COMMENTS`, reusing the result within a package.
///
/// The analysis load runs with `Mode::NONE`, so the shared AST keeps only the
/// comments the parser attaches as docs — a comment inside a function body is
/// simply not there. Six rules need a reparse to see them (package-comments,
/// blank-imports, exported, comments-density, empty-lines, comment-spacings;
/// comments-density and empty-lines now scan instead, PERF_TASKS_V9 §V9-104)
/// and each one that forgot silently under-reported.
///
/// They used to hold a private copy of this function each, so enabling *n* of
/// them parsed every file *n* times. Measured on prometheus `./...`, the
/// reparse for comment-spacings alone cost ~0.06s of a ~1.8s run; the cache
/// pays that once no matter how many rules ask.
pub fn reparse_with_comments(path: &Path, cached: Option<&[u8]>) -> Option<Arc<Reparsed>> {
    if let Some(hit) = REPARSE_CACHE.with(|c| c.borrow().get(path).cloned()) {
        return hit;
    }
    let parsed = parse_with_comments(path, cached).map(Arc::new);
    REPARSE_CACHE.with(|c| {
        c.borrow_mut().insert(path.to_path_buf(), parsed.clone());
    });
    parsed
}

fn parse_with_comments(path: &Path, cached: Option<&[u8]>) -> Option<Reparsed> {
    parse_with_mode(path, cached, COMMENTS_ONLY)
}

fn parse_with_mode(path: &Path, cached: Option<&[u8]>, mode: Mode) -> Option<Reparsed> {
    let owned;
    let src: &[u8] = if let Some(b) = cached {
        b
    } else {
        owned = fs::read(path).ok()?;
        &owned
    };
    let name = path.file_name()?.to_str()?;
    let fset = FileSet::new();
    let file = parse_file(&fset, name, src, mode).ok()?;
    Some(Reparsed { fset, file })
}

/// Drop the reparse cache. Called around each revive run so the ASTs of a
/// finished package do not outlive it.
pub fn clear_reparse_cache() {
    REPARSE_CACHE.with(|c| c.borrow_mut().clear());
    DECL_REPARSE_CACHE.with(|c| c.borrow_mut().clear());
}

/// One comment, with its position already in `pass.fset()`.
pub struct ScannedComment {
    pub pos: u32,
    pub text: String,
}

/// Every comment in file `index`, obtained by scanning rather than parsing.
///
/// A rule that only reads comment *text* does not need an AST, and building one
/// is most of the cost: on prometheus `./...` the full `PARSE_COMMENTS` reparse
/// this replaces cost ~0.06s of a ~1.9s run. The scanner walks the bytes once
/// and allocates only the comments themselves.
///
/// Comments arrive in source order, matching the order upstream sees when it
/// walks `file.AST.Comments`.
pub fn scan_comments(pass: &Pass<'_>, index: usize) -> Option<Vec<ScannedComment>> {
    let pkg = pass.pkg();
    let path = pkg.compiled_go_files.get(index)?;
    let owned;
    let src: &[u8] = match pkg.source_bytes(index) {
        Some(b) => b,
        None => {
            owned = fs::read(path).ok()?;
            &owned
        }
    };

    // Only the comment tokens (PERF_TASKS_V9 §V9-101), at byte offsets that
    // convert into the pass's position space.
    let target = pass.fset().file(pass.files().get(index)?.pos())?;
    let mut out = Vec::new();
    for c in comment_tokens(None, src) {
        let offset = c.offset as i64;
        if offset > target.size() {
            continue;
        }
        out.push(ScannedComment { pos: target.pos(offset).0 as u32, text: c.text });
    }
    Some(out)
}

/// [`scan_comments`], grouped as go/parser groups them into `ast.CommentGroup`s:
/// a blank line or any token ends a group, and a comment trailing code on its
/// line starts a group of its own that only takes comments on that line.
pub fn scan_comment_groups(pass: &Pass<'_>, index: usize) -> Option<Vec<Vec<ScannedComment>>> {
    let pkg = pass.pkg();
    let path = pkg.compiled_go_files.get(index)?;
    let owned;
    let src: &[u8] = match pkg.source_bytes(index) {
        Some(b) => b,
        None => {
            owned = fs::read(path).ok()?;
            &owned
        }
    };
    let scratch = FileSet::new();
    let sfile = scratch.add_file(path.file_name()?.to_str()?, scratch.base(), src.len() as i64);
    let target = pass.fset().file(pass.files().get(index)?.pos())?;
    let line = |offset: usize| sfile.position_for(sfile.pos(offset as i64), false).line;
    let mut groups: Vec<Vec<ScannedComment>> = Vec::new();
    let mut trailing = false; // the last group started after code on its line
    let mut last_end_line = 0i64;
    let mut last: Option<usize> = None; // offset of the previous comment
    for c in comment_tokens(Some(&sfile), src) {
        let offset = c.offset as i64;
        if offset > target.size() {
            continue;
        }
        // The last group can still grow when no token came after its last
        // comment.
        let open = last.is_some_and(|l| c.prev_tok.is_none_or(|p| p < l));
        let start = line(c.offset);
        let end = start + c.text.matches('\n').count() as i64;
        let joins = open && if trailing { start == last_end_line } else { start <= last_end_line + 1 };
        if !joins {
            groups.push(Vec::new());
            trailing = c.prev_tok.map_or(0, line) == start;
        }
        groups.last_mut()?.push(ScannedComment { pos: target.pos(offset).0 as u32, text: c.text });
        last = Some(c.offset);
        last_end_line = end;
    }
    Some(groups)
}

/// The Go language version the rules are gated on (`run.go`, else the
/// module's), as `(major, minor)`; `None` when neither is known.
pub fn go_lang_version(pass: &Pass<'_>) -> Option<(u32, u32)> {
    let configured = crate::config::configured_go_version(pass);
    let module = pass
        .pkg()
        .module
        .as_ref()
        .map(|m| m.go_version.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let version = configured.filter(|s| !s.trim().is_empty()).or(module)?;
    Some(parse_go_version(&version))
}

/// Translate a position from a [`reparse_with_comments`] `FileSet` into the
/// pass's, so a comment found only in the reparse can still be reported.
///
/// Both parses cover the same bytes, so the byte offset is the bridge; the
/// `Pos` values themselves belong to different `FileSet`s and are not
/// comparable. `file` is the pass's AST for the same file.
pub fn map_reparsed_pos(
    pass: &Pass<'_>,
    file: &File,
    reparsed_fset: &FileSet,
    pos: i64,
) -> Option<u32> {
    let from = reparsed_fset.file(guff::position::Pos(pos))?;
    let to = pass.fset().file(file.pos())?;
    let offset = from.offset(guff::position::Pos(pos));
    if offset < 0 || offset > to.size() {
        return None;
    }
    Some(to.pos(offset).0 as u32)
}

pub fn line_of(pass: &Pass<'_>, pos: i64) -> usize {
    pass.fset()
        .position(guff::position::Pos(pos))
        .line
        .max(0) as usize
}

/// Returns true when the configured Go version is at least `major.minor`, or
/// unknown.
///
/// golangci-lint hands revive a version rather than letting it read the module:
/// the loader copies `run.go` into `Settings.Revive.Go`, and revive's
/// `IsAtLeastGoVersion` answers from that. So a config can move
/// `range-val-in-closure` and the other version-gated rules without touching
/// the go directive the toolchain compiles against. Only when `run.go` is unset
/// does the module's own version decide — which is also what the loader does
/// (it detects the version and then assigns it just the same).
pub fn go_version_at_least(pass: &Pass<'_>, major: u32, minor: u32) -> bool {
    let configured = crate::config::configured_go_version(pass);
    let module = pass
        .pkg()
        .module
        .as_ref()
        .map(|m| m.go_version.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let Some(version) = configured.filter(|s| !s.trim().is_empty()).or(module) else {
        return true;
    };
    let (maj, min) = parse_go_version(&version);
    maj > major || (maj == major && min >= minor)
}

fn parse_go_version(version: &str) -> (u32, u32) {
    let stripped = version.strip_prefix("go").unwrap_or(version);
    let mut parts = stripped.split('.');
    let major = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let minor = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    (major, minor)
}

/// revive's `gofmt` (`rule/utils.go`) and `file.Render` (`lint/file.go`) —
/// both are `printer.Fprint`, so this is `go/printer` and not an
/// approximation.
///
/// It reaches the *message* of `var-declaration` and
/// `enforce-repeated-arg-type-style`, and the allow-list comparison of
/// `context-as-argument`. The hand-rolled walker this replaced answered
/// `"<type>"` for map, chan, func, variadic and generic types, and collapsed a
/// non-empty `interface{ ... }` to `interface{}`.
pub fn render_node(pass: &Pass<'_>, e: &Expr) -> String {
    guff_analysis::code::node_text(pass, e).unwrap_or_default()
}

/// Start of an import spec: the local name when the import has one (`.`, `_`,
/// or an alias), the path otherwise.
///
/// This is `ast.ImportSpec.Pos()`, the node every upstream import rule attaches
/// its failure to. Reporting the path instead puts the caret two columns right
/// of where golangci-lint points for `import _ "os"`.
pub fn import_spec_pos(imp: &guff::ast::ImportSpec) -> u32 {
    imp.name
        .as_ref()
        .map(|n| n.name_pos.0)
        .unwrap_or(imp.path.pos().0) as u32
}

/// The lines a Go `bufio.Scanner` yields, and whether it got to the end: it
/// gives up at a line that does not fit its 64 KiB buffer with the newline.
pub fn scanned_lines(src: &[u8]) -> (Vec<&[u8]>, bool) {
    let mut lines = Vec::new();
    let mut rest = src;
    while !rest.is_empty() {
        let end = memchr::memchr(b'\n', rest);
        let line = &rest[..end.unwrap_or(rest.len())];
        if line.len() >= 1 << 16 {
            return (lines, false);
        }
        lines.push(line.strip_suffix(b"\r").unwrap_or(line));
        rest = &rest[end.map_or(rest.len(), |i| i + 1)..];
    }
    (lines, true)
}

/// The text of the line holding `pos`, without its newline.
///
/// Port of revive's `srcLine`. Rules that build a `Failure::replacement_line`
/// work on the line as written rather than on the AST — upstream reassembles it
/// with a regex — so this has to be the bytes on disk, not a re-render.
pub fn src_line_at(pass: &Pass<'_>, pos: u32) -> Option<String> {
    let idx = pass
        .files()
        .iter()
        .position(|f| f.file_start.0 as u32 <= pos && pos < f.file_end.0 as u32)?;
    // `source_bytes` then the file on disk, the same fallback the other
    // source-reading rules here use: a package loaded without retained bytes
    // still has its paths, and a rule that answered `None` there would report
    // without a fix for reasons that have nothing to do with the code.
    let pkg = pass.pkg();
    let owned;
    let src: &[u8] = match pkg.source_bytes(idx) {
        Some(b) => b,
        None => {
            owned = fs::read(pkg.compiled_go_files.get(idx)?).ok()?;
            &owned
        }
    };
    let off = usize::try_from(i64::from(pos) - pass.files()[idx].file_start.0).ok()?;
    if off > src.len() {
        return None;
    }
    let start = src[..off]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1);
    let end = src[off..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(src.len(), |i| off + i);
    String::from_utf8(src[start..end].to_vec()).ok()
}

/// `ident.Obj` as go/parser's per-file resolver sets it, identified by the
/// position of the declaration. `None` is nil: a package name, a predeclared
/// identifier, or anything declared in another file of the package.
///
/// Read off the type checker (guff's lint inputs do not carry `Obj`), so it is
/// meaningful only where the resolver resolves at all: not for the selected
/// name of a selector, nor for a composite literal's keys.
pub fn parser_obj(pass: &Pass<'_>, file: &guff::ast::File, id: &Ident) -> Option<i64> {
    let info = pass.types_info()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    // Only a declaration gives the blank identifier an object.
    if id.name == "_" && !info.defs.contains_key(&id.id) {
        return None;
    }
    let obj = match info.defs.get(&id.id) {
        Some(Some(obj)) => *obj,
        // The symbolic variable of `switch x := y.(type)`: go/types gives each
        // clause its own object, positioned at `x`.
        Some(None) => return Some(id.name_pos.0),
        None => match info.uses.get(&id.id) {
            Some(obj) => *obj,
            None => return Some(id.name_pos.0),
        },
    };
    if matches!(
        artifacts.objects.get(obj),
        guff_types::arena::ObjectData::PkgName(_)
    ) {
        return None;
    }
    let pos = i64::from(obj.pos(&artifacts.objects));
    (file.file_start.0..=file.file_end.0).contains(&pos).then_some(pos)
}

/// [`parser_obj`] of the key `T{x: 1}` gives a composite literal: go/parser
/// resolves it as a name in scope, also where `x` is a field of `T`.
pub fn parser_key_obj(pass: &Pass<'_>, file: &guff::ast::File, id: &Ident) -> Option<i64> {
    let pos = name_in_scope(pass, id)?;
    (file.file_start.0..=file.file_end.0).contains(&pos).then_some(pos)
}

/// The position of the variable, constant, type or function `id`'s name stands
/// for where it is written.
fn name_in_scope(pass: &Pass<'_>, id: &Ident) -> Option<i64> {
    use guff_types::scope;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let pos = id.name_pos.0 as u32;
    let package = artifacts.packages.get(artifacts.type_pkg).scope();
    let inner = scope::innermost(&artifacts.scopes, package, pos)?;
    let (_, obj) =
        scope::lookup_parent(&artifacts.scopes, &artifacts.objects, inner, &id.name, pos)?;
    let package_name = matches!(
        artifacts.objects.get(obj),
        guff_types::arena::ObjectData::PkgName(_)
    );
    (!package_name).then(|| i64::from(obj.pos(&artifacts.objects)))
}

/// The label a statement declares or jumps to.
pub fn label_of(n: guff::walk::NodeRef<'_>) -> Option<&Ident> {
    match n {
        guff::walk::NodeRef::LabeledStmt(s) => Some(&s.label),
        guff::walk::NodeRef::BranchStmt(s) => s.label.as_ref(),
        _ => None,
    }
}

/// Whether an identifier has the `ast.Object` of the declaration at a given
/// position, as go/parser resolves it, for a walk over a body.
///
/// Ask only about identifiers of the right name. What the type checker did not
/// record counts as a use: go/parser needs no types to resolve a name.
pub struct NamedUse<'a> {
    pass: &'a Pass<'a>,
    /// Keys of composite literals seen so far. go/parser resolves `T{x: 1}`'s
    /// `x` like any other name, so a parameter `x` is used there even when the
    /// key is a field.
    keys: std::collections::HashSet<u32>,
    /// Labels, which the type checker does not record.
    labels: std::collections::HashSet<u32>,
}

impl<'a> NamedUse<'a> {
    pub fn new(pass: &'a Pass<'a>) -> Self {
        Self {
            pass,
            keys: Default::default(),
            labels: Default::default(),
        }
    }

    pub fn enter(&mut self, n: Option<guff::walk::NodeRef<'_>>) {
        let lit = match n {
            Some(guff::walk::NodeRef::CompositeLit(lit)) => lit,
            Some(n) => {
                self.labels.extend(label_of(n).map(|id| id.id));
                return;
            }
            None => return,
        };
        for elt in &lit.elts {
            if let Expr::KeyValueExpr(kv) = elt {
                if let Expr::Ident(id) = kv.key.as_ref() {
                    self.keys.insert(id.id);
                }
            }
        }
    }

    pub fn is(&self, id: &Ident, decl: i64) -> bool {
        let (Some(info), Some(artifacts)) =
            (self.pass.types_info(), self.pass.pkg().type_artifacts.as_ref())
        else {
            return true;
        };
        if info.defs.contains_key(&id.id) || self.labels.contains(&id.id) {
            return false;
        }
        let Some(obj) = info.uses.get(&id.id) else {
            return true;
        };
        i64::from(obj.pos(&artifacts.objects)) == decl
            || self.keys.contains(&id.id) && name_in_scope(self.pass, id) == Some(decl)
    }
}
