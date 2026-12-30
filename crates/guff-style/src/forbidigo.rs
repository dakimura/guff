//! Port of [`github.com/ashanbrown/forbidigo`](https://github.com/ashanbrown/forbidigo)
//! (golangci-lint wrapper in `pkg/golinters/forbidigo`).
//!
//! Forbids identifiers matching configured regexp patterns. Default patterns
//! match `fmt.Print*` / builtin `print` / `println`.
//!
//! golangci-lint always ignores `//permit` (prefer `//nolint`). `analyze-types`
//! resolves the text a pattern is matched against (`expandMatchText`) as well
//! as the package the `pkg` filter sees.

use std::cell::OnceCell;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use guff::ast::{
    Decl, Expr, Field, FieldList, File, FuncDecl, FuncType, GenDecl, Ident, Spec, Stmt, TypeSpec,
    ValueSpec,
};
use guff::position::Pos;
use guff::token::Token;
use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_types::alias::unalias_readonly;
use guff_types::arena::{ObjectData, TypeData};
use guff_gostd::regexp::{NodeId, Regexp};
use guff_types::{PackageId, TypeId};
use regex::{Regex, RegexSet, RegexSetBuilder};

use crate::options::{ForbidigoOptions, ForbidigoPattern};

/// Upstream default when `forbid` is empty.
const DEFAULT_PATTERN: &str = r"^(fmt\.Print(|f|ln)|print|println)$";

/// `extractComment`: the message written into the pattern, `(# use log)?`.
///
/// Upstream prints each subexpression of the parsed pattern, and takes the first
/// that starts with `#`. So the message ends where the text stops being literal:
/// `(# use log.Print)?` says `use log`.
fn extract_comment(re: &Regexp<'_>, node: NodeId) -> String {
    for &sub in re.sub(node) {
        if let Some(comment) = re.string(sub).strip_prefix('#') {
            return comment.trim().to_string();
        }
        let comment = extract_comment(re, sub);
        if !comment.is_empty() {
            return comment;
        }
    }
    String::new()
}

struct CompiledPattern {
    re: Regex,
    pkg_re: Option<Regex>,
    pattern: String,
    msg: String,
}

impl CompiledPattern {
    fn compile(p: &ForbidigoPattern) -> Option<Self> {
        let re = guff_analysis::regex_cache::cached_go_regex(&p.pattern).ok()?;
        let pkg_re = if p.pkg.is_empty() {
            None
        } else {
            Some(guff_analysis::regex_cache::cached_go_regex(&p.pkg).ok()?)
        };
        // A comment in the pattern wins over `msg`.
        let msg = Regexp::parse(&p.pattern)
            .map(|re| extract_comment(&re, re.root()))
            .filter(|comment| !comment.is_empty())
            .unwrap_or_else(|| p.msg.clone());
        Some(Self {
            re,
            pkg_re,
            pattern: p.pattern.clone(),
            msg,
        })
    }
}

/// Settings and what [`compile_patterns`] makes of them.
struct Configured {
    opts: ForbidigoOptions,
    patterns: Vec<CompiledPattern>,
    /// Every pattern at once, to turn a text away with one search. `None` when
    /// there is only one pattern, or when the set does not build; each pattern
    /// is then asked on its own.
    any: Option<RegexSet>,
}

impl Configured {
    fn new(opts: &ForbidigoOptions) -> Self {
        let patterns = compile_patterns(opts);
        let any = (patterns.len() > 1)
            .then(|| {
                RegexSetBuilder::new(patterns.iter().map(|p| p.re.as_str()))
                    // The default limit is per program, and the set is one
                    // program made of patterns that each passed it.
                    .size_limit(patterns.len().saturating_mul(10 << 20))
                    .build()
                    .ok()
            })
            .flatten();
        Self {
            opts: opts.clone(),
            patterns,
            any,
        }
    }
}

/// The entry for `opts`, compiled once per process as golangci does (`New`
/// builds the linter once, before any package runs).
///
/// Looked up by value, so callers with different settings in one process never
/// see each other's patterns. A run has one configuration.
fn configured(opts: &ForbidigoOptions) -> Arc<Configured> {
    static CONFIGURED: Mutex<Vec<Arc<Configured>>> = Mutex::new(Vec::new());
    let mut all = CONFIGURED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(c) = all.iter().find(|c| c.opts == *opts) {
        return Arc::clone(c);
    }
    let c = Arc::new(Configured::new(opts));
    all.push(Arc::clone(&c));
    c
}

/// One package's view of the patterns.
///
/// The regexes are asked about every identifier, so each package searches with
/// clones of its own: a clone shares the program but not the scratch space,
/// which packages analysed in parallel would otherwise contend on. The
/// patterns behind the set are cloned only once a text gets past it.
struct Matcher<'a> {
    configured: &'a Configured,
    any: Option<RegexSet>,
    each: OnceCell<Vec<Regex>>,
}

impl<'a> Matcher<'a> {
    fn new(configured: &'a Configured) -> Self {
        Self {
            configured,
            any: configured.any.clone(),
            each: OnceCell::new(),
        }
    }

    /// Whether some pattern may match one of `texts`. `false` is definite.
    fn may_match(&self, texts: &[&str]) -> bool {
        match &self.any {
            Some(any) => texts.iter().any(|t| any.is_match(t)),
            None => true,
        }
    }

    /// The patterns that match one of `texts`, in configuration order.
    fn matching<'t>(
        &'t self,
        texts: &'t [&'t str],
    ) -> impl Iterator<Item = &'a CompiledPattern> + 't {
        let patterns = &self.configured.patterns;
        let each = self
            .each
            .get_or_init(|| patterns.iter().map(|p| p.re.clone()).collect());
        patterns
            .iter()
            .zip(each)
            .filter(|(_, re)| texts.iter().any(|t| re.is_match(t)))
            .map(|(p, _)| p)
    }
}

struct ForbidState<'a> {
    pass: &'a Pass<'a>,
    matcher: &'a Matcher<'a>,
    analyze_types: bool,
    pending: &'a mut Vec<(u32, String)>,
    /// Buffers for the source text and the resolved text, reused for every
    /// identifier.
    src: String,
    resolved: String,
}

fn compile_patterns(opts: &ForbidigoOptions) -> Vec<CompiledPattern> {
    let patterns: Vec<ForbidigoPattern> = if opts.forbid.is_empty() {
        vec![ForbidigoPattern {
            pattern: DEFAULT_PATTERN.into(),
            pkg: String::new(),
            msg: String::new(),
        }]
    } else {
        opts.forbid.clone()
    };
    patterns
        .iter()
        .filter_map(CompiledPattern::compile)
        .collect()
}

/// `textFor`: appends `expr` as go/printer writes it to `out`.
///
/// Every selector of the package comes through here, so the ones that sit in
/// the source exactly as the printer would write them — a chain of names,
/// indexes and calls with no blank, comment or line break in it — are put
/// together from the tree.
fn write_expr_text(pass: &Pass<'_>, expr: &Expr, out: &mut String) {
    let start = out.len();
    if !write_plain_text(pass, expr, out) {
        out.truncate(start);
        out.push_str(&guff_analysis::code::node_text(pass, expr).unwrap_or_default());
    }
}

/// The plain half of [`write_expr_text`]: `false`, with `out` in any state,
/// when `expr` has to be printed.
fn write_plain_text(pass: &Pass<'_>, expr: &Expr, out: &mut String) -> bool {
    let line = |p: Pos| pass.fset().file(p).map(|f| f.line_for(p, false));
    let all = |list: &[Expr], open: Pos, close: Pos, out: &mut String| {
        let mut next = open.0 + 1;
        for (i, e) in list.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
                next += 2;
            }
            // One byte after the comma may also be a line break.
            if e.pos().0 != next
                || (i > 0 && line(e.pos()) != line(list[i - 1].end()))
                || !write_plain_text(pass, e, out)
            {
                return false;
            }
            next = e.end().0;
        }
        close.0 == next
    };
    match expr {
        Expr::Ident(id) => {
            out.push_str(&id.name);
            true
        }
        // The printer may respell a number (`0XFF`); decimals and strings stay.
        Expr::BasicLit(lit)
            if match lit.kind {
                Some(Token::STRING) => !lit.value.starts_with('`'),
                Some(Token::INT) => lit.value.bytes().all(|b| b.is_ascii_digit()),
                _ => false,
            } =>
        {
            out.push_str(&lit.value);
            true
        }
        Expr::SelectorExpr(sel) => {
            if sel.sel.name_pos.0 != sel.x.end().0 + 1 || !write_plain_text(pass, &sel.x, out) {
                return false;
            }
            out.push('.');
            out.push_str(&sel.sel.name);
            true
        }
        Expr::CallExpr(c) if !c.ellipsis.is_valid() => {
            if !matches!(&*c.fun, Expr::Ident(_) | Expr::SelectorExpr(_))
                || c.lparen != c.fun.end()
                || !write_plain_text(pass, &c.fun, out)
            {
                return false;
            }
            out.push('(');
            if !all(&c.args, c.lparen, c.rparen, out) {
                return false;
            }
            out.push(')');
            true
        }
        Expr::IndexExpr(i) => {
            if i.lbrack != i.x.end() || !write_plain_text(pass, &i.x, out) {
                return false;
            }
            out.push('[');
            if !all(std::slice::from_ref(&*i.index), i.lbrack, i.rbrack, out) {
                return false;
            }
            out.push(']');
            true
        }
        _ => false,
    }
}

/// `typeNameWithPackage`: writes `pkg.Name() + "." + TypeName` to `out` and
/// returns the package.
///
/// A pointer is dereferenced first, an alias is followed to its right-hand
/// side, and a named type outside any package (the universe) keeps its bare
/// name and has no package. Anything else — an anonymous struct, a slice — has
/// no name, and upstream then matches *nothing* rather than the source text.
fn type_name_with_package(
    pass: &Pass<'_>,
    typ: TypeId,
    out: &mut String,
) -> Option<Option<PackageId>> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let types = &artifacts.types;
    let mut t = unalias_readonly(types, typ);
    if let TypeData::Pointer(ptr) = types.get(t) {
        t = unalias_readonly(types, ptr.elem());
    }
    let TypeData::Named(_) = types.get(t) else {
        return None;
    };
    let obj = guff_types::named::named_obj(types, t);
    let pkg = obj.pkg(&artifacts.objects);
    out.clear();
    if let Some(pid) = pkg {
        out.push_str(artifacts.packages.get(pid).name());
        out.push('.');
    }
    out.push_str(obj.name(&artifacts.objects));
    Some(pkg)
}

/// Which texts a pattern is matched against; see [`expand_match_text`].
#[derive(Clone, Copy)]
enum MatchText {
    /// "Match nothing" (upstream's anonymous-type arm).
    Nothing,
    /// The source text.
    Source,
    /// The text written to the caller's buffer.
    Resolved,
    /// Either of the two.
    ResolvedOrSource,
}

/// `expandMatchText`: with `analyze-types`, the text a pattern is matched
/// against is the *resolved* one, not the source text.
///
/// `osu.Lookup` with `osu "os/user"` is matched as `user.Lookup` — the
/// imported package's **name**, never the local alias — and `u.GroupIds()` on
/// a `*os/user.User` as `user.User.GroupIds`. teleport forbids exactly those
/// under `pkg: ^os/user$`, and guff matched the source text, so a file that
/// imports the package under any alias went silent.
///
/// Returns which texts to match and the package whose path the `pkg` filter
/// sees. A resolved text is written to `resolved`.
fn expand_match_text(
    pass: &Pass<'_>,
    expr: &Expr,
    resolved: &mut String,
) -> (MatchText, Option<PackageId>) {
    let Some(info) = pass.types_info() else {
        return (MatchText::Source, None);
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return (MatchText::Source, None);
    };
    match expr {
        Expr::Ident(id) => {
            let Some(obj) = info.uses.get(&id.id).copied() else {
                return (MatchText::Source, None);
            };
            let Some(pid) = obj.pkg(&artifacts.objects) else {
                return (MatchText::Source, None);
            };
            // A method keeps the bare source text: its receiver, not its
            // package, is what the name is qualified by.
            let is_method = obj
                .typ(&artifacts.objects)
                .map(|t| t.underlying(&artifacts.types))
                .is_some_and(|u| {
                    matches!(artifacts.types.get(u), TypeData::Signature(sig) if sig.recv().is_some())
                });
            if is_method {
                (MatchText::Source, Some(pid))
            } else {
                resolved.clear();
                resolved.push_str(artifacts.packages.get(pid).name());
                resolved.push('.');
                resolved.push_str(&id.name);
                (MatchText::ResolvedOrSource, Some(pid))
            }
        }
        Expr::SelectorExpr(sel) => {
            // The special cases override what the type of `X` says, so they
            // are asked first.
            if let Expr::Ident(x) = sel.x.as_ref() {
                if let Some(obj) = info.uses.get(&x.id).copied() {
                    match artifacts.objects.get(obj) {
                        ObjectData::PkgName(pn) => {
                            let imported = pn.imported();
                            resolved.clear();
                            resolved.push_str(artifacts.packages.get(imported).name());
                            resolved.push('.');
                            resolved.push_str(&sel.sel.name);
                            return (MatchText::Resolved, Some(imported));
                        }
                        ObjectData::Var(_) => {
                            return selector_on_type(
                                pass,
                                obj.typ(&artifacts.objects),
                                &sel.sel.name,
                                resolved,
                            );
                        }
                        _ => {}
                    }
                }
            }
            // "If we are lucky, the entire selector expression has a known
            // type" — the type of `X`, not of the selector.
            match info.types.get(&sel.x.id()) {
                Some(tv) => selector_on_type(pass, Some(tv.typ), &sel.sel.name, resolved),
                None => (MatchText::Source, None),
            }
        }
        _ => (MatchText::Source, None),
    }
}

/// `field` selected from a value of type `typ`: `pkg.Type.field`, or nothing
/// when the type has no name.
fn selector_on_type(
    pass: &Pass<'_>,
    typ: Option<TypeId>,
    field: &str,
    resolved: &mut String,
) -> (MatchText, Option<PackageId>) {
    match typ.and_then(|t| type_name_with_package(pass, t, resolved)) {
        Some(pkg) => {
            resolved.push('.');
            resolved.push_str(field);
            (MatchText::Resolved, pkg)
        }
        None => (MatchText::Nothing, None),
    }
}

fn expr_pkg_path(pass: &Pass<'_>, expr: &Expr) -> Option<String> {
    let info = pass.types_info()?;
    match expr {
        Expr::Ident(id) => {
            let obj = info.uses.get(&id.id).copied()?;
            guff_analysis::code::object_pkg_path(pass, obj)
        }
        Expr::SelectorExpr(sel) => {
            if let Some(selection) = info.selections.get(&sel.id) {
                return guff_analysis::code::object_pkg_path(pass, selection.obj());
            }
            let obj = info.uses.get(&sel.sel.id).copied()?;
            guff_analysis::code::object_pkg_path(pass, obj)
        }
        _ => None,
    }
}

fn check_ident_or_selector(st: &mut ForbidState<'_>, expr: &Expr) {
    check_text(st, expr, false);
}

/// `used_label`: `expr` is the label of a `break`, `continue` or `goto`.
/// `Info.Uses` has the label, an object of the package being checked; guff's
/// type checker does not record it.
fn check_text(st: &mut ForbidState<'_>, expr: &Expr, used_label: bool) {
    match expr {
        Expr::Ident(id) if !id.name.is_empty() => {}
        Expr::SelectorExpr(_) => {}
        _ => return,
    }
    let used_label = used_label && st.analyze_types;
    let (text, pkg) = if used_label {
        st.resolved.clear();
        st.resolved.push_str(&st.pass.pkg().name);
        st.resolved.push('.');
        if let Expr::Ident(id) = expr {
            st.resolved.push_str(&id.name);
        }
        (MatchText::ResolvedOrSource, None)
    } else if st.analyze_types {
        expand_match_text(st.pass, expr, &mut st.resolved)
    } else {
        (MatchText::Source, None)
    };
    // An identifier is its own source text; a selector's is only put together
    // when something reads it.
    let pass = st.pass;
    let write_src = |src: &mut String| {
        src.clear();
        write_expr_text(pass, expr, src);
    };
    let src: &str = match expr {
        Expr::Ident(id) => &id.name,
        _ => {
            if matches!(text, MatchText::Source) {
                write_src(&mut st.src);
            }
            &st.src
        }
    };
    let both = [st.resolved.as_str(), src];
    let texts = match text {
        MatchText::Nothing => return,
        MatchText::Source => &both[1..],
        MatchText::Resolved => &both[..1],
        MatchText::ResolvedOrSource => &both[..],
    };
    if !st.matcher.may_match(texts) {
        return;
    }
    let mut pkg_path = if used_label { st.pass.pkg().pkg_path.as_str() } else { "" };
    if let (Some(pkg), Some(artifacts)) = (pkg, st.pass.pkg().type_artifacts.as_ref()) {
        pkg_path = artifacts.packages.get(pkg).path();
    }
    for p in st.matcher.matching(texts) {
        // `p.Package == "" || p.pkgRe.MatchString(pkgText)`, with `pkgText`
        // empty whenever it was not resolved — always without
        // `analyze-types`, and with it for an object that has no package (a
        // builtin). So a `pkg:` pattern never fires without type analysis
        // unless its regex matches "" (nerdctl's `pkg: …/nerdctl/v2/pkg`
        // rules are dormant upstream), and `pkg: ^$` does fire on `println`.
        if let Some(pkg_re) = &p.pkg_re {
            if !pkg_re.is_match(pkg_path) {
                continue;
            }
        }
        let explanation = if p.msg.is_empty() {
            format!(" by pattern `{}`", p.pattern)
        } else {
            // Upstream renders the configured message with `%q`, not with
            // backticks: `fmt.Sprintf(" because %q", a.customMsg)` in
            // forbidigo's `UsedIssue.Details`. Only the pattern half uses
            // backticks. Reported from the field on 2026-08-17 (issue F).
            format!(" because {}", guff_gostd::strconv::quote(&p.msg))
        };
        let mut src = String::new();
        write_src(&mut src);
        st.pending.push((
            expr.pos().0 as u32,
            format!("use of `{src}` forbidden{explanation}"),
        ));
    }
}

/// An identifier the AST does not hold as an expression: a selected name, a
/// label.
fn visit_name(id: &Ident, st: &mut ForbidState<'_>) {
    if st.analyze_types || st.matcher.may_match(&[&id.name]) {
        check_ident_or_selector(st, &Expr::Ident(id.clone()));
    }
}

fn visit_expr(expr: &Expr, st: &mut ForbidState<'_>) {
    match expr {
        Expr::Ident(_) => {
            check_ident_or_selector(st, expr);
        }
        Expr::SelectorExpr(sel) => {
            check_ident_or_selector(st, expr);
            // Upstream descends when X is not a bare Ident, into both halves:
            // `a.b.C` is also the name `C`.
            if !matches!(sel.x.as_ref(), Expr::Ident(_)) {
                visit_expr(&sel.x, st);
                visit_name(&sel.sel, st);
            }
        }
        Expr::ParenExpr(p) => visit_expr(&p.x, st),
        Expr::StarExpr(s) => visit_expr(&s.x, st),
        Expr::UnaryExpr(u) => visit_expr(&u.x, st),
        Expr::BinaryExpr(b) => {
            visit_expr(&b.x, st);
            visit_expr(&b.y, st);
        }
        Expr::CallExpr(c) => visit_call(c, st),
        Expr::IndexExpr(i) => {
            visit_expr(&i.x, st);
            visit_expr(&i.index, st);
        }
        Expr::IndexListExpr(i) => {
            visit_expr(&i.x, st);
            for idx in &i.indices {
                visit_expr(idx, st);
            }
        }
        Expr::SliceExpr(s) => {
            visit_expr(&s.x, st);
            if let Some(l) = &s.low {
                visit_expr(l, st);
            }
            if let Some(h) = &s.high {
                visit_expr(h, st);
            }
            if let Some(m) = &s.max {
                visit_expr(m, st);
            }
        }
        Expr::TypeAssertExpr(t) => {
            visit_expr(&t.x, st);
            if let Some(ty) = &t.ty {
                visit_expr(ty, st);
            }
        }
        Expr::CompositeLit(c) => {
            if let Some(ty) = &c.ty {
                visit_expr(ty, st);
            }
            for elt in &c.elts {
                visit_expr(elt, st);
            }
        }
        Expr::KeyValueExpr(kv) => {
            visit_expr(&kv.key, st);
            visit_expr(&kv.value, st);
        }
        Expr::FuncLit(f) => {
            visit_func_type(&f.ty, st);
            visit_block(&f.body.list, st);
        }
        Expr::Ellipsis(e) => {
            if let Some(elt) = &e.elt {
                visit_expr(elt, st);
            }
        }
        Expr::ArrayType(a) => {
            if let Some(len) = &a.len {
                visit_expr(len, st);
            }
            visit_expr(&a.elt, st);
        }
        Expr::StructType(s) => visit_field_list(Some(&s.fields), st),
        Expr::FuncType(t) => visit_func_type(t, st),
        Expr::InterfaceType(i) => visit_field_list(Some(&i.methods), st),
        Expr::MapType(m) => {
            visit_expr(&m.key, st);
            visit_expr(&m.value, st);
        }
        Expr::ChanType(c) => visit_expr(&c.value, st),
        Expr::BadExpr(_) | Expr::BasicLit(_) => {}
    }
}

fn visit_call(
    call: &guff::ast::CallExpr,
    st: &mut ForbidState<'_>,
) {
    visit_expr(&call.fun, st);
    for a in &call.args {
        visit_expr(a, st);
    }
}

fn visit_field_list(
    fields: Option<&FieldList>,
    st: &mut ForbidState<'_>,
) {
    let Some(fields) = fields else {
        return;
    };
    for f in &fields.list {
        visit_field(f, st);
    }
}

fn visit_field(field: &Field, st: &mut ForbidState<'_>) {
    // Upstream ignores field names; only walk the type.
    if let Some(ty) = &field.ty {
        visit_expr(ty, st);
    }
}

fn visit_func_type(ty: &FuncType, st: &mut ForbidState<'_>) {
    visit_field_list(ty.type_params.as_ref(), st);
    visit_field_list(ty.params.as_ref(), st);
    visit_field_list(ty.results.as_ref(), st);
}

fn visit_value_spec(spec: &ValueSpec, st: &mut ForbidState<'_>) {
    // Upstream ignores names; walk type and values only.
    if let Some(ty) = &spec.ty {
        visit_expr(ty, st);
    }
    for v in &spec.values {
        visit_expr(v, st);
    }
}

fn visit_type_spec(spec: &TypeSpec, st: &mut ForbidState<'_>) {
    visit_field_list(spec.type_params.as_ref(), st);
    visit_expr(&spec.ty, st);
}

fn visit_gen_decl(decl: &GenDecl, st: &mut ForbidState<'_>) {
    for spec in &decl.specs {
        match spec {
            Spec::ValueSpec(vs) => visit_value_spec(vs, st),
            Spec::TypeSpec(ts) => visit_type_spec(ts, st),
            Spec::ImportSpec(_) => {} // ignore import alias names
        }
    }
}

fn visit_block(stmts: &[Stmt], st: &mut ForbidState<'_>) {
    for s in stmts {
        visit_stmt(s, st);
    }
}

fn visit_stmt(stmt: &Stmt, st: &mut ForbidState<'_>) {
    match stmt {
        Stmt::DeclStmt(d) => match &d.decl {
            Decl::GenDecl(g) => visit_gen_decl(g, st),
            Decl::FuncDecl(f) => visit_func_decl(f, false, false, st),
            Decl::BadDecl(_) => {}
        },
        Stmt::ExprStmt(e) => visit_expr(&e.x, st),
        Stmt::SendStmt(s) => {
            visit_expr(&s.chan_, st);
            visit_expr(&s.value, st);
        }
        Stmt::IncDecStmt(s) => visit_expr(&s.x, st),
        Stmt::AssignStmt(a) => {
            for e in &a.lhs {
                visit_expr(e, st);
            }
            for e in &a.rhs {
                visit_expr(e, st);
            }
        }
        Stmt::GoStmt(g) => visit_call(&g.call, st),
        Stmt::DeferStmt(d) => visit_call(&d.call, st),
        Stmt::ReturnStmt(r) => {
            for e in &r.results {
                visit_expr(e, st);
            }
        }
        Stmt::BlockStmt(b) => visit_block(&b.list, st),
        Stmt::IfStmt(i) => {
            if let Some(init) = &i.init {
                visit_stmt(init, st);
            }
            visit_expr(&i.cond, st);
            visit_block(&i.body.list, st);
            if let Some(els) = &i.else_ {
                visit_stmt(els, st);
            }
        }
        Stmt::CaseClause(c) => {
            for e in &c.list {
                visit_expr(e, st);
            }
            visit_block(&c.body, st);
        }
        Stmt::SwitchStmt(s) => {
            if let Some(init) = &s.init {
                visit_stmt(init, st);
            }
            if let Some(tag) = &s.tag {
                visit_expr(tag, st);
            }
            visit_block(&s.body.list, st);
        }
        Stmt::TypeSwitchStmt(s) => {
            if let Some(init) = &s.init {
                visit_stmt(init, st);
            }
            visit_stmt(&s.assign, st);
            visit_block(&s.body.list, st);
        }
        Stmt::CommClause(c) => {
            if let Some(comm) = &c.comm {
                visit_stmt(comm, st);
            }
            visit_block(&c.body, st);
        }
        Stmt::SelectStmt(s) => visit_block(&s.body.list, st),
        Stmt::ForStmt(f) => {
            if let Some(init) = &f.init {
                visit_stmt(init, st);
            }
            if let Some(cond) = &f.cond {
                visit_expr(cond, st);
            }
            if let Some(post) = &f.post {
                visit_stmt(post, st);
            }
            visit_block(&f.body.list, st);
        }
        Stmt::RangeStmt(r) => {
            if let Some(key) = &r.key {
                visit_expr(key, st);
            }
            if let Some(val) = &r.value {
                visit_expr(val, st);
            }
            visit_expr(&r.x, st);
            visit_block(&r.body.list, st);
        }
        Stmt::LabeledStmt(l) => {
            visit_name(&l.label, st);
            visit_stmt(&l.stmt, st);
        }
        Stmt::BranchStmt(b) => {
            if let Some(label) = &b.label {
                check_text(st, &Expr::Ident(label.clone()), true);
            }
        }
        Stmt::EmptyStmt(_) | Stmt::BadStmt(_) => {}
    }
}

fn visit_func_decl(
    func: &FuncDecl,
    is_test_file: bool,
    exclude_examples: bool,
    st: &mut ForbidState<'_>,
) {
    let is_example = is_test_file
        && func.recv.is_none()
        && func.name.name.starts_with("Example");
    if is_example && exclude_examples {
        return;
    }
    // Upstream walks Type + Body only (skips the function name Ident).
    visit_func_type(&func.ty, st);
    if let Some(body) = &func.body {
        visit_block(&body.list, st);
    }
}

fn is_whole_file_example(file: &File, is_test_file: bool) -> bool {
    if !is_test_file || file.decls.len() <= 1 {
        return false;
    }
    let mut num_examples = 0;
    let mut num_tests_and_benchmarks = 0;
    for decl in &file.decls {
        let Decl::FuncDecl(func) = decl else {
            continue;
        };
        if func.recv.is_some() {
            continue;
        }
        let name = func.name.name.as_str();
        if name.starts_with("Test") || name.starts_with("Benchmark") {
            num_tests_and_benchmarks += 1;
            break;
        }
        if name.starts_with("Example") {
            num_examples += 1;
        }
    }
    num_examples == 1 && num_tests_and_benchmarks == 0
}

fn visit_file(
    file: &File,
    filename: &str,
    exclude_examples: bool,
    st: &mut ForbidState<'_>,
) {
    let is_test_file = filename.ends_with("_test.go");
    if exclude_examples && is_whole_file_example(file, is_test_file) {
        return;
    }
    // `ast.Walk` starts with the name in the package clause.
    visit_name(&file.name, st);
    for decl in &file.decls {
        match decl {
            Decl::GenDecl(g) => visit_gen_decl(g, st),
            Decl::FuncDecl(f) => {
                visit_func_decl(f, is_test_file, exclude_examples, st);
            }
            Decl::BadDecl(_) => {}
        }
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "forbidigo requires inspect analyzer".to_string())?;

    let configured = match pass.settings::<ForbidigoOptions>("forbidigo") {
        Some(opts) => configured(opts),
        None => configured(&ForbidigoOptions::default()),
    };
    if configured.patterns.is_empty() {
        return Ok(None);
    }
    let options = &configured.opts;
    let matcher = Matcher::new(&configured);

    let mut pending = Vec::new();
    let pkg = pass.pkg();
    let fset = pass.fset();
    for (i, file) in pass.files().iter().enumerate() {
        let fallback = fset.position(file.pos()).filename;
        let filename = pkg
            .compiled_go_files
            .get(i)
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or(fallback.as_str());
        let mut st = ForbidState {
            pass,
            matcher: &matcher,
            analyze_types: options.analyze_types,
            pending: &mut pending,
            src: String::new(),
            resolved: String::new(),
        };
        visit_file(file, filename, options.exclude_godoc_examples, &mut st);
    }

    for (pos, message) in pending {
        pass.reportf(pos, message);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "forbidigo",
        doc: "Forbids identifiers",
        url: "https://github.com/ashanbrown/forbidigo",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matching(opts: &ForbidigoOptions, text: &str) -> Vec<String> {
        let configured = configured(opts);
        let matcher = Matcher::new(&configured);
        let hits: Vec<String> = matcher
            .matching(&[text])
            .map(|p| p.pattern.clone())
            .collect();
        // The set may only turn away what no pattern matches.
        if matcher.any.is_some() {
            assert_eq!(matcher.may_match(&[text]), !hits.is_empty(), "{text}");
        } else {
            assert!(matcher.may_match(&[text]));
        }
        hits
    }

    fn forbid(patterns: &[&str]) -> ForbidigoOptions {
        ForbidigoOptions {
            forbid: patterns
                .iter()
                .map(|p| ForbidigoPattern {
                    pattern: p.to_string(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn default_pattern_matches_fmt_println() {
        let opts = ForbidigoOptions::default();
        assert_eq!(matching(&opts, "fmt.Println"), [DEFAULT_PATTERN]);
        assert_eq!(matching(&opts, "print"), [DEFAULT_PATTERN]);
        assert!(matching(&opts, "fmt.Sprintf").is_empty());
    }

    #[test]
    fn the_set_agrees_with_the_patterns() {
        // Anchored, unanchored, a word boundary, case folding, a pattern that
        // does not compile (dropped), and one that matches everything named é.
        let opts = forbid(&[
            r"^fmt\.Print.*$",
            r"Print",
            r"\bioutil\b",
            r"(?i)^OS\.exit$",
            r"(",
            r"é",
        ]);
        assert_eq!(configured(&opts).patterns.len(), 5);
        assert!(configured(&opts).any.is_some());
        assert_eq!(
            matching(&opts, "fmt.Println"),
            [r"^fmt\.Print.*$", r"Print"]
        );
        assert_eq!(matching(&opts, "log.Printf"), ["Print"]);
        assert_eq!(matching(&opts, "ioutil.ReadAll"), [r"\bioutil\b"]);
        assert_eq!(matching(&opts, "os.Exit"), [r"(?i)^OS\.exit$"]);
        assert_eq!(matching(&opts, "caf\u{e9}.ioutil"), [r"\bioutil\b", "é"]);
        assert!(matching(&opts, "myioutil.X").is_empty());
        assert!(matching(&opts, "").is_empty());
    }

    #[test]
    fn configured_is_keyed_by_the_whole_settings() {
        let base = forbid(&["^a$"]);
        let first = configured(&base);
        assert!(Arc::ptr_eq(&first, &configured(&base.clone())));
        let mut others = vec![base.clone(), base.clone(), base.clone(), base.clone()];
        others[0].analyze_types = true;
        others[1].exclude_godoc_examples = false;
        others[2].forbid[0].msg = "m".into();
        others[3].forbid[0].pkg = "p".into();
        for o in &others {
            let c = configured(o);
            assert!(!Arc::ptr_eq(&first, &c));
            assert_eq!(c.opts, *o);
        }
    }

    #[test]
    fn the_message_is_the_first_literal_after_a_hash() {
        // Measured with golangci-lint 2.16.0.
        for (pattern, msg) in [
            (r"^fmt\.Println(# use log)?$", "use log"),
            (r"^fmt\.Println(# use log.Print instead)?$", "use log"),
            (r"^fmt\.Println(# use log\.Print, (not) fmt!)?$", r"use log\.Print, (not) fmt!"),
            (r"Println(#)?", ""),
            (r"Println#?", "?"),
            (r"Println(?:# x y)?", "x y"),
            (r"Println(# x|# y)?", "[xy]"),
            (r"(?i)Println(# x)?", ""),
            (r"Println(  # x)?", ""),
            (r"Println(# dont [use])?", "dont [esu]"),
            (r"Println(# 日本 é)?", "日本 é"),
            (r"Println(|# z)", "z"),
            (r"(# front)?Println", "front"),
            (r"Println(# a+b*)?", "a+b*"),
            (r"Println(?P<m># named)?", "named"),
            (r"Println[#]?", "?"),
            (r"^fmt\.Print.*$", ""),
        ] {
            let re = Regexp::parse(pattern).unwrap();
            assert_eq!(extract_comment(&re, re.root()), msg, "{pattern}");
        }
        let own = CompiledPattern::compile(&ForbidigoPattern {
            pattern: "Println(# a)?".into(),
            msg: "own".into(),
            ..Default::default()
        });
        assert_eq!(own.unwrap().msg, "a");
    }
}
