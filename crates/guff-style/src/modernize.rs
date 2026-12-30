//! Port of [`golang.org/x/tools/go/analysis/passes/modernize`](https://pkg.go.dev/golang.org/x/tools/go/analysis/passes/modernize)
//! (golangci-lint wrapper: `linters.settings.modernize.disable`).
//!
//! Implemented checkers (default on):
//! - `any` — `interface{}` → `any` (Go 1.18+)
//! - `plusbuild` — obsolete `// +build` beside `//go:build` (Go 1.18+)
//! - `forvar` — redundant `x := x` in range loops (Go 1.22+)
//! - `rangeint` — `for i := 0; i < n; i++` → `for i := range n` (Go 1.22+; simplified)
//! - `minmax` — if/else → `min`/`max` pattern 1 (Go 1.21+)
//! - `fmtappendf` — `[]byte(fmt.Sprint*)` → `fmt.Append*` (Go 1.19+)
//! - `omitzero` — `json:",omitempty"` on struct fields (Go 1.24+)
//! - `slicessort` — `sort.Slice` with natural order → `slices.Sort` (Go 1.21+)
//! - `stringscutprefix` — `HasPrefix`+`TrimPrefix` → `CutPrefix` (Go 1.20+; pattern 1+2;
//!   strings+bytes)
//! - `slicescontains` — search loop → `slices.Contains`/`ContainsFunc` (Go 1.21+;
//!   return true/false, break body, found=true/false)
//! - `stringsseq` — `range strings.Split/Fields` → `SplitSeq`/`FieldsSeq` (Go 1.24+)
//! - `waitgroupgo` — `Add(1)`+`go`+`Done` → `WaitGroup.Go` (Go 1.25+)
//! - `mapsloop` — `for k, v := range x { m[k] = v }` → `maps.Copy` (Go 1.23+; map→map)
//! - `slicesbackward` — reverse index loop → `slices.Backward` (Go 1.23+; simplified)
//! - `reflecttypefor` — `reflect.TypeOf` → `TypeFor` (Go 1.22+; `(*T)(nil).Elem` + simple vars)
//! - `reflecttypeassert` — `v.Interface().(T)` (comma-ok) → `reflect.TypeAssert[T](v)`
//!   (Go 1.25+)
//! - `testingcontext` — `WithCancel(Background/TODO)`+`defer cancel` → `t.Context` (Go 1.24+)
//! - `unsafefuncs` — `unsafe.Pointer(uintptr(ptr)+…)` → `unsafe.Add` (Go 1.17+)
//! - `importcomment` — obsolete `package p // import "path"` comments
//!   (off by default via Suite parity; see `ModernizeSettings::to_guff_modernize`)
//! - `stringscut` — `i := strings.Index(s, sep)` used only as `i < 0` / `i >= 0`
//!   / `s[:i]` / `s[i+len(sep):]` → `strings.Cut` (or `Contains`) (Go 1.18+;
//!   strings+bytes Index/IndexByte; x/tools v0.44)
//! - `newexpr` — `func f(x T) *T { return &x }` → `new(x)` wrappers + call sites
//!   (Go 1.26+; `NewLike` facts)
//! - `errorsastype` — `var e T; if errors.As(err, &e)` → `errors.AsType[T]`
//!   (Go 1.26+; if-stmt only; off by default — not in Suite v0.44)
//! - `stringsbuilder` — `s += x` in a loop → `strings.Builder` (local string vars;
//!   `_test.go` skipped)
//! - `slicesdelete` — `append(s[:i], s[j:]...)` → `slices.Delete` (Go 1.21+;
//!   off by default — commented out upstream as not nil-preserving)
//! - `bloop` — `for … b.N …` → `for b.Loop()` (Go 1.24+; off by default —
//!   commented out upstream)
//! - `stditerators` — `for i := 0; i < x.Len(); i++ { use(x.At(i)) }` →
//!   `for elem := range x.All()` for well-known `go/types`/`reflect` types
//!   (Go 1.24+/1.26+; both C-style and `for i := range x.Len()` forms;
//!   `chooseName` / `freshName` for the element variable)
//! - `atomictypes` — `var x int32` + `atomic.AddInt32(&x, …)` → `atomic.Int32`
//!   (Go 1.19+; And/Or need Go 1.23+; Pointer variants / IgnoredFiles gating
//!   DEFERRED)
//! - `embedlit` — `T{U: U{f: v}}` → `T{f: v}` and `t := T{…}; t.x = v` →
//!   `t := T{…, x: v}` (Go 1.27+; x/tools v0.52, both patterns)
//!
//! DEFERRED (recognized in `disable` / documented):
//! appendclipped (unsafe-by-default upstream),
//! atomictypes Pointer variants / IgnoredFiles,
//! stditerators Seq2 dual-component patterns, unsafefuncs Slice/String helpers, importcomment Module==nil
//! (GOPATH) skip, mapsloop Insert/Collect (iter.Seq2) / Clone (nil-preserving),
//! slicescontains nested free break/continue analysis full parity,
//! waitgroupgo trailing-Done,
//! stringscutprefix dot-import spelling and `refactor.FreshName` for the
//! `after` / `ok` variables,
//! slicesdelete `int()` conversion / int-shadowing skip, reflecttypefor
//! complicated/unnamed types & unused-var deletion, slicesbackward
//! mutation/non-`s[i]` use analysis full parity, testingcontext sole-use via
//! typeindex, newexpr `new` shadowing / CheckExpr untyped-constant re-typecheck
//! full parity, errorsastype switch/`new(E)`/combined-cond forms, bloop keyed
//! `for i := range b.N`, and remaining rangeint edge cases (post-loop ASSIGN
//! use, ResultVar/PackageVar index) with upstream.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use guff::ast::{
    AssignStmt, BinaryExpr, BlockStmt, BranchStmt, CallExpr, ChanDir, CommentGroup, CompositeLit, Decl, Expr,
    Field, File, KeyValueExpr,
    ForStmt, FuncDecl, FuncLit, GenDecl, GoStmt, Ident, IfStmt, IncDecStmt, InterfaceType,
    RangeStmt, SliceExpr, Spec, Stmt, StructType, UnaryExpr, ValueSpec,
};
use guff::parser::{
    parse_file, Mode, PARSE_COMMENTS, SKIP_OBJECT_RESOLUTION, SKIP_STAMP_NODE_IDS,
};
use guff::position::{FileSet, Pos};
use guff::token::Token;
use guff::commentmap::{node_end, node_pos};
use guff::walk::{self, expr_ref, stmt_ref, NodeRef};
use guff_analysis::code;
use guff_analysis::passes::{inspect, typeindex};
// Every checker whose replacement text names a package goes through
// `refactor::add_import` for the prefix *and* the import edits: the file may
// not import the package at all, may import it under an alias, or may shadow
// the name at the fix site. A hard-coded `"slices."` is wrong in all three.
use guff_analysis::refactor;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Fact, FactTypeId, Pass, RunError, RunFn, SuggestedFix,
    TextEdit,
};
use guff_types::alias::unalias_readonly;
use guff_types::api_predicates::{api_identical, api_implements};
use guff_types::arena::{ObjectData, TypeData};
use guff_types::basic::BasicKind;
use guff_types::map::{map_elem, map_key};
use guff_types::named::{named_obj, named_type_args};
use guff_types::object::var::VarKind;
use guff_types::pointer::pointer_elem;
use guff_types::predicates::{is_float, is_integer, is_interface, is_string};
use guff_types::signature::{
    signature_params, signature_recv, signature_results, signature_variadic,
};
use guff_types::tuple::{tuple_at, tuple_len};
use guff_types::typestring::type_string;
use guff_types::{ObjectId, OperandMode, TypeId};
use regex::Regex;

use crate::options::ModernizeOptions;

fn enabled(opts: &ModernizeOptions, name: &str) -> bool {
    !opts.disable.iter().any(|d| d == name)
}

/// Give every diagnostic a check just produced its check name, which
/// `format_issue_text` renders as the `name: ` prefix golangci-lint puts in
/// front of every modernize message.
///
/// Two of the twenty-five checks set `category` themselves and the rest left it
/// empty, so `minmax` and `rangeint` shipped their messages bare and
/// `normalize.py` stripped the prefix off upstream's side to keep the tiers
/// green (COMPAT-HARDENING §5, row 6). Stamping it here rather than in each
/// check is the same move the gocritic sweep made when it pushed the checker
/// prefix into `report()`: a new check cannot forget what it never writes.
fn stamp_category(pending: &mut [Diagnostic], from: usize, name: &str) {
    for d in &mut pending[from..] {
        if d.category.is_empty() {
            d.category = name.to_string();
        }
    }
}

/// Whether the **file** at `pos` is allowed to use a `want`-or-later feature.
///
/// The file's version, not the module's. Every version gate in upstream
/// modernize runs through `analyzerutil.FileUsesGoVersion`, which reads
/// `pass.TypesInfo.FileVersions[file]` and compares that alone — the suite has
/// no other version helper, and that holds for the gates about *stdlib*
/// additions (`reflect.TypeFor`, `slices`, `maps`) as much as for the ones
/// about language changes (range-over-int, the 1.22 loop variable).
///
/// [`code::stdlib_version`] answers a different question — how new the standard
/// library may be, which is `max(module, file)` because a `//go:build go1.18`
/// line lowers the language version without taking the newer stdlib away. Using
/// it here made every gate ignore a build tag *below* the module version:
/// flipt's `internal/storage/fs/config_fuzz_test.go` is `//go:build go1.18` in a
/// `go 1.26.0` module, and guff offered to rewrite its `for i := 0; i < 10; i++`
/// as a range over int — a construct that file cannot compile.
fn go_at_least(pass: &Pass<'_>, pos: u32, want: &str) -> bool {
    code::version_compare(&code::effective_file_go_version(pass, pos), want) >= 0
}

fn ident_name(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Ident(id) => Some(id.name.as_str()),
        _ => None,
    }
}

/// The source text a node occupies, which is what upstream's `Format` prints.
///
/// [`expr_text`] renders the tree by hand, and a hand-written printer has
/// holes — a call with two arguments, a function literal, a composite literal.
/// A hole there does not merely produce a worse fix: the caller drops the
/// finding, because it cannot build one. Reading the bytes back has no holes.
///
/// syncthing `internal/db/sqlite/folderdb_update.go` is the shape that showed
/// it: `globIdx := slices.IndexFunc(es, func(e fileRow) bool { … })` followed by
/// `if globIdx < 0 { globIdx = 0 }` is a `max`, and the whole diagnostic went
/// missing because the preceding call could not be rendered.
fn node_text(pass: &Pass<'_>, pos: guff::Pos, end: guff::Pos) -> Option<String> {
    String::from_utf8(node_bytes(pass, pos, end)?).ok()
}

/// The raw source bytes between two positions — [`node_text`] without the
/// UTF-8 check, for callers that only scan the bytes (upstream's
/// `pass.ReadFile` slices, which a Latin-1 comment does not stop).
fn node_bytes(pass: &Pass<'_>, pos: guff::Pos, end: guff::Pos) -> Option<Vec<u8>> {
    let fset = pass.fset();
    let file = fset.file(pos)?;
    let (lo, hi) = (file.offset(pos), file.offset(end));
    if lo < 0 || hi < lo {
        return None;
    }
    let base = std::path::Path::new(file.name())
        .file_name()
        .and_then(|s| s.to_str())?
        .to_string();
    let pkg = pass.pkg();
    let idx = pkg
        .compiled_go_files
        .iter()
        .position(|p| p.file_name().and_then(|s| s.to_str()) == Some(base.as_str()))?;
    let owned;
    let src: &[u8] = match pkg.source_bytes(idx) {
        Some(bytes) => bytes,
        None => match fs::read(&pkg.compiled_go_files[idx]) {
            Ok(bytes) => {
                owned = bytes;
                &owned
            }
            Err(_) => return None,
        },
    };
    let (lo, hi) = (lo as usize, hi as usize);
    if hi > src.len() {
        return None;
    }
    Some(src[lo..hi].to_vec())
}

/// [`expr_text`], falling back to the node's own source text.
fn expr_text_src(pass: &Pass<'_>, expr: &Expr) -> Option<String> {
    expr_text(expr).or_else(|| node_text(pass, expr.pos(), expr.end()))
}

fn expr_text(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Ident(id) => Some(id.name.clone()),
        Expr::BasicLit(lit) => Some(lit.value.clone()),
        Expr::SelectorExpr(sel) => {
            let x = expr_text(&sel.x)?;
            Some(format!("{x}.{}", sel.sel.name))
        }
        Expr::CallExpr(call) if call.args.len() == 1 => {
            let fun = expr_text(&call.fun)?;
            let arg = expr_text(&call.args[0])?;
            Some(format!("{fun}({arg})"))
        }
        Expr::IndexExpr(ix) => {
            let x = expr_text(&ix.x)?;
            let index = expr_text(&ix.index)?;
            Some(format!("{x}[{index}]"))
        }
        Expr::BinaryExpr(b) => {
            let x = expr_text(&b.x)?;
            let y = expr_text(&b.y)?;
            Some(format!("{x} {} {y}", b.op))
        }
        Expr::UnaryExpr(u) => {
            let x = expr_text(&u.x)?;
            Some(format!("{}{x}", u.op))
        }
        Expr::ParenExpr(p) => expr_text(&p.x).map(|inner| format!("({inner})")),
        _ => None,
    }
}

fn exprs_equal(a: &Expr, b: &Expr) -> bool {
    match (a, b) {
        (Expr::Ident(x), Expr::Ident(y)) => x.name == y.name,
        (Expr::BasicLit(x), Expr::BasicLit(y)) => x.kind == y.kind && x.value == y.value,
        (Expr::SelectorExpr(x), Expr::SelectorExpr(y)) => {
            x.sel.name == y.sel.name && exprs_equal(&x.x, &y.x)
        }
        (Expr::ParenExpr(x), Expr::ParenExpr(y)) => exprs_equal(&x.x, &y.x),
        (Expr::IndexExpr(x), Expr::IndexExpr(y)) => {
            exprs_equal(&x.x, &y.x) && exprs_equal(&x.index, &y.index)
        }
        (Expr::BinaryExpr(x), Expr::BinaryExpr(y)) => {
            x.op == y.op && exprs_equal(&x.x, &y.x) && exprs_equal(&x.y, &y.y)
        }
        (Expr::UnaryExpr(x), Expr::UnaryExpr(y)) => x.op == y.op && exprs_equal(&x.x, &y.x),
        (Expr::StarExpr(x), Expr::StarExpr(y)) => exprs_equal(&x.x, &y.x),
        (Expr::CallExpr(x), Expr::CallExpr(y)) => {
            exprs_equal(&x.fun, &y.fun)
                && x.args.len() == y.args.len()
                && x.ellipsis.is_valid() == y.ellipsis.is_valid()
                && x.args
                    .iter()
                    .zip(y.args.iter())
                    .all(|(a, b)| exprs_equal(a, b))
        }
        _ => false,
    }
}

fn is_empty_interface(iface: &InterfaceType) -> bool {
    iface.methods.list.is_empty()
}

fn check_any(pass: &Pass<'_>, iface: &InterfaceType, pending: &mut Vec<Diagnostic>) {
    if !is_empty_interface(iface) {
        return;
    }
    let pos = iface.interface_.0 as u32;
    if !go_at_least(pass, pos, "go1.18") {
        return;
    }
    let end = iface.methods.end().0 as u32;
    pending.push(Diagnostic {
        pos,
        end,
        category: String::new(),
        message: "interface{} can be replaced by any".into(),
        suggested_fixes: vec![SuggestedFix {
            message: "Replace interface{} by any".into(),
            text_edits: vec![TextEdit {
                pos,
                end,
                new_text: "any".into(),
                empty_non_nil: false,
            }],
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

fn check_plusbuild(file: &File, pending: &mut Vec<Diagnostic>) {
    for group in &file.comments {
        let mut saw_go_build = false;
        for c in &group.list {
            let text = c.text.as_str();
            if saw_go_build && text.starts_with("// +build ") {
                let pos = c.slash.0 as u32;
                let end = c.end().0 as u32;
                pending.push(Diagnostic {
                    pos,
                    end,
                    category: String::new(),
                    message: "+build line is no longer needed".into(),
                    suggested_fixes: vec![SuggestedFix {
                        message: "Remove obsolete +build line".into(),
                        text_edits: vec![TextEdit {
                            pos,
                            end,
                            new_text: String::new(),
                            empty_non_nil: false,
                        }],
                    }],
                    related: Vec::new(),
                    url: String::new(),
                    severity: String::new(),
                    ..Diagnostic::default()
                });
                break;
            }
            if text.starts_with("//go:build ") {
                saw_go_build = true;
            }
        }
    }
}

fn is_loop_var_redecl(assign: &AssignStmt, loop_vars: &HashSet<&str>) -> bool {
    if assign.tok != Some(Token::DEFINE) || assign.lhs.len() != assign.rhs.len() {
        return false;
    }
    for (lhs, rhs) in assign.lhs.iter().zip(assign.rhs.iter()) {
        let Some(l) = ident_name(lhs) else {
            return false;
        };
        let Some(r) = ident_name(rhs) else {
            return false;
        };
        if l != r || !loop_vars.contains(l) {
            return false;
        }
    }
    true
}

fn check_forvar(
    pass: &Pass<'_>,
    file: &File,
    range_stmt: &RangeStmt,
    pending: &mut Vec<Diagnostic>,
) {
    if range_stmt.tok != Some(Token::DEFINE) {
        return;
    }
    let pos = range_stmt.for_.0 as u32;
    if !go_at_least(pass, pos, "go1.22") {
        return;
    }
    let mut loop_vars = HashSet::new();
    if let Some(name) = range_stmt.key.as_ref().and_then(ident_name) {
        if name != "_" {
            loop_vars.insert(name);
        }
    }
    if let Some(name) = range_stmt.value.as_ref().and_then(ident_name) {
        if name != "_" {
            loop_vars.insert(name);
        }
    }
    if loop_vars.is_empty() {
        return;
    }
    for stmt in &range_stmt.body.list {
        let assign = match stmt {
            Stmt::AssignStmt(assign) => assign,
            // `if x := x; cond { … }`, when it is the loop's only statement.
            Stmt::IfStmt(s) if range_stmt.body.list.len() == 1 => match s.init.as_deref() {
                Some(Stmt::AssignStmt(assign)) => assign,
                _ => break,
            },
            _ => break,
        };
        if !is_loop_var_redecl(assign, &loop_vars) {
            break;
        }
        let pos = assign
            .lhs
            .first()
            .map(|e| e.pos().0 as u32)
            .unwrap_or(assign.tok_pos.0 as u32);
        let end = assign
            .rhs
            .last()
            .map(|e| e.end().0 as u32)
            .unwrap_or(assign.tok_pos.0 as u32);
        pending.push(Diagnostic {
            pos,
            end,
            category: String::new(),
            message: "copying variable is unneeded".into(),
            suggested_fixes: vec![SuggestedFix {
                message: "Remove unneeded redeclaration".into(),
                // `refactor.DeleteStmt`: a redeclaration on a line of its own
                // takes the line with it.
                text_edits: refactor::delete_stmt(pass, file, pos, end),
            }],
            related: Vec::new(),
            url: String::new(),
            severity: String::new(),
            ..Diagnostic::default()
        });
    }
}

fn is_simple_inc(post: &Stmt, index_name: &str) -> bool {
    match post {
        Stmt::IncDecStmt(IncDecStmt { x, tok, .. }) => {
            *tok == Token::INC && ident_name(x) == Some(index_name)
        }
        Stmt::AssignStmt(a)
            if a.tok == Some(Token::AddAssign)
                && a.lhs.len() == 1
                && a.rhs.len() == 1
                && ident_name(&a.lhs[0]) == Some(index_name) =>
        {
            matches!(&a.rhs[0], Expr::BasicLit(lit) if lit.value == "1")
        }
        _ => false,
    }
}

fn expr_has_constant_value(pass: &Pass<'_>, expr: &Expr) -> bool {
    pass.types_info()
        .and_then(|info| info.types.get(&expr.id()))
        .and_then(|tv| tv.val.as_ref())
        .is_some()
}

fn is_package_level_obj(pass: &Pass<'_>, obj: ObjectId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(parent) = obj.parent(&artifacts.objects) else {
        return false;
    };
    let Some(obj_pkg) = obj.pkg(&artifacts.objects) else {
        return false;
    };
    parent == artifacts.packages.get(obj_pkg).scope()
}

/// Upstream `isScalarLvalue` over all package uses of `obj`.
///
/// Rejects limits that are assigned or address-taken anywhere (not just in the
/// loop), matching rangeint's typeindex check — e.g. `k := …; for i < k; …;
/// k = …` must not modernize the first loop.
thread_local! {
    /// Objects that are assigned, incremented or address-taken somewhere in the
    /// package this thread is linting — the answer to
    /// [`var_is_scalar_lvalue_anywhere`] for every object at once.
    ///
    /// The question is asked once per `for i := 0; i < N; i++` loop whose limit
    /// is an identifier (modernize's `rangeint`), and each ask used to walk
    /// **every file in the package** looking for that one object. The walk
    /// stops early once it finds a hit, but the common answer is "no" — an
    /// unmodified loop bound — and "no" costs a full package traversal. Same
    /// shape as SA4023's full-file-walk-per-candidate, which was fixed the same
    /// way (PERF_TASKS_V3 V1-13).
    ///
    /// Keyed by `Package::id`: an `ObjectId` indexes its own package's arena,
    /// and a rayon worker moves between packages, so an unkeyed cache would
    /// answer about a different object of the same number.
    static SCALAR_LVALUES: std::cell::RefCell<(String, HashSet<ObjectId>)> =
        std::cell::RefCell::new((String::new(), HashSet::new()));
}

/// Collect every object used as a scalar lvalue anywhere in the package.
///
/// Mirrors the per-object test this replaces arm for arm, including its one
/// asymmetry: for `x, y := …` the object comes from `Uses` (a `:=` that
/// reassigns an existing `x` records it there), and everywhere else from
/// [`ident_obj`], which prefers `Defs`.
fn collect_scalar_lvalues(pass: &Pass<'_>) -> HashSet<ObjectId> {
    // x/tools v0.50: `typesinternal.IsAssignedOrAddressTaken` over every use,
    // which also counts a pointer-receiver method call on the variable
    // (`v.Inc()`), `x[i] = …` on an array, `x.f = …`, and `for _, x = range`.
    let mut out = HashSet::new();
    let Some(info) = pass.types_info() else {
        return out;
    };
    for file in pass.files() {
        let mut stack = Vec::new();
        walk::preorder_stack(NodeRef::File(file), &mut stack, |n, anc| {
            if let NodeRef::Ident(id) = n {
                if let Some(&obj) = info.uses.get(&id.id) {
                    if !out.contains(&obj)
                        && guff_analysis::typesinternal::is_assigned_or_address_taken(pass, n, anc)
                    {
                        out.insert(obj);
                    }
                }
            }
            true
        });
    }
    out
}

fn var_is_scalar_lvalue_anywhere(pass: &Pass<'_>, obj: ObjectId) -> bool {
    if pass.types_info().is_none() {
        return false;
    }
    let pkg_id = pass.pkg().id.as_str();
    let hit = SCALAR_LVALUES.with(|c| {
        let c = c.borrow();
        (c.0 == pkg_id).then(|| c.1.contains(&obj))
    });
    if let Some(hit) = hit {
        return hit;
    }
    let set = collect_scalar_lvalues(pass);
    let answer = set.contains(&obj);
    SCALAR_LVALUES.with(|c| {
        *c.borrow_mut() = (pkg_id.to_string(), set);
    });
    answer
}

fn limit_ident_is_safe(pass: &Pass<'_>, id: &guff::ast::Ident) -> bool {
    let Some(info) = pass.types_info() else {
        // Without types, keep the old permissive Ident allowance so AST-only
        // runs still suggest safe BasicLit/simple cases; callers already accept
        // BasicLit separately. Conservatively reject bare Idents.
        return false;
    };
    let Some(obj) = info.uses.get(&id.id).copied() else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let ObjectData::Var(v) = artifacts.objects.get(obj) else {
        return false;
    };
    // Exported package-level vars may be mutated in other packages.
    if obj.exported(&artifacts.objects) && is_package_level_obj(pass, obj) {
        return false;
    }
    // PackageVar / Field kinds are still OK if unexported and not mutated here.
    let _ = v;
    !var_is_scalar_lvalue_anywhere(pass, obj)
}

fn limit_is_safe(pass: &Pass<'_>, limit: &Expr) -> bool {
    // Upstream rangeint: `len(s)` of a slice is replaced by `s` first; then the
    // limit must be a constant (`len("")` and `a.ID(13)` are) or an identifier
    // for a variable that is not an exported package var and that no use
    // assigns or takes the address of. Nothing else — not `(n)`, not `s.size`.
    let limit = match limit {
        Expr::CallExpr(call)
            if code::is_call_to(pass, call, "len")
                && call.args.len() == 1
                && matches!(type_kind(pass, &call.args[0]), Some(TypeKind::Slice)) =>
        {
            &call.args[0]
        }
        other => other,
    };
    if expr_has_constant_value(pass, limit) {
        return true;
    }
    match limit {
        Expr::Ident(id) => limit_ident_is_safe(pass, id),
        _ => false,
    }
}

/// Whether the loop index is *read* anywhere in the loop body.
///
/// Upstream `rangeint` deletes `i := ` from the fix when it is not
/// (`rangeint.go`, `if !used && init.Tok == token.DEFINE`): `for i := 0; i < n;
/// i++` with no use of `i` has to become `for range n`, because a range clause
/// that binds `i` and never reads it is `declared and not used` — the rewrite
/// would not compile.
///
/// Resolution is by object, not by name, so an inner `i` shadowing the loop's
/// does not count as a use. An unresolvable index answers `true`: keeping the
/// variable is the conservative half of this decision.
fn index_used_in_body(pass: &Pass<'_>, body: &guff::ast::BlockStmt, index: &Expr) -> bool {
    let Expr::Ident(index_id) = index else {
        return true;
    };
    let Some(index_obj) = ident_obj(pass, index_id) else {
        return true;
    };
    let Some(info) = pass.types_info() else {
        return true;
    };
    let mut used = false;
    walk::inspect(NodeRef::BlockStmt(body), |n| {
        if used {
            return false;
        }
        let Some(NodeRef::Ident(id)) = n else {
            return true;
        };
        // Upstream tests `info.Uses[id] == v`: a *use*, not the definition.
        if info.uses.get(&id.id).copied() == Some(index_obj) {
            used = true;
            return false;
        }
        true
    });
    used
}

/// Upstream's `isScalarLvalue` over the loop body: is the loop variable
/// assigned, incremented or address-taken anywhere in it?
///
/// By **object**, not by name. Upstream reaches each occurrence through
/// `info.Uses[id] == v`, and guff compared `ident_name`, so an inner
/// `for i := 0; i < m; i++` — a different `i` entirely — made the outer loop
/// look like it assigned its own index. Two of beats' tests nest exactly that
/// way.
fn index_is_scalar_lvalue_in(
    pass: &Pass<'_>,
    body: &guff::ast::BlockStmt,
    index: &Expr,
) -> bool {
    let Expr::Ident(index_id) = index else {
        return true;
    };
    let (Some(index_obj), Some(info)) = (ident_obj(pass, index_id), pass.types_info()) else {
        return true;
    };
    // x/tools v0.50: `IsAssignedOrAddressTaken` on each use in the body.
    let mut found = false;
    let mut stack = Vec::new();
    walk::preorder_stack(NodeRef::BlockStmt(body), &mut stack, |n, anc| {
        if found {
            return false;
        }
        if let NodeRef::Ident(id) = n {
            if info.uses.get(&id.id).copied() == Some(index_obj)
                && guff_analysis::typesinternal::is_assigned_or_address_taken(pass, n, anc)
            {
                found = true;
            }
        }
        true
    });
    found
}

/// Upstream's aliasing checks for the `for i = 0; …` spelling only
/// (go.dev/issue/77161): a range loop leaves `i` holding `limit-1` rather
/// than `limit`, and shares one variable across iterations, so the rewrite is
/// only offered when neither the final value nor the variable itself can be
/// observed. With `i := 0` the variable is scoped to the loop (and per
/// iteration since Go 1.22) and the question does not arise.
///
/// x/tools v0.53 `rangeint.go` walks `typeindex.Uses(v)` — every use of the
/// object, wherever it is — and skips the loop if any use
///
/// - (a) comes after the loop (`curId.Node().Pos() > loop.End()`), in any
///   block, not just the loop's own statement list;
/// - (b) lies outside the loop and assigns or takes the address of `i`
///   (`p := &i` before the loop, `i = 5` anywhere outside it);
/// - (c) sits inside a `func` literal that starts after `i`'s declaration —
///   before the loop, in it, or after it; a deferred closure is one of these.
///
/// Keyed on the object, not the name. A local variable's uses are all in
/// the file that declares it, so walking `file` sees every one.
fn index_aliased_or_used_after_loop(
    pass: &Pass<'_>,
    file: &File,
    for_stmt: &ForStmt,
    index: &Expr,
) -> bool {
    let Some(info) = pass.types_info() else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Expr::Ident(id) = index else {
        return false;
    };
    let Some(obj) = info.uses.get(&id.id).copied() else {
        return false;
    };
    let decl_pos = obj.pos(&artifacts.objects) as i64;
    let loop_pos = for_stmt.for_.0;
    let loop_end = for_stmt.body.end().0;
    let mut hit = false;
    let mut stack = Vec::new();
    walk::preorder_stack(NodeRef::File(file), &mut stack, |n, anc| {
        if hit {
            return false;
        }
        let NodeRef::Ident(ident) = n else {
            return true;
        };
        if info.uses.get(&ident.id).copied() != Some(obj) {
            return true;
        }
        let p = ident.pos().0;
        let in_loop = p >= loop_pos && p < loop_end;
        if p > loop_end
            || (!in_loop
                && guff_analysis::typesinternal::is_assigned_or_address_taken(pass, n, anc))
            || anc
                .iter()
                .any(|a| matches!(a, NodeRef::FuncLit(f) if f.ty.pos().0 > decl_pos))
        {
            hit = true;
        }
        true
    });
    hit
}

/// `typeparams.NormalTerms(v.Type())` and the check after it: every term's
/// underlying type is an integer, and the same one. A non-type-parameter type
/// is its own single term; an unconstrained type set has no terms and passes.
fn rangeint_index_type_ok(types: &guff_types::arena::TypeArena, typ: Option<TypeId>) -> bool {
    let Some(typ) = typ else { return true };
    let typ = unalias_readonly(types, typ);
    let terms: Vec<TypeId> = match types.get(typ) {
        TypeData::TypeParam(tp) => {
            let Some(c) = tp.constraint() else { return true };
            let TypeData::Interface(iface) = types.get(c.underlying(types)) else {
                return true;
            };
            match iface.cached_typeset().and_then(|ts| ts.term_types()) {
                Some(ts) => ts,
                None => return true,
            }
        }
        _ => vec![typ],
    };
    let Some(&first) = terms.first() else { return true };
    let u = first.underlying(types);
    if !is_integer(types, u) {
        return false;
    }
    terms.iter().all(|t| t.underlying(types) == u)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TypeKind {
    Slice,
    Array,
    String,
    Struct,
    Map,
    Other,
}

fn type_kind(pass: &Pass<'_>, expr: &Expr) -> Option<TypeKind> {
    let info = pass.types_info()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let typ = info.types.get(&expr.id())?.typ;
    let typ = unalias_readonly(&artifacts.types, typ);
    let under = typ.underlying(&artifacts.types);
    Some(match artifacts.types.get(under) {
        TypeData::Slice(_) => TypeKind::Slice,
        TypeData::Array(_) => TypeKind::Array,
        TypeData::Struct(_) => TypeKind::Struct,
        TypeData::Map(_) => TypeKind::Map,
        _ if is_string(&artifacts.types, under) => TypeKind::String,
        _ => TypeKind::Other,
    })
}

fn type_of(pass: &Pass<'_>, expr: &Expr) -> Option<TypeId> {
    let info = pass.types_info()?;
    if let Some(tav) = info.types.get(&expr.id()) {
        return Some(tav.typ);
    }
    // Range variables (and other defs) may only appear in defs/uses.
    let Expr::Ident(id) = expr else {
        return None;
    };
    let obj = ident_obj(pass, id)?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    obj.typ(&artifacts.objects)
}

fn types_identical(pass: &Pass<'_>, a: TypeId, b: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let mut types = artifacts.types.clone();
    api_identical(&mut types, &artifacts.objects, &artifacts.packages, a, b)
}

fn underlying_map(pass: &Pass<'_>, expr: &Expr) -> Option<TypeId> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let typ = type_of(pass, expr)?;
    let typ = unalias_readonly(&artifacts.types, typ);
    let under = typ.underlying(&artifacts.types);
    match artifacts.types.get(under) {
        TypeData::Map(_) => Some(under),
        _ => None,
    }
}

fn ident_obj(pass: &Pass<'_>, id: &guff::ast::Ident) -> Option<ObjectId> {
    let info = pass.types_info()?;
    info.defs
        .get(&id.id)
        .copied()
        .flatten()
        .or_else(|| info.uses.get(&id.id).copied())
}

fn expr_uses_loop_vars(pass: &Pass<'_>, expr: &Expr, key: &Expr, value: &Expr) -> bool {
    let Some(k_obj) = (match key {
        Expr::Ident(id) => ident_obj(pass, id),
        _ => None,
    }) else {
        return false;
    };
    let Some(v_obj) = (match value {
        Expr::Ident(id) => ident_obj(pass, id),
        _ => None,
    }) else {
        return false;
    };
    let mut used = false;
    walk::inspect(walk::expr_ref(expr), |n| {
        let Some(n) = n else {
            return true;
        };
        if let NodeRef::Ident(id) = n {
            if let Some(obj) = ident_obj(pass, id) {
                if obj == k_obj || obj == v_obj {
                    used = true;
                    return false;
                }
            }
        }
        true
    });
    used
}

/// `!is[*types.Builtin](lookup(pass.TypesInfo, curIfStmt, sym))` — the rewrite
/// writes `min(a, b)`, so `min` has to still *mean* the builtin at that point.
///
/// beats' `x-pack/filebeat/input/awss3` declares its own package-level `min`
/// (which modernize reports separately, as a user-defined one equivalent to the
/// builtin), and while it is there every `min` rewrite in the package is silent
/// upstream — `max`, which nothing shadows, still fires. A local `hour, min :=
/// 3600, 60` shadows it the same way, which is why the lookup starts at the
/// innermost scope rather than at the package.
fn minmax_symbol_is_builtin(pass: &Pass<'_>, sym: &str, pos: u32) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        // No scope information: keep the behaviour the rest of the rule has
        // without types rather than going quiet.
        return true;
    };
    let pkg_scope = artifacts.packages.get(artifacts.type_pkg).scope();
    let scope =
        guff_types::scope::innermost(&artifacts.scopes, pkg_scope, pos).unwrap_or(pkg_scope);
    match guff_types::scope::lookup_parent(&artifacts.scopes, &artifacts.objects, scope, sym, pos) {
        Some((_, obj)) => matches!(
            artifacts.objects.get(obj),
            guff_types::arena::ObjectData::Builtin(_)
        ),
        None => false,
    }
}

fn field_type_is_struct(pass: &Pass<'_>, field: &Field) -> bool {
    let Some(ty) = field.ty.as_ref() else {
        return false;
    };
    type_kind(pass, ty) == Some(TypeKind::Struct)
}

fn check_rangeint(pass: &Pass<'_>, file: &File, for_stmt: &ForStmt, pending: &mut Vec<Diagnostic>) {
    let pos = for_stmt.for_.0 as u32;
    if !go_at_least(pass, pos, "go1.22") {
        return;
    }
    let Some(Stmt::AssignStmt(init)) = for_stmt.init.as_deref() else {
        return;
    };
    if init.lhs.len() != 1 || init.rhs.len() != 1 {
        return;
    }
    if init.tok != Some(Token::DEFINE) && init.tok != Some(Token::ASSIGN) {
        return;
    }
    let Some(index_name) = ident_name(&init.lhs[0]) else {
        return;
    };
    if !code::is_integer_constant(pass, &init.rhs[0], 0) {
        return;
    }
    let Some(Expr::BinaryExpr(BinaryExpr { x, op, y, .. })) = for_stmt.cond.as_ref() else {
        return;
    };
    if *op != Token::LSS || ident_name(x) != Some(index_name) {
        return;
    }
    let Some(post) = for_stmt.post.as_deref() else {
        return;
    };
    if !is_simple_inc(post, index_name) {
        return;
    }
    if !limit_is_safe(pass, y) {
        return;
    }
    // A package var may be read anywhere; a named result is read after the
    // loop by the implicit return (go.dev/issue/76880).
    let index_var = match &init.lhs[0] {
        Expr::Ident(id) => ident_obj(pass, id),
        _ => None,
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    let Some(index_var) = index_var else {
        return;
    };
    let ObjectData::Var(v) = artifacts.objects.get(index_var) else {
        return;
    };
    if matches!(v.kind(), VarKind::Package | VarKind::Result) {
        return;
    }
    // Upstream: reject if the loop index is assigned or address-taken in the body
    // (`for range int` ignores such assignments).
    if index_is_scalar_lvalue_in(pass, &for_stmt.body, &init.lhs[0]) {
        return;
    }
    // Upstream: for `for i = 0; …` (ASSIGN), skip if `i` is used after the
    // loop, assigned or address-taken outside it, or captured by a closure.
    if init.tok == Some(Token::ASSIGN)
        && index_aliased_or_used_after_loop(pass, file, for_stmt, &init.lhs[0])
    {
        return;
    }
    // golang/go#78571: a type-parameter index ranges only if every term of
    // its type set has the same, integer, underlying type.
    if !rangeint_index_type_ok(&artifacts.types, Some(v.typ())) {
        return;
    }
    // `limit`: `len(s)` of a slice ranges over `s` itself.
    let limit: &Expr = match y.as_ref() {
        Expr::CallExpr(call)
            if code::is_call_to(pass, call, "len")
                && call.args.len() == 1
                && matches!(type_kind(pass, &call.args[0]), Some(TypeKind::Slice)) =>
        {
            &call.args[0]
        }
        other => other,
    };
    let Some(limit_text) = expr_text_src(pass, limit) else {
        return;
    };
    // A constant limit may need converting to the index's type: `for i :=
    // int8(0); i < 10` ranges over `int8(10)`, and `i < 1e3` over `int(1e3)`.
    let (before_limit, after_limit) = rangeint_limit_conversion(pass, file, init, limit);
    // x/tools v0.53 (go.dev/issue/82954): a conversion the fix would have to
    // write as `_Ctype_int(10)` names a type the user's source cannot see.
    if !before_limit.is_empty() {
        let t_var = pass.types_info().and_then(|info| info.types.get(&init.rhs[0].id()).map(|tv| tv.typ));
        if t_var.is_some_and(|t| has_cgo_type(&artifacts.types, &artifacts.objects, t)) {
            return;
        }
    }

    let end = post.end().0 as u32;
    let lim_pos = limit.pos().0 as u32;
    let lim_end = limit.end().0 as u32;
    let mut text_edits = Vec::new();
    // If i is no longer used, delete "i := ".
    if init.tok == Some(Token::DEFINE) && !index_used_in_body(pass, &for_stmt.body, &init.lhs[0]) {
        text_edits.push(TextEdit {
            pos: init.lhs[0].pos().0 as u32,
            end: init.rhs[0].pos().0 as u32,
            new_text: String::new(),
            empty_non_nil: false,
        });
    }
    // for i := 0; i < limit; i++ {}
    //     -----              ---
    //          -------
    // for i := range  limit      {}
    text_edits.push(TextEdit {
        pos: init.rhs[0].pos().0 as u32,
        end: lim_pos,
        new_text: "range ".into(),
        empty_non_nil: false,
    });
    text_edits.push(TextEdit::bytes(lim_pos, lim_pos, before_limit));
    text_edits.push(TextEdit { pos: lim_end, end, new_text: String::new(), empty_non_nil: false });
    text_edits.push(TextEdit::bytes(lim_end, lim_end, after_limit));

    // Upstream reports the *init statement*, not the `for` keyword
    // (`Pos: init.Pos()`, `End: loop.Post.End()`) — the range of text the fix
    // rewrites. Four columns to the right of where guff was pointing.
    let report_pos = init.lhs[0].pos().0 as u32;

    pending.push(Diagnostic {
        pos: report_pos,
        end,
        category: String::new(),
        message: "for loop can be modernized using range over int".into(),
        suggested_fixes: vec![SuggestedFix {
            message: format!("Replace for loop with range {limit_text}"),
            text_edits,
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

/// The `T(` … `)` upstream wraps a constant limit in. `T` is the type of the
/// init's `0`, written with the file's import names; the wrap is dropped when
/// the limit, type-checked *on its own* (`types.CheckExpr`), is an integer
/// assignable to `T` — after defaulting, unless the loop assigns an existing
/// variable. go/types records a constant operand at its converted type, so the
/// standalone type is recomputed here from the syntax ([`standalone_const_type`]).
fn rangeint_limit_conversion(
    pass: &Pass<'_>,
    file: &File,
    init: &AssignStmt,
    limit: &Expr,
) -> (String, String) {
    let none = (String::new(), String::new());
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return none;
    };
    if !info.types.get(&limit.id()).is_some_and(|tv| tv.val.is_some()) {
        return none;
    }
    let Some(t_var) = info.types.get(&init.rhs[0].id()).map(|tv| tv.typ) else {
        return none;
    };
    let types = &artifacts.types;
    let qf = guff_analysis::typesinternal::file_qualifier(file, artifacts.type_pkg);
    let conv = (
        format!(
            "{}(",
            guff_types::typestring::type_string(types, &artifacts.objects, &artifacts.packages, t_var, Some(&qf))
        ),
        ")".to_string(),
    );
    let Some(t_limit) = standalone_const_type(pass, limit) else {
        return conv;
    };
    let assignable = match t_limit {
        ConstType::Untyped(k) if !matches!(k, BasicKind::UntypedInt | BasicKind::UntypedRune) => false,
        // An untyped integer constant assigned to an existing variable: any
        // integer type takes it.
        ConstType::Untyped(_) if init.tok == Some(Token::ASSIGN) => is_integer(types, t_var),
        // `types.Default`: int for an untyped int, rune (int32) for a rune —
        // and only a basic type (not a named one over it) is that type.
        ConstType::Untyped(k) => {
            let want = if k == BasicKind::UntypedRune { BasicKind::Int32 } else { BasicKind::Int };
            matches!(types.get(unalias_readonly(types, t_var)), TypeData::Basic(b) if b.kind() == want)
        }
        ConstType::Typed(tl) => {
            is_integer(types, tl) && unalias_readonly(types, tl) == unalias_readonly(types, t_var)
        }
    };
    if assignable {
        none
    } else {
        conv
    }
}

/// x/tools v0.53 `hasCgoType`: does `TypeString(t)` mention a cgo-generated
/// type (`_Ctype_*`, `_Cfunc_*`)? Those names exist only in the cooked files
/// the analysis sees, so a fix that writes one out does not compile in the
/// user's source. Named and alias types answer by their own name and type
/// arguments, as `TypeString` formats them — never by what they stand for.
fn has_cgo_type(
    types: &guff_types::arena::TypeArena,
    objects: &guff_types::arena::ObjectArena,
    t: TypeId,
) -> bool {
    let rec = |t: TypeId| has_cgo_type(types, objects, t);
    let named_or_alias = |obj: ObjectId, targs: Option<&guff_types::typelists::TypeList>| {
        let name = obj.name(objects);
        name.starts_with("_Ctype_")
            || name.starts_with("_Cfunc_")
            || targs.is_some_and(|l| (0..l.len()).any(|i| rec(l.at(i))))
    };
    match types.get(t) {
        TypeData::Named(n) => named_or_alias(n.obj(), n.instance().map(|i| &i.targs)),
        TypeData::Alias(a) => named_or_alias(a.obj(), a.type_args()),
        TypeData::Pointer(p) => rec(p.elem()),
        TypeData::Slice(x) => rec(x.elem()),
        TypeData::Array(x) => rec(x.elem()),
        TypeData::Chan(x) => rec(x.elem()),
        TypeData::Map(m) => rec(m.key()) || rec(m.elem()),
        TypeData::Struct(st) => (0..st.num_fields()).any(|i| st.field(i).typ(objects).is_some_and(rec)),
        TypeData::Interface(it) => {
            (0..it.num_explicit_methods()).any(|i| it.explicit_method(i).typ(objects).is_some_and(rec))
                || (0..it.num_embeddeds()).any(|i| rec(it.embedded_type(i)))
        }
        // Recv is reached from Interface; value types are not generic signatures.
        TypeData::Signature(sig) => {
            sig.params().is_some_and(|p| rec(p)) || sig.results().is_some_and(|r| rec(r))
        }
        TypeData::Tuple(tu) => (0..tu.len()).any(|i| tu.at(i).typ(objects).is_some_and(rec)),
        TypeData::Union(u) => (0..u.len()).any(|i| rec(u.term(i).typ())),
        // TypeString formats Basic and TypeParam by their own Go name.
        TypeData::Basic(_) | TypeData::TypeParam(_) => false,
    }
}

#[derive(Clone, Copy)]
enum ConstType {
    Untyped(BasicKind),
    Typed(TypeId),
}

/// The type `types.CheckExpr` gives a constant expression written alone: a
/// literal is untyped, a named constant has its declared type, a conversion
/// its target type, and an operator combines its operands (the typed side
/// wins; two untyped sides take the larger kind). `None` when the shape is
/// not one of these — the caller then keeps the conversion, as upstream does
/// when `CheckExpr` fails.
fn standalone_const_type(pass: &Pass<'_>, e: &Expr) -> Option<ConstType> {
    let info = pass.types_info()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let types = &artifacts.types;
    let of_type = |t: TypeId| match types.get(t) {
        TypeData::Basic(b)
            if matches!(
                b.kind(),
                BasicKind::UntypedInt
                    | BasicKind::UntypedRune
                    | BasicKind::UntypedFloat
                    | BasicKind::UntypedComplex
                    | BasicKind::UntypedBool
                    | BasicKind::UntypedString
            ) =>
        {
            ConstType::Untyped(b.kind())
        }
        _ => ConstType::Typed(t),
    };
    let const_obj = |obj: ObjectId| {
        matches!(artifacts.objects.get(obj), ObjectData::Const(_))
            .then(|| obj.typ(&artifacts.objects).map(of_type))
            .flatten()
    };
    match e {
        Expr::ParenExpr(p) => standalone_const_type(pass, &p.x),
        Expr::BasicLit(l) => match l.kind {
            Some(Token::INT) => Some(ConstType::Untyped(BasicKind::UntypedInt)),
            Some(Token::FLOAT) => Some(ConstType::Untyped(BasicKind::UntypedFloat)),
            Some(Token::CHAR) => Some(ConstType::Untyped(BasicKind::UntypedRune)),
            Some(Token::IMAG) => Some(ConstType::Untyped(BasicKind::UntypedComplex)),
            _ => None,
        },
        Expr::Ident(id) => const_obj(*info.uses.get(&id.id)?),
        Expr::SelectorExpr(sel) => const_obj(*info.uses.get(&sel.sel.id)?),
        // A conversion has its target type; a constant `len`/`cap` (or
        // `unsafe.Sizeof`…) call is typed too (`len("")` is an `int`).
        // `real`/`imag`/`complex` of untyped operands stay untyped: not handled.
        Expr::CallExpr(c) => {
            let fun = info.types.get(&c.fun.id())?;
            let typed = fun.mode == OperandMode::TypeExpr
                || code::is_call_to_any(pass, c, &["len", "cap", "unsafe.Sizeof", "unsafe.Alignof", "unsafe.Offsetof"]);
            typed
                .then(|| info.types.get(&c.id).map(|tv| ConstType::Typed(tv.typ)))
                .flatten()
        }
        Expr::UnaryExpr(u) => standalone_const_type(pass, &u.x),
        Expr::BinaryExpr(b) => {
            let (x, y) = (standalone_const_type(pass, &b.x)?, standalone_const_type(pass, &b.y)?);
            let rank = |k: BasicKind| match k {
                BasicKind::UntypedInt => 0,
                BasicKind::UntypedRune => 1,
                BasicKind::UntypedFloat => 2,
                _ => 3,
            };
            Some(match (x, y) {
                (ConstType::Untyped(kx), ConstType::Untyped(ky)) => {
                    if rank(kx) >= rank(ky) { x } else { y }
                }
                (ConstType::Typed(_), _) => x,
                (_, ConstType::Typed(_)) => y,
            })
        }
        _ => None,
    }
}

/// `isSimpleAssign` (x/tools `modernize/minmax.go:275`): `lhs = rhs` **or**
/// `lhs := rhs`, one name and one value.
fn simple_assign(stmt: &Stmt) -> Option<&AssignStmt> {
    match stmt {
        Stmt::AssignStmt(a)
            if matches!(a.tok, Some(Token::ASSIGN | Token::DEFINE))
                && a.lhs.len() == 1
                && a.rhs.len() == 1 =>
        {
            Some(a)
        }
        _ => None,
    }
}

/// The checks that read a statement's **neighbour** rather than the statement
/// itself, run over every list a statement can sit in.
///
/// Upstream reaches the neighbour with `Cursor.PrevSibling`/`NextSibling`,
/// which is a statement whenever the parent edge is `BlockStmt_List`,
/// `CaseClause_Body` or `CommClause_Body` — the comment in
/// `slicescontains.go` spells the three out. guff dispatched these three
/// checks from `NodeRef::BlockStmt` alone, so every pair written inside a
/// `switch` or `select` case was invisible: measured against golangci-lint
/// 2.12.2, guff missed `minmax`, `slicescontains` and `waitgroupgo` in both
/// clause kinds while agreeing on all three in a plain block.
///
/// `stringsseq` is deliberately absent: upstream gates it on
/// `ek == edge.BlockStmt_List` (`stringsseq.go:78`), and golangci really does
/// stay silent on the same pair inside a case body.
///
/// The first statement of a `CommClause` has the clause's `Comm` as its
/// upstream previous sibling; passing `body` rather than the whole clause
/// keeps that out of reach, which is what minmax's explicit
/// `edge.CommClause_Comm` rejection does upstream.
fn check_stmt_list(
    pass: &Pass<'_>,
    file: &File,
    options: &ModernizeOptions,
    list: &[Stmt],
    pending: &mut Vec<Diagnostic>,
) {
    if enabled(options, "minmax") {
        let before = pending.len();
        check_minmax_block(pass, file, list, pending);
        stamp_category(pending, before, "minmax");
    }
    if enabled(options, "slicescontains") {
        let before = pending.len();
        check_slicescontains(pass, file, list, pending);
        stamp_category(pending, before, "slicescontains");
    }
    if enabled(options, "waitgroupgo") {
        let before = pending.len();
        check_waitgroupgo(pass, file, list, pending);
        stamp_category(pending, before, "waitgroupgo");
    }
}

/// minmax's **pattern 2** (x/tools `modernize/minmax.go:139-207`), which guff
/// did not have at all:
///
/// ```go
/// v := x
/// if v > y {
///     v = y
/// }
/// ```
///
/// It needs the statement *above* the `if`, so it runs over blocks rather than
/// over `IfStmt` nodes. Its message says "if statement", where pattern 1's says
/// "if/else statement" — the two are told apart by that word alone, and
/// syncthing writes the second form nine times.
///
/// A `select` comm clause (`case v := <-ch:`) cannot be rewritten and upstream
/// rejects it explicitly (`edge.CommClause_Comm`); here it is excluded for
/// free, because that assignment is the clause's `Comm` and never a member of
/// the statement list handed to this function — see [`check_stmt_list`].
fn check_minmax_block(pass: &Pass<'_>, file: &File, list: &[Stmt], pending: &mut Vec<Diagnostic>) {
    for i in 1..list.len() {
        let Stmt::IfStmt(if_stmt) = &list[i] else {
            continue;
        };
        if if_stmt.init.is_some() || if_stmt.else_.is_some() {
            continue;
        }
        if !go_at_least(pass, if_stmt.if_.0 as u32, "go1.21") {
            continue;
        }
        let Expr::BinaryExpr(compare) = &if_stmt.cond else {
            continue;
        };
        let Some(mut sign) = inequality_sign(compare.op) else {
            continue;
        };
        // x/tools v0.50: `typesinternal.NoEffects(info, compare)`.
        if expr_has_effects(pass, &if_stmt.cond) {
            continue;
        }
        let Some(tassign) = is_assign_block(&if_stmt.body) else {
            continue;
        };
        let Some(fassign) = simple_assign(&list[i - 1]) else {
            continue;
        };
        let lhs = &tassign.lhs[0];
        let rhs = &tassign.rhs[0];
        let lhs0 = &fassign.lhs[0];
        let rhs0 = &fassign.rhs[0];
        if !code::equal_syntax(lhs, lhs0) {
            continue;
        }
        let mut a = compare.x.as_ref();
        let mut b = compare.y.as_ref();
        if code::equal_syntax(rhs, a)
            && (code::equal_syntax(rhs0, b) || code::equal_syntax(lhs0, b))
        {
            // keep sign
        } else if (code::equal_syntax(rhs0, a) || code::equal_syntax(lhs0, a))
            && code::equal_syntax(rhs, b)
        {
            sign = -sign;
        } else {
            continue;
        }
        // `maybeNaN(tLHS)` — upstream asks the *assigned* variable's type, once,
        // before either pattern runs.
        if !minmax_lhs_not_nan(pass, lhs) {
            continue;
        }
        // `lhs0` was allowed to stand in for `rhs0` in the matching above, but
        // the fix must not write `v = min(v, y)`: the `=` could have been a `:=`.
        if code::equal_syntax(lhs0, a) {
            a = rhs0;
        } else if code::equal_syntax(lhs0, b) {
            b = rhs0;
        }
        let sym = if sign < 0 { "min" } else { "max" };
        if !minmax_symbol_is_builtin(pass, sym, if_stmt.if_.0 as u32) {
            continue; // min/max function is shadowed
        }
        // x/tools v0.53.0: "If lhs0 is newly defined (x := a), ensure x is
        // still used outside ifStmt so replacing "x := a; if x < b { x = b }"
        // with "x := max(a, b)" does not leave x unused" —
        // `moreiters.Every(index.Uses(info.Defs[lhs0]), curIfStmt.Contains)`.
        // `x`'s scope starts after `list[i - 1]`, so a use outside the `if` can
        // only be in a later statement of the same list. No object (`Every`
        // over nothing) skips too.
        if fassign.tok == Some(Token::DEFINE) && !minmax_defined_var_used_after(pass, lhs0, &list[i + 1..]) {
            continue;
        }
        let (Some(lhs_text), Some(a_text), Some(b_text)) = (
            expr_text_src(pass, lhs),
            expr_text_src(pass, a),
            expr_text_src(pass, b),
        ) else {
            continue;
        };
        let tok_text = if fassign.tok == Some(Token::DEFINE) {
            ":="
        } else {
            "="
        };
        let fix_pos = lhs0.pos().0 as u32;
        let fix_end = if_stmt.body.rbrace.0 as u32 + 1;
        pending.push(Diagnostic {
            // `Pos: compare.Pos()`, like pattern 1.
            pos: compare.x.pos().0 as u32,
            end: compare.y.end().0 as u32,
            category: String::new(),
            message: format!("if statement can be modernized using {sym}"),
            suggested_fixes: vec![SuggestedFix {
                // Upstream's two patterns have their fix messages the other way
                // round from their diagnostics; this is theirs, not a slip.
                message: format!("Replace if/else with {sym}"),
                text_edits: vec![TextEdit {
                    pos: fix_pos,
                    end: fix_end,
                    // Replace "x := a; if ... {}" with "x = min(...)", keeping
                    // the comments of each half with its argument.
                    new_text: format!(
                        "{lhs_text} {tok_text} {sym}({}{})",
                        minmax_call_arg(pass, file, &a_text, false, fix_pos, if_stmt.if_.0 as u32),
                        minmax_call_arg(pass, file, &b_text, true, if_stmt.if_.0 as u32, fix_end),
                    ),
                    empty_non_nil: false,
                }],
            }],
            related: Vec::new(),
            url: String::new(),
            severity: String::new(),
            ..Diagnostic::default()
        });
    }
}

fn is_assign_block(body: &guff::ast::BlockStmt) -> Option<&AssignStmt> {
    if body.list.len() != 1 {
        return None;
    }
    match &body.list[0] {
        Stmt::AssignStmt(a)
            if a.tok == Some(Token::ASSIGN) && a.lhs.len() == 1 && a.rhs.len() == 1 =>
        {
            Some(a)
        }
        _ => None,
    }
}

fn inequality_sign(op: Token) -> Option<i32> {
    match op {
        Token::LSS | Token::LEQ => Some(-1),
        Token::GTR | Token::GEQ => Some(1),
        _ => None,
    }
}

/// Where `astutil.DocComment(decl)` starts, found in the source text.
///
/// The production typecheck parses without `PARSE_COMMENTS`, so `FuncDecl.doc`
/// is always `None` here (see `funlen`'s note). Go's parser attaches a doc
/// comment only when it ends on the line immediately above the declaration,
/// which is the run this walks back over.
///
/// Only `//` runs. A `/* … */` doc comment would be left behind by the fix;
/// no corpus target writes one over a `func min`.
fn doc_comment_start(file: &File, src: Option<&[u8]>, decl_pos: u32) -> u32 {
    let Some(src) = src else {
        return decl_pos;
    };
    let base = file.file_start.0;
    let Ok(mut off) = usize::try_from(i64::from(decl_pos) - base) else {
        return decl_pos;
    };
    if off > src.len() {
        return decl_pos;
    }
    loop {
        // Start of the line holding `off`.
        let line_start = src[..off].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        if line_start == 0 {
            break;
        }
        // The line above it.
        let prev_end = line_start - 1;
        let prev_start = src[..prev_end]
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |i| i + 1);
        let line = &src[prev_start..prev_end];
        let trimmed = {
            let mut i = 0;
            while i < line.len() && (line[i] == b' ' || line[i] == b'\t') {
                i += 1;
            }
            &line[i..]
        };
        if !trimmed.starts_with(b"//") {
            break;
        }
        off = prev_start;
    }
    let line_start = src[..off].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    u32::try_from(base + line_start as i64).unwrap_or(decl_pos)
}

/// Whether the variable `lhs` defines (`info.Defs[lhs]`) has a use in `rest`.
/// `false` when `lhs` is not an identifier or defines nothing.
fn minmax_defined_var_used_after(pass: &Pass<'_>, lhs: &Expr, rest: &[Stmt]) -> bool {
    let Expr::Ident(id) = lhs else {
        return false;
    };
    let Some(info) = pass.types_info() else {
        return false;
    };
    let Some(obj) = info.defs.get(&id.id).copied().flatten() else {
        return false;
    };
    let mut used = false;
    for stmt in rest {
        walk::inspect(walk::stmt_ref(stmt), |n| {
            if used {
                return false;
            }
            if let Some(NodeRef::Ident(u)) = n {
                if info.uses.get(&u.id).copied() == Some(obj) {
                    used = true;
                    return false;
                }
            }
            true
        });
        if used {
            break;
        }
    }
    used
}

/// `maybeNaN` (x/tools v0.53.0 `modernize/minmax.go`): whether `typ` is, or
/// may be, a floating-point type. Upstream takes `typeparams.TypeSetOf(t)`:
/// an unrestricted set (no type terms: `any`, `comparable`, `fmt.Stringer`, an
/// ill-formed constraint) fails safe (true); otherwise it is NaN-capable when
/// **any** term's underlying type is a float. So `T ~int | ~int64` is not
/// (v0.52.0's core-type version said it was), `T ~int | ~float64` is.
///
/// Used by both minmax `if` patterns (on the assigned variable's type, once,
/// as upstream does before calling `check`) and by the user-defined min/max
/// removal (on each parameter's type).
fn minmax_maybe_nan(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return true;
    };
    let ta = &artifacts.types;
    match minmax_type_set(ta, typ) {
        None => true,
        Some(terms) => terms
            .into_iter()
            .any(|term| is_float(ta, unalias_readonly(ta, term).underlying(ta))),
    }
}

/// `typeparams.TypeSetOf(t)`, read-only, for [`minmax_maybe_nan`] only: the
/// term types, or `None` when the set is unrestricted.
///
/// A named type stands for its underlying type; a type parameter for its
/// constraint; an interface for its normalized terms; anything else is the
/// single term `{t}`. guff-types builds a type parameter's implicit constraint
/// interface lazily (`type_param_iface` needs `&mut`), so the bound is read
/// directly: a bound that is not an interface (`[T MyInt]`) is the single-term
/// set `{MyInt}`, which is what go/types' implicit `interface{ MyInt }` holds.
/// A type set that was never computed counts as unrestricted (fail safe).
fn minmax_type_set(ta: &guff_types::arena::TypeArena, typ: TypeId) -> Option<Vec<TypeId>> {
    let mut t = unalias_readonly(ta, typ);
    if let TypeData::Named(_) = ta.get(t) {
        t = t.underlying(ta);
    }
    let iface = match ta.get(t) {
        TypeData::TypeParam(tp) => {
            let bound = unalias_readonly(ta, tp.constraint()?);
            let bu = bound.underlying(ta);
            if !matches!(ta.get(bu), TypeData::Interface(_)) {
                return Some(vec![bound]);
            }
            bu
        }
        TypeData::Interface(_) => t,
        _ => return Some(vec![t]),
    };
    let TypeData::Interface(i) = ta.get(iface) else {
        return None;
    };
    i.cached_typeset()?.term_types()
}

/// `info.TypeOf(lhs)` for minmax's `if a < b { lhs = rhs }`, then
/// `!maybeNaN(tLHS)`. A blank `_` has no type, and upstream then skips the
/// statement altogether (`tLHS != nil && ...`).
fn minmax_lhs_not_nan(pass: &Pass<'_>, lhs: &Expr) -> bool {
    type_of(pass, lhs).is_some_and(|t| !minmax_maybe_nan(pass, t))
}

/// `checkMinMaxPattern`: an `if cmp { return t }` whose "false" result is `f`,
/// where `{t, f}` are the comparison's operands and the direction spells
/// `funcName`.
fn minmax_pattern_is(
    if_stmt: &IfStmt,
    false_result: &Expr,
    func_name: &str,
    params: (&str, &str),
) -> bool {
    let Expr::BinaryExpr(cmp) = &if_stmt.cond else {
        return false;
    };
    if if_stmt.body.list.len() != 1 {
        return false;
    }
    let Stmt::ReturnStmt(then_ret) = &if_stmt.body.list[0] else {
        return false;
    };
    if then_ret.results.len() != 1 {
        return false;
    }
    let Some(mut sign) = inequality_sign(cmp.op) else {
        return false;
    };
    let t = &then_ret.results[0];
    let f = false_result;
    // x/tools v0.50: both operands are identifiers, and they are the two
    // parameters, in either order.
    let (Expr::Ident(xi), Expr::Ident(yi)) = (cmp.x.as_ref(), cmp.y.as_ref()) else {
        return false;
    };
    if !((params.0 == xi.name && params.1 == yi.name)
        || (params.0 == yi.name && params.1 == xi.name))
    {
        return false;
    }
    let x = cmp.x.as_ref();
    let y = cmp.y.as_ref();
    if code::equal_syntax(t, x) && code::equal_syntax(f, y) {
        // keep sign
    } else if code::equal_syntax(t, y) && code::equal_syntax(f, x) {
        sign = -sign;
    } else {
        return false;
    }
    let spells = if sign < 0 { "min" } else { "max" };
    spells == func_name
}

/// `hasMinMaxLogic`: one `if/else`, or an `if` followed by a `return`.
fn minmax_body_is(body: &BlockStmt, func_name: &str, params: (&str, &str)) -> bool {
    if body.list.len() == 1 {
        if let Stmt::IfStmt(if_stmt) = &body.list[0] {
            if let Some(Stmt::BlockStmt(else_block)) = if_stmt.else_.as_deref() {
                if else_block.list.len() == 1 {
                    if let Stmt::ReturnStmt(else_ret) = &else_block.list[0] {
                        if else_ret.results.len() == 1 {
                            return minmax_pattern_is(if_stmt, &else_ret.results[0], func_name, params);
                        }
                    }
                }
            }
        }
    }
    if body.list.len() == 2 {
        if let (Stmt::IfStmt(if_stmt), Stmt::ReturnStmt(ret)) = (&body.list[0], &body.list[1]) {
            if if_stmt.else_.is_none() && ret.results.len() == 1 {
                return minmax_pattern_is(if_stmt, &ret.results[0], func_name, params);
            }
        }
    }
    false
}

/// minmax's *other* arm: a package-level `func min`/`func max` that the
/// built-in already does.
///
/// `checkUserDefinedMinMax` looks the name up in the **package scope**, so a
/// method or a local named `min` is not it, and reports the whole declaration.
/// guff had only the if/else arm, and beats writes three of these.
fn check_user_defined_minmax(pass: &Pass<'_>, pending: &mut Vec<Diagnostic>) {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    for file in pass.files() {
        for decl in &file.decls {
            let Decl::FuncDecl(fd) = decl else {
                continue;
            };
            // Package scope: a method is not in it.
            if fd.recv.is_some() {
                continue;
            }
            let name = fd.name.name.as_str();
            if name != "min" && name != "max" {
                continue;
            }
            let Some(body) = fd.body.as_ref() else {
                continue;
            };
            let pos = fd.ty.func.0 as u32;
            if !go_at_least(pass, pos, "go1.21") {
                continue;
            }
            let Some(obj) = code::object_of(pass, &fd.name) else {
                continue;
            };
            if !minmax_user_func_only_called_directly(pass, obj) {
                continue;
            }
            let Some(sig) = obj.typ(&artifacts.objects) else {
                continue;
            };
            let params = signature_params(&artifacts.types, sig);
            let results = signature_results(&artifacts.types, sig);
            // "Only consider the most common case: exactly 2 parameters."
            if tuple_len(&artifacts.types, params) != 2
                || tuple_len(&artifacts.types, results) != 1
            {
                continue;
            }
            let Some(params) = params else {
                continue;
            };
            let mut nan = false;
            for i in 0..2 {
                let var = tuple_at(&artifacts.types, params, i);
                match var.typ(&artifacts.objects) {
                    Some(t) => nan |= minmax_maybe_nan(pass, t),
                    None => nan = true,
                }
            }
            if nan {
                continue;
            }
            // `sig.Params().At(i).Name()`: "" for an unnamed parameter.
            let names: Vec<&str> = fd
                .ty
                .params
                .iter()
                .flat_map(|fl| fl.list.iter())
                .flat_map(|f| {
                    if f.names.is_empty() {
                        vec![""]
                    } else {
                        f.names.iter().map(|n| n.name.as_str()).collect()
                    }
                })
                .collect();
            let (Some(&p0), Some(&p1)) = (names.first(), names.get(1)) else {
                continue;
            };
            if !minmax_body_is(body, name, (p0, p1)) {
                continue;
            }
            // The fix deletes the declaration, doc comment and all — which is
            // safe precisely because the calls then resolve to the built-in.
            // `compat/fix/` confirms the tree still builds afterwards.
            let decl_end = fd.body.as_ref().map_or(pos, |b| b.rbrace.0 as u32 + 1);
            let src = refactor::file_source(pass, file);
            let doc_pos = doc_comment_start(file, src, pos);
            // A plain `{pos, decl.End()}` edit, not `DeleteStmt`: upstream
            // leaves the newline after the closing brace in place.
            let edits = vec![TextEdit {
                pos: doc_pos,
                end: decl_end,
                new_text: String::new(),
                empty_non_nil: false,
            }];
            pending.push(Diagnostic {
                // `Pos: decl.Pos()` — the `func` keyword, *not* the doc comment
                // the fix starts at.
                pos,
                end: decl_end,
                category: String::new(),
                message: format!(
                    "user-defined {name} function is equivalent to built-in {name} and can be removed"
                ),
                suggested_fixes: vec![SuggestedFix {
                    message: format!("Remove user-defined {name} function"),
                    text_edits: edits,
                }],
                related: Vec::new(),
                url: String::new(),
                severity: String::new(),
                ..Diagnostic::default()
            });
        }
    }
}

/// x/tools v0.53.0 `checkUserDefinedMinMax`: "Built-ins cannot be used as
/// function values or explicitly instantiated. Require every reference to be
/// a direct call, allowing parentheses around the callee", and "Built-in
/// min/max calls cannot discard their results" — a call that is an
/// `ExprStmt` (parenthesized or not), a `defer` or a `go` disqualifies the
/// function. Every use of `func` in the package is checked (`index.Uses`).
fn minmax_user_func_only_called_directly(pass: &Pass<'_>, func: ObjectId) -> bool {
    let Some(info) = pass.types_info() else {
        return false;
    };
    let is_func = |e: &Expr| match unparen_expr(e) {
        Expr::Ident(id) => info.uses.get(&id.id).copied() == Some(func),
        _ => false,
    };
    let called_by = |e: &Expr| match unparen_expr(e) {
        Expr::CallExpr(c) => is_func(&c.fun),
        _ => false,
    };
    let mut uses = 0usize;
    let mut direct = 0usize;
    let mut discarded = false;
    for file in pass.files() {
        walk::inspect(NodeRef::File(file), |n| {
            match n {
                Some(NodeRef::Ident(id)) if info.uses.get(&id.id).copied() == Some(func) => uses += 1,
                Some(NodeRef::CallExpr(c)) if is_func(&c.fun) => direct += 1,
                Some(NodeRef::ExprStmt(es)) if called_by(&es.x) => discarded = true,
                Some(NodeRef::GoStmt(g)) if is_func(&g.call.fun) => discarded = true,
                Some(NodeRef::DeferStmt(d)) if is_func(&d.call.fun) => discarded = true,
                _ => {}
            }
            true
        });
    }
    !discarded && uses == direct
}

/// Every `if` that is the `else` branch of another `if`, by address.
/// `callArg`: a min/max argument preceded by the comments written in
/// `[start, end]` of the statements it came from (`allComments`, one per line,
/// on a line of their own), and by `, ` when it is the second.
fn minmax_call_arg(
    pass: &Pass<'_>,
    file: &File,
    arg: &str,
    second: bool,
    start: u32,
    end: u32,
) -> String {
    let mut comments = String::new();
    for cg in guff_analysis::comments::file_comments(pass, file) {
        for co in &cg.list {
            // `astutil.Comments(file, start, end)`: overlapping the range.
            if co.end().0 as u32 >= start && co.pos().0 as u32 <= end {
                comments.push_str(&co.text);
                comments.push('\n');
            }
        }
    }
    format!(
        "{}{}{comments}{arg}",
        if second { ", " } else { "" },
        if comments.is_empty() { "" } else { "\n" },
    )
}

/// Syntax that two per-file checks need before the main walk, gathered in
/// one preorder walk instead of one each.
struct FileScan<'a> {
    /// The `if`s that are another `if`'s `else` branch: minmax skips them
    /// (`curIfStmt.ParentEdgeKind() == edge.IfStmt_Else`).
    else_ifs: HashSet<*const IfStmt>,
    /// The (unparenthesised) identifier on the LHS of every single-LHS `+=`,
    /// in preorder: stringsbuilder's candidate scan. Only filled when
    /// `want_add_assigns`.
    add_assign_lhs: Vec<&'a Ident>,
}

fn scan_file(file: &File, want_add_assigns: bool) -> FileScan<'_> {
    let mut out = FileScan {
        else_ifs: HashSet::new(),
        add_assign_lhs: Vec::new(),
    };
    walk::preorder(NodeRef::File(file), |n| {
        match n {
            NodeRef::IfStmt(s) => {
                if let Some(Stmt::IfStmt(e)) = s.else_.as_deref() {
                    out.else_ifs.insert(&*e as *const IfStmt);
                }
            }
            NodeRef::AssignStmt(assign) if want_add_assigns => {
                if assign.tok == Some(Token::AddAssign) && assign.lhs.len() == 1 {
                    if let Expr::Ident(id) = unparen_expr(&assign.lhs[0]) {
                        out.add_assign_lhs.push(id);
                    }
                }
            }
            _ => {}
        }
        true
    });
    out
}

fn check_minmax(pass: &Pass<'_>, file: &File, if_stmt: &IfStmt, pending: &mut Vec<Diagnostic>) {
    if if_stmt.init.is_some() {
        return;
    }
    let pos = if_stmt.if_.0 as u32;
    if !go_at_least(pass, pos, "go1.21") {
        return;
    }
    let Expr::BinaryExpr(compare) = &if_stmt.cond else {
        return;
    };
    let Some(mut sign) = inequality_sign(compare.op) else {
        return;
    };
    // x/tools v0.50: `typesinternal.NoEffects(info, compare)`.
    if expr_has_effects(pass, &if_stmt.cond) {
        return;
    }
    let Some(tassign) = is_assign_block(&if_stmt.body) else {
        return;
    };
    let Some(Stmt::BlockStmt(fblock)) = if_stmt.else_.as_deref() else {
        return;
    };
    let Some(fassign) = is_assign_block(fblock) else {
        return;
    };
    // `astutil.EqualSyntax`, not "same value": upstream compares the written
    // shape, so `len(a)` written twice matches itself even though a call is not
    // provably pure (x/tools `modernize/minmax.go:95-101`).
    if !code::equal_syntax(&tassign.lhs[0], &fassign.lhs[0]) {
        return;
    }
    let a = compare.x.as_ref();
    let b = compare.y.as_ref();
    let rhs = &tassign.rhs[0];
    let rhs2 = &fassign.rhs[0];
    if code::equal_syntax(rhs, a) && code::equal_syntax(rhs2, b) {
        // keep sign
    } else if code::equal_syntax(rhs2, a) && code::equal_syntax(rhs, b) {
        sign = -sign;
    } else {
        return;
    }
    // `maybeNaN(tLHS)` on the assigned variable's type (x/tools v0.52.0
    // `modernize/minmax.go:237`), not on the operands: `var x any` declines
    // even when `a` and `b` are ints.
    if !minmax_lhs_not_nan(pass, &tassign.lhs[0]) {
        return;
    }
    let sym = if sign < 0 { "min" } else { "max" };
    if !minmax_symbol_is_builtin(pass, sym, if_stmt.if_.0 as u32) {
        return; // min/max function is shadowed
    }
    let Some(lhs_text) = expr_text_src(pass, &tassign.lhs[0]) else {
        return;
    };
    let Some(a_text) = expr_text_src(pass, a) else {
        return;
    };
    let Some(b_text) = expr_text_src(pass, b) else {
        return;
    };
    let end = if_stmt
        .else_
        .as_ref()
        .map(|e| e.end().0 as u32)
        .unwrap_or(if_stmt.body.rbrace.0 as u32);
    pending.push(Diagnostic {
        // `Pos: compare.Pos()` (x/tools `modernize/minmax.go:121`) — the start of
        // `a < b`, not the `<`. Two columns apart on the same line, which only
        // the golden tier compares.
        pos: compare.x.pos().0 as u32,
        end: compare.y.end().0 as u32,
        category: String::new(),
        message: format!("if/else statement can be modernized using {sym}"),
        suggested_fixes: vec![SuggestedFix {
            message: format!("Replace if statement with {sym}"),
            text_edits: vec![TextEdit {
                pos,
                end,
                new_text: format!(
                    "{lhs_text} = {sym}({}{})",
                    minmax_call_arg(pass, file, &a_text, false, pos, fblock.lbrace.0 as u32),
                    minmax_call_arg(pass, file, &b_text, true, fblock.lbrace.0 as u32, end),
                ),
                empty_non_nil: false,
            }],
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

fn is_byte_slice_type_expr(fun: &Expr) -> bool {
    // `[]byte` is an ArrayType with no length (Go AST convention for slices).
    let Expr::ArrayType(arr) = fun else {
        return false;
    };
    if arr.len.is_some() {
        return false;
    }
    matches!(arr.elt.as_ref(), Expr::Ident(id) if id.name == "byte" || id.name == "uint8")
}

fn is_byte_slice_conversion(pass: &Pass<'_>, call: &CallExpr) -> bool {
    if call.args.len() != 1 {
        return false;
    }
    if is_byte_slice_type_expr(&call.fun) {
        return true;
    }
    // Fallback: typed conversion via types info.
    let info = pass.types_info();
    let artifacts = pass.pkg().type_artifacts.as_ref();
    let (Some(info), Some(artifacts)) = (info, artifacts) else {
        return false;
    };
    let Some(tav) = info.types.get(&call.fun.id()) else {
        return false;
    };
    if tav.mode != OperandMode::TypeExpr {
        return false;
    }
    // `types.Identical(tv.Type, byteSliceType)` — the conversion has to be to
    // `[]byte` itself, not to something whose *underlying* type is. A named
    // byte slice keeps its own methods and its own nil-vs-empty contract, and
    // upstream leaves it alone; guff took `underlying()` on both the slice and
    // its element and rewrote `json.RawMessage(fmt.Sprintf(…))` (k6
    // `cloudapi/logs_test.go`). An alias still qualifies, which is what
    // `unalias_readonly` is for.
    let typ = unalias_readonly(&artifacts.types, tav.typ);
    match artifacts.types.get(typ) {
        TypeData::Slice(s) => {
            let elem = unalias_readonly(&artifacts.types, s.elem());
            matches!(
                artifacts.types.get(elem),
                TypeData::Basic(b) if b.kind() == BasicKind::Uint8
            )
        }
        _ => false,
    }
}

/// `mayFormatEmpty` — can this format string render as the empty string?
///
/// `[]byte(fmt.Sprintf(""))` is an empty but non-nil slice while
/// `fmt.Appendf(nil, "")` is nil, so upstream declines the rewrite whenever the
/// format might come out empty. It decides that by parsing the format and
/// asking two questions: is every byte part of an operation, and is every
/// verb one of `s v x X`.
///
/// Any other verb answers no. `%d` is reported and `%s` is not — measured
/// against golangci-lint on eighteen formats, which is also how the rule was
/// pinned down: upstream's own condition reads
/// `!strings.ContainsRune("svxX", verb) && op.Prec.Fixed != 0`, and `%d`
/// without a precision still takes it.
///
/// A format with no operations at all fails to parse upstream, which the caller
/// reads as "cannot be empty", so `"plain"` is reported.
fn may_format_empty(format: &str) -> bool {
    if format.is_empty() {
        return true;
    }
    let b = format.as_bytes();
    let mut i = 0usize;
    let mut ops_len = 0usize;
    let mut saw_op = false;
    while i < b.len() {
        if b[i] != b'%' {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        // flags
        while i < b.len() && matches!(b[i], b'-' | b'+' | b'#' | b' ' | b'0') {
            i += 1;
        }
        // `[n]` argument index
        i = skip_arg_index(b, i);
        // width
        if i < b.len() && b[i] == b'*' {
            i += 1;
            i = skip_arg_index(b, i);
        } else {
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
        }
        // precision
        if i < b.len() && b[i] == b'.' {
            i += 1;
            if i < b.len() && b[i] == b'*' {
                i += 1;
                i = skip_arg_index(b, i);
            } else {
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
        }
        i = skip_arg_index(b, i);
        // verb
        let Some(verb) = format[i..].chars().next() else {
            return false; // trailing `%`: malformed
        };
        i += verb.len_utf8();
        if !matches!(verb, 's' | 'v' | 'x' | 'X') {
            return false;
        }
        saw_op = true;
        ops_len += i - start;
    }
    // No operations at all is a parse error upstream, and a parse error is
    // "cannot be empty".
    saw_op && ops_len == format.len()
}

fn skip_arg_index(b: &[u8], mut i: usize) -> usize {
    if i < b.len() && b[i] == b'[' {
        let start = i;
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i < b.len() && b[i] == b']' {
            return i + 1;
        }
        return start;
    }
    i
}

fn check_fmtappendf(pass: &Pass<'_>, call: &CallExpr, pending: &mut Vec<Diagnostic>) {
    // Look for []byte(fmt.Sprintf/Sprint/Sprintln(...))
    if !is_byte_slice_conversion(pass, call) {
        return;
    }
    let Expr::CallExpr(inner) = &call.args[0] else {
        return;
    };
    let Some(name) = code::call_name(pass, &inner.fun) else {
        return;
    };
    let append_name = match name.as_str() {
        "fmt.Sprintf" => "Appendf",
        "fmt.Sprint" => "Append",
        "fmt.Sprintln" => "Appendln",
        _ => return,
    };
    let pos = call.pos().0 as u32;
    if !go_at_least(pass, pos, "go1.19") {
        return;
    }
    if inner.args.is_empty() {
        return;
    }
    // `fmt.Sprint` and `fmt.Sprintf` disagree with their `Append` twins on nil
    // when the result is empty, so upstream skips those two whenever the format
    // may render empty. `Sprintln` always writes a newline and is never
    // skipped.
    if matches!(name.as_str(), "fmt.Sprintf" | "fmt.Sprint") {
        if let Some(format) = code::expr_to_string(pass, &inner.args[0]) {
            if may_format_empty(&format) {
                return;
            }
        }
    }
    // `expr_text_src`, not `expr_text`: the latter renders a call only when it
    // has exactly one argument, so `fmt.Sprintf("x: %s", r.UserAgent())` came
    // back `None` and the *diagnostic* went with it. Upstream splices source
    // ranges and never has a rendering that can fail. Two of beats' cel tests
    // are exactly that shape.
    let args: Option<Vec<String>> = inner
        .args
        .iter()
        .map(|a| expr_text_src(pass, a))
        .collect();
    let Some(args) = args else {
        return;
    };
    let args_joined = args.join(", ");
    let end = call.end().0 as u32;
    pending.push(Diagnostic {
        pos,
        end,
        category: String::new(),
        message: format!(
            "Replace []byte(fmt.{}...) with fmt.{append_name}",
            { name.strip_prefix("fmt.").unwrap_or(&name) }
        ),
        suggested_fixes: vec![SuggestedFix {
            message: format!(
                "Replace []byte(fmt.{}...) with fmt.{append_name}",
                { name.strip_prefix("fmt.").unwrap_or(&name) }
            ),
            text_edits: vec![TextEdit {
                pos,
                end,
                new_text: format!("fmt.{append_name}(nil, {args_joined})"),
                empty_non_nil: false,
            }],
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

/// Upstream's `omitemptyRegex` (`modernize.go`), matched against the tag
/// literal's *unquoted* value. Group 1 is the `,omitempty` run itself, which is
/// what both suggested fixes are cut from.
fn omitempty_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?:^json| json):"[^"]*(,omitempty)(?:"|,[^"]*")\s?"#).unwrap()
    })
}

/// Go's `strconv.UnquoteChar`: one character off the front of a literal's
/// interior, plus the rest.
///
/// `quote` is the literal's delimiter, and a backtick is passed through here
/// exactly as upstream passes it — which means a backslash inside a *raw*
/// string is decoded as an escape even though Go itself would not. That is
/// upstream's behaviour in `walkStringLiteral` and this is a position mapper,
/// so matching it is the point; a struct tag with a backslash in a raw string
/// would otherwise get fix spans golangci-lint does not produce.
fn unquote_char(s: &str, quote: u8) -> Option<(char, &str)> {
    let bytes = s.as_bytes();
    let first = *bytes.first()?;
    if first != b'\\' {
        let c = s.chars().next()?;
        return Some((c, &s[c.len_utf8()..]));
    }
    let esc = *bytes.get(1)?;
    let simple = |c: char, n: usize| Some((c, &s[n..]));
    match esc {
        b'a' => simple('\u{7}', 2),
        b'b' => simple('\u{8}', 2),
        b'f' => simple('\u{c}', 2),
        b'n' => simple('\n', 2),
        b'r' => simple('\r', 2),
        b't' => simple('\t', 2),
        b'v' => simple('\u{b}', 2),
        b'\\' => simple('\\', 2),
        // Go rejects `\'` in a double-quoted string and `\"` in a single-quoted
        // one; both are accepted here because upstream *ignores* UnquoteChar's
        // error and walks on with a zero rune, which would silently stop the
        // mapping mid-literal instead of at the offset asked for.
        b'\'' | b'"' => simple(esc as char, 2),
        b'x' | b'u' | b'U' => {
            let width = match esc {
                b'x' => 2,
                b'u' => 4,
                _ => 8,
            };
            let digits = s.get(2..2 + width)?;
            let v = u32::from_str_radix(digits, 16).ok()?;
            let c = if esc == b'x' {
                // \xNN is a *byte*, not a rune; only the ASCII range can be
                // one char, and a tag outside it is not worth guessing at.
                char::from_u32(v).filter(|c| c.is_ascii())?
            } else {
                char::from_u32(v)?
            };
            Some((c, &s[2 + width..]))
        }
        b'0'..=b'7' => {
            let digits = s.get(1..4)?;
            let v = u32::from_str_radix(digits, 8).ok()?;
            Some((char::from_u32(v)?, &s[4..]))
        }
        _ => None,
    }
}

/// Go's `strconv.Unquote` for the two literal forms a struct tag can take.
///
/// A raw string keeps every byte except carriage returns; an interpreted one is
/// walked escape by escape, which is the same decoding the position mapper
/// above does — the two have to agree or an offset means different things to
/// each of them.
fn unquote_literal(value: &str) -> Option<String> {
    if value.len() < 2 {
        return None;
    }
    let quote = value.as_bytes()[0];
    let body = &value[1..value.len() - 1];
    if quote == b'`' {
        if !value.ends_with('`') {
            return None;
        }
        return Some(body.replace('\r', ""));
    }
    if quote != b'"' || !value.ends_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut rest = body;
    while !rest.is_empty() {
        let (c, next) = unquote_char(rest, b'"')?;
        out.push(c);
        rest = next;
    }
    Some(out)
}

/// Port of `internal/astutil.PosInStringLiteral`: map a byte offset in a string
/// literal's cooked value back to a position in the source literal.
///
/// The two are not the same offset the moment the literal contains an escape —
/// `\"` is two bytes of source and one of value — and a struct tag written as an
/// interpreted string (`"json:\"a,omitempty\""`) is exactly that shape. Cutting
/// the fix out of the cooked offsets would land it several bytes early.
fn pos_in_string_literal(value: &str, lit_pos: u32, lit_end: u32, offset: usize) -> Option<u32> {
    if value.len() < 2 {
        return None;
    }
    let quote = value.as_bytes()[0];
    // `norm`: the source span is longer than the literal's value, which happens
    // when a raw string's \r\n was normalized to \n by the scanner.
    let norm = (lit_end - lit_pos) as usize > value.len();
    let mut raw = &value[1..value.len() - 1];
    let mut i = 0usize;
    let mut pos = lit_pos + 1;
    while !raw.is_empty() {
        let (r, rest) = unquote_char(raw, quote)?;
        let sz = (raw.len() - rest.len()) as u32;
        let mut next_pos = pos + sz;
        if norm && r == '\n' {
            next_pos += 1;
        }
        let next_i = i + r.len_utf8();
        if next_pos > lit_end || next_i > offset {
            break;
        }
        raw = rest;
        i = next_i;
        pos = next_pos;
    }
    Some(pos)
}

/// Go's `reflect.StructTag.Get`, which upstream uses to ask whether the json tag
/// is *exactly* `,omitempty`.
///
/// Deliberately not `musttag`'s `lookup_struct_tag`, which reads a value as
/// `trim_matches('"')`: that is an approximation good enough for a name lookup
/// and wrong for an equality test, because it cannot tell `json:",omitempty"`
/// from a value that merely contains quotes.
fn struct_tag_get(tag: &str, key: &str) -> Option<String> {
    let mut rest = tag;
    loop {
        rest = rest.trim_start_matches(' ');
        if rest.is_empty() {
            return None;
        }
        let name_end = rest.find(':')?;
        let name = &rest[..name_end];
        if name.is_empty() || name.contains(' ') || name.contains('\t') || name.contains('"') {
            return None;
        }
        rest = &rest[name_end + 1..];
        if !rest.starts_with('"') {
            return None;
        }
        // Scan to the closing quote, skipping escaped ones.
        let bytes = rest.as_bytes();
        let mut i = 1;
        while i < bytes.len() && bytes[i] != b'"' {
            i += if bytes[i] == b'\\' { 2 } else { 1 };
        }
        if i >= bytes.len() {
            return None;
        }
        let quoted = &rest[..i + 1];
        rest = &rest[i + 1..];
        if name == key {
            // The value is a Go quoted string; unquote it the same way.
            let mut out = String::new();
            let mut body = &quoted[1..quoted.len() - 1];
            while !body.is_empty() {
                let (c, next) = unquote_char(body, b'"')?;
                out.push(c);
                body = next;
            }
            return Some(out);
        }
    }
}

/// Upstream's `usesKubebuilder`: does any comment in the *package* contain
/// `+kubebuilder:`?
///
/// kubebuilder has its own interpretation of `omitzero` (go.dev/issue/76649),
/// so `omitzero` reports nothing at all for such a package — not even the
/// fields whose tags have nothing to do with a marker. dapr's `pkg/apis/**` are
/// kubebuilder CRD types, which is 24 findings golangci-lint does not make.
///
/// Reads the retained source rather than `file.comments`, which the production
/// load leaves empty (it parses without `PARSE_COMMENTS`), and scans comment
/// text only — a string literal that happens to contain the marker is not one.
fn package_uses_kubebuilder(pass: &Pass<'_>) -> bool {
    let pkg = pass.pkg();
    for i in 0..pkg.compiled_go_files.len() {
        let path = &pkg.compiled_go_files[i];
        // Retained source when the typechecker kept it, the file otherwise —
        // `check_importcomment` re-reads the same way for the same reason.
        let owned;
        let src: &[u8] = match pkg.source_bytes(i) {
            Some(bytes) => bytes,
            None => match fs::read(path) {
                Ok(bytes) => {
                    owned = bytes;
                    &owned
                }
                Err(_) => continue,
            },
        };
        // A comment's text is a slice of the source (less any `\r`, which the
        // scanner drops from comments), so a file without the marker anywhere
        // cannot have it in a comment: skip the parse.
        if memchr::memmem::find(src, b"+kubebuilder:").is_none() && memchr::memchr(b'\r', src).is_none() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let re_fset = FileSet::new();
        let Ok(parsed) = parse_file(&re_fset, name, src, PARSE_COMMENTS) else {
            continue;
        };
        for group in &parsed.comments {
            for c in &group.list {
                if c.text.contains("+kubebuilder:") {
                    return true;
                }
            }
        }
    }
    false
}

fn check_omitzero(pass: &Pass<'_>, field: &Field, pending: &mut Vec<Diagnostic>) {
    if !field_type_is_struct(pass, field) {
        return;
    }
    let Some(tag) = field.tag.as_ref() else {
        return;
    };
    let pos = tag.pos().0 as u32;
    if !go_at_least(pass, pos, "go1.24") {
        return;
    }
    let end = tag.end().0 as u32;

    // `strconv.Unquote(tag.Value)` — upstream ignores the error, which leaves
    // an empty string that the regex cannot match, so failing is the same as
    // not matching.
    let Some(tagconv) = unquote_literal(&tag.value) else {
        return;
    };
    let Some(caps) = omitempty_regex().captures(&tagconv) else {
        return;
    };
    let whole = caps.get(0).map(|m| m.range()).unwrap_or_default();
    let Some(omitempty) = caps.get(1).map(|m| m.range()) else {
        return;
    };

    let Some(oe_pos) = pos_in_string_literal(&tag.value, pos, end, omitempty.start) else {
        return;
    };
    let Some(oe_end) = pos_in_string_literal(&tag.value, pos, end, omitempty.end) else {
        return;
    };

    // Two alternatives on the same span, and that is the whole point: the
    // deletion and the replacement overlap, so golangci-lint's fixer sees a
    // conflict and drops *every* modernize edit in the file
    // (`pkg/result/processors/fixer.go`, ported in guff-lint/src/fix.rs).
    // Emitting only the `omitzero` half — which guff did — turned a finding
    // upstream never acts on into a silent rewrite of a struct tag, and
    // `omitempty` -> `omitzero` changes what the encoder puts on the wire.
    let mut remove = (oe_pos, oe_end);
    if struct_tag_get(&tagconv, "json").as_deref() == Some(",omitempty") {
        if whole.len() == tagconv.len() {
            // json is the only tag: take the literal, quotes and all.
            remove = (pos, end);
        } else {
            match (
                pos_in_string_literal(&tag.value, pos, end, whole.start),
                pos_in_string_literal(&tag.value, pos, end, whole.end),
            ) {
                (Some(a), Some(b)) => remove = (a, b),
                _ => return,
            }
        }
    }

    pending.push(Diagnostic {
        pos,
        end,
        category: "omitzero".into(),
        message: "Omitempty has no effect on nested struct fields".into(),
        suggested_fixes: vec![
            SuggestedFix {
                message: "Remove redundant omitempty tag".into(),
                text_edits: vec![TextEdit {
                    pos: remove.0,
                    end: remove.1,
                    new_text: String::new(),
                    empty_non_nil: false,
                }],
            },
            SuggestedFix {
                message: "Replace omitempty with omitzero (behavior change)".into(),
                text_edits: vec![TextEdit {
                    pos: oe_pos,
                    end: oe_end,
                    new_text: ",omitzero".into(),
                    empty_non_nil: false,
                }],
            },
        ],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

fn is_natural_less(pass: &Pass<'_>, lit: &FuncLit, slice: &Expr) -> bool {
    if lit.body.list.len() != 1 {
        return false;
    }
    let Stmt::ReturnStmt(ret) = &lit.body.list[0] else {
        return false;
    };
    if ret.results.len() != 1 {
        return false;
    }
    let Expr::BinaryExpr(BinaryExpr { x, op, y, .. }) = &ret.results[0] else {
        return false;
    };
    if *op != Token::LSS {
        return false;
    }
    let (Expr::IndexExpr(ix), Expr::IndexExpr(iy)) = (x.as_ref(), y.as_ref()) else {
        return false;
    };
    code::same_non_dynamic(pass, &ix.x, slice)
        && code::same_non_dynamic(pass, &iy.x, slice)
        && ident_name(&ix.index) == Some("i")
        && ident_name(&iy.index) == Some("j")
}

fn check_slicessort(
    pass: &Pass<'_>,
    file: &File,
    call: &CallExpr,
    pending: &mut Vec<Diagnostic>,
) {
    if !code::is_call_to(pass, call, "sort.Slice") || call.args.len() != 2 {
        return;
    }
    let pos = call.fun.pos().0 as u32;
    if !go_at_least(pass, pos, "go1.21") {
        return;
    }
    let Expr::FuncLit(lit) = &call.args[1] else {
        return;
    };
    if !is_natural_less(pass, lit, &call.args[0]) {
        return;
    }
    // Upstream keys the import on the whole call, not on `sort.Slice`; the two
    // are in the same scope, so this only matters for staying literal.
    let Some((prefix, import_edits)) =
        refactor::add_import(pass, file, "slices", "slices", "Sort", call.pos().0 as u32)
    else {
        return;
    };
    pending.push(Diagnostic {
        pos,
        end: call.fun.end().0 as u32,
        category: String::new(),
        message: "sort.Slice can be modernized using slices.Sort".into(),
        suggested_fixes: vec![SuggestedFix {
            message: "Replace sort.Slice call by slices.Sort".into(),
            text_edits: with_imports(
                &import_edits,
                // Upstream renames the callee and deletes `, func(i, j int)
                // bool {…}` up to the `)`; the slice operand is not rewritten.
                vec![
                    TextEdit {
                        pos,
                        end: call.fun.end().0 as u32,
                        new_text: format!("{prefix}Sort"),
                        empty_non_nil: false,
                    },
                    TextEdit {
                        pos: call.args[0].end().0 as u32,
                        end: call.rparen.0 as u32,
                        new_text: String::new(),
                        empty_non_nil: false,
                    },
                ],
            ),
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

/// Split `i±k` into `(i, signed_k)`; otherwise `(e, 0)`.
fn split_index_offset<'a>(pass: &Pass<'_>, e: &'a Expr) -> (&'a Expr, i64) {
    if let Expr::BinaryExpr(bin) = e {
        if bin.op == Token::ADD || bin.op == Token::SUB {
            if let Some(k) = code::expr_to_int(pass, &bin.y) {
                let signed = if bin.op == Token::SUB { -k } else { k };
                return (&bin.x, signed);
            }
        }
    }
    (e, 0)
}

/// Reports whether we can verify `a < b` for slice indices (upstream
/// `increasingSliceIndices`).
fn increasing_slice_indices(pass: &Pass<'_>, a: &Expr, b: &Expr) -> bool {
    let ak = code::expr_to_int(pass, a);
    let bk = code::expr_to_int(pass, b);
    if ak.is_some() || bk.is_some() {
        return matches!((ak, bk), (Some(a), Some(b)) if a < b);
    }
    let (ai, ak) = split_index_offset(pass, a);
    let (bi, bk) = split_index_offset(pass, b);
    exprs_equal(ai, bi) && ak < bk
}

/// Port of modernize `slicesdelete`: `append(s[:a], s[b:]...)` → `slices.Delete`.
fn check_slicesdelete(
    pass: &Pass<'_>,
    file: &File,
    call: &CallExpr,
    pending: &mut Vec<Diagnostic>,
) {
    let path = pass.pkg().pkg_path.as_str();
    if path == "slices"
        || path.starts_with("slices/")
        || path == "runtime"
        || path.starts_with("runtime/")
    {
        return;
    }
    if !code::is_call_to(pass, call, "append") || call.args.len() != 2 {
        return;
    }
    if !call.ellipsis.is_valid() {
        return;
    }
    let pos = call.pos().0 as u32;
    if !go_at_least(pass, pos, "go1.21") {
        return;
    }
    let Expr::SliceExpr(slice1) = &call.args[0] else {
        return;
    };
    let Expr::SliceExpr(slice2) = &call.args[1] else {
        return;
    };
    if slice1.low.is_some() || slice1.slice3 || slice1.high.is_none() {
        return;
    }
    if slice2.high.is_some() || slice2.slice3 || slice2.low.is_none() {
        return;
    }
    if !exprs_equal(&slice1.x, &slice2.x) {
        return;
    }
    if expr_has_effects(pass, &slice1.x) {
        return;
    }
    let high = slice1.high.as_ref().expect("checked above");
    let low = slice2.low.as_ref().expect("checked above");
    if !increasing_slice_indices(pass, high, low) {
        return;
    }
    let Some(x_text) = expr_text_src(pass, &slice1.x) else {
        return;
    };
    let Some(high_text) = expr_text_src(pass, high) else {
        return;
    };
    let Some(low_text) = expr_text_src(pass, low) else {
        return;
    };
    // DEFERRED: `int()` wrap when the indices are non-int, and the int-shadowed
    // skip.
    let end = call.end().0 as u32;
    let Some((prefix, import_edits)) =
        refactor::add_import(pass, file, "slices", "slices", "Delete", call.pos().0 as u32)
    else {
        return;
    };
    pending.push(Diagnostic {
        pos,
        end,
        category: String::new(),
        message: "Replace append with slices.Delete".into(),
        suggested_fixes: vec![SuggestedFix {
            message: "Replace append with slices.Delete".into(),
            text_edits: with_imports(
                &import_edits,
                vec![TextEdit {
                    pos,
                    end,
                    new_text: format!("{prefix}Delete({x_text}, {high_text}, {low_text})"),
                    empty_non_nil: false,
                }],
            ),
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

/// `refactor.FreshName` at `pos`: `preferred`, or `preferred0`, `preferred1`, …
/// when that name is already visible there.
fn fresh_at(pass: &Pass<'_>, pos: u32, preferred: &str) -> String {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return preferred.to_string();
    };
    let pkg_scope = artifacts.packages.get(artifacts.type_pkg).scope();
    let scope = guff_types::scope::innermost(&artifacts.scopes, pkg_scope, pos).unwrap_or(pkg_scope);
    guff_analysis::refactor::fresh_name(&artifacts.scopes, &artifacts.objects, scope, pos, preferred)
}

fn cutprefix_kind(pass: &Pass<'_>, call: &CallExpr) -> Option<(&'static str, &'static str, bool)> {
    // (pkg, cut_name, is_prefix)
    if code::is_call_to(pass, call, "strings.HasPrefix") {
        Some(("strings", "CutPrefix", true))
    } else if code::is_call_to(pass, call, "strings.HasSuffix") {
        Some(("strings", "CutSuffix", false))
    } else if code::is_call_to(pass, call, "bytes.HasPrefix") {
        Some(("bytes", "CutPrefix", true))
    } else if code::is_call_to(pass, call, "bytes.HasSuffix") {
        Some(("bytes", "CutSuffix", false))
    } else {
        None
    }
}

fn trim_kind(pass: &Pass<'_>, call: &CallExpr) -> Option<(&'static str, &'static str, bool)> {
    // (pkg, cut_name, is_prefix)
    if code::is_call_to(pass, call, "strings.TrimPrefix") {
        Some(("strings", "CutPrefix", true))
    } else if code::is_call_to(pass, call, "strings.TrimSuffix") {
        Some(("strings", "CutSuffix", false))
    } else if code::is_call_to(pass, call, "bytes.TrimPrefix") {
        Some(("bytes", "CutPrefix", true))
    } else if code::is_call_to(pass, call, "bytes.TrimSuffix") {
        Some(("bytes", "CutSuffix", false))
    } else {
        None
    }
}

fn check_stringscutprefix(
    pass: &Pass<'_>,
    file: &File,
    if_stmt: &IfStmt,
    pending: &mut Vec<Diagnostic>,
) {
    // Pattern 1: if pkg.HasPrefix(s, affix) { use(pkg.TrimPrefix(s, affix)) }
    if if_stmt.init.is_none() && !if_stmt.body.list.is_empty() {
        if let Expr::CallExpr(has_call) = &if_stmt.cond {
            let pos = has_call.pos().0 as u32;
            if go_at_least(pass, pos, "go1.20") && has_call.args.len() == 2 {
                if let Some((pkg, cut_name, is_prefix)) = cutprefix_kind(pass, has_call) {
                    // Upstream walks every call in the *first* statement in
                    // preorder, skips any that is not one of the four Trim
                    // functions or is the other kind (Prefix/Suffix), and takes
                    // the first whose two arguments are `astutil.EqualSyntax`
                    // with the Has call's — a mismatched Trim is passed over, not
                    // a reason to stop. lima nests `if cp.IsRemote { …TrimSuffix(cp2.Path…) }
                    // else { cp.Path = strings.TrimSuffix(cp.Path, "/") }` under
                    // `if strings.HasSuffix(cp.Path, "/")`. And the comparison is
                    // syntactic: `suffix()` equals `suffix()`, `(s)` does not
                    // equal `s`.
                    let mut found = None;
                    walk::inspect(walk::stmt_ref(&if_stmt.body.list[0]), |n| {
                        if found.is_some() {
                            return false;
                        }
                        if let Some(NodeRef::CallExpr(c)) = n {
                            if let Some((_, _, is_prefix1)) = trim_kind(pass, c) {
                                if is_prefix1 == is_prefix
                                    && c.args.len() == 2
                                    && code::equal_syntax(&has_call.args[0], &c.args[0])
                                    && code::equal_syntax(&has_call.args[1], &c.args[1])
                                {
                                    found = Some(c);
                                    return false;
                                }
                            }
                        }
                        true
                    });
                    if let Some(trim_call) = found {
                        {
                            // Upstream edits by position and renders neither
                            // argument, so any argument reports and is left
                            // byte-for-byte in place.
                            {
                                // `refactor.FreshName(info.Scopes[ifStmt], ifStmt.Pos(), …)`
                                // for both names: a parameter already called `ok`
                                // makes the second name `ok0`.
                                let if_pos = if_stmt.if_.0 as u32;
                                let var_name =
                                    fresh_at(pass, if_pos, if is_prefix { "after" } else { "before" });
                                let ok_name = fresh_at(pass, if_pos, "ok");
                                let (message, fix_message) = if is_prefix {
                                    (
                                        "HasPrefix + TrimPrefix can be simplified to CutPrefix",
                                        "Replace HasPrefix/TrimPrefix with CutPrefix",
                                    )
                                } else {
                                    (
                                        "HasSuffix + TrimSuffix can be simplified to CutSuffix",
                                        "Replace HasSuffix/TrimSuffix with CutSuffix",
                                    )
                                };
                                let end = has_call.end().0 as u32;
                                let Some((prefix, import_edits)) = refactor::add_import(
                                    pass, file, pkg, pkg, cut_name, pos,
                                ) else {
                                    return;
                                };
                                pending.push(Diagnostic {
                                    pos,
                                    end,
                                    category: String::new(),
                                    message: message.into(),
                                    suggested_fixes: vec![SuggestedFix {
                                        message: fix_message.into(),
                                        text_edits: with_imports(
                                            &import_edits,
                                            // Upstream's four edits: insert
                                            // `after, ok :=`, rename the
                                            // function, append `; ok ` after
                                            // the call, and replace the Trim.
                                            // The arguments are left in place.
                                            vec![
                                                TextEdit {
                                                    pos,
                                                    end: pos,
                                                    new_text: format!("{var_name}, {ok_name} :="),
                                                    empty_non_nil: false,
                                                },
                                                TextEdit {
                                                    pos,
                                                    end: has_call.fun.end().0 as u32,
                                                    new_text: format!("{prefix}{cut_name}"),
                                                    empty_non_nil: false,
                                                },
                                                TextEdit {
                                                    pos: end,
                                                    end,
                                                    new_text: format!("; {ok_name} "),
                                                    empty_non_nil: false,
                                                },
                                                TextEdit {
                                                    pos: trim_call.pos().0 as u32,
                                                    end: trim_call.end().0 as u32,
                                                    new_text: var_name.clone(),
                                                    empty_non_nil: false,
                                                },
                                            ],
                                        ),
                                    }],
                                    related: Vec::new(),
                                    url: String::new(),
                                    severity: String::new(),
                                    ..Diagnostic::default()
                                });
                                return;
                            }
                        }
                    }
                }
            }
        }
    }

    // Pattern 2: if after := pkg.TrimPrefix(s, affix); after != s { use(after) }
    let Some(Stmt::AssignStmt(init)) = if_stmt.init.as_deref() else {
        return;
    };
    if init.tok != Some(Token::DEFINE) || init.lhs.len() != 1 || init.rhs.len() != 1 {
        return;
    }
    let Expr::CallExpr(trim_call) = &init.rhs[0] else {
        return;
    };
    let Some((pkg, cut_name, is_prefix)) = trim_kind(pass, trim_call) else {
        return;
    };
    if trim_call.args.len() != 2 {
        return;
    }
    let Expr::BinaryExpr(bin) = &if_stmt.cond else {
        return;
    };
    if bin.op != Token::NEQ {
        return;
    }
    let lhs = &init.lhs[0];
    let s_arg = &trim_call.args[0];
    let cond_ok = (code::same_non_dynamic(pass, lhs, &bin.x)
        && code::same_non_dynamic(pass, s_arg, &bin.y))
        || (code::same_non_dynamic(pass, lhs, &bin.y)
            && code::same_non_dynamic(pass, s_arg, &bin.x));
    if !cond_ok {
        return;
    }
    let pos = init.lhs[0].pos().0 as u32;
    if !go_at_least(pass, pos, "go1.20") {
        return;
    }
    // The existing import already satisfies this call, so AddImport adds
    // nothing — it is here for the local name, which need not be `strings`
    // and is empty under a dot import (`TrimPrefix(s, pre)`).
    let Some((prefix, import_edits)) =
        refactor::add_import(pass, file, pkg, pkg, cut_name, trim_call.pos().0 as u32)
    else {
        return;
    };
    let (message, fix_message) = if is_prefix {
        (
            "TrimPrefix can be simplified to CutPrefix",
            "Replace TrimPrefix with CutPrefix",
        )
    } else {
        (
            "TrimSuffix can be simplified to CutSuffix",
            "Replace TrimSuffix with CutSuffix",
        )
    };
    let end = if_stmt.cond.end().0 as u32;
    // `freshName(…, info.Scopes[ifStmt], ifStmt.Pos(), curIfStmt, curIfStmt,
    // NoPos, "ok")`.
    let if_pos = if_stmt.if_.0 as u32;
    let if_end = node_end(NodeRef::IfStmt(if_stmt)).0 as u32;
    let init_pos = init.lhs[0].pos().0 as u32;
    let ok_name = modernize_fresh_name(pass, if_pos, (if_pos, if_end), init_pos, if_pos, "ok");
    // `moreiters.Len(index.Uses(obj))`.
    let after_uses = match &init.lhs[0] {
        Expr::Ident(id) => match ident_obj(pass, id) {
            Some(obj) => pass.files().iter().map(|f| count_ident_uses_in_file(pass, f, obj)).sum(),
            None => 2,
        },
        _ => 2,
    };
    pending.push(Diagnostic {
        pos,
        end,
        category: String::new(),
        message: message.into(),
        suggested_fixes: vec![SuggestedFix {
            message: fix_message.into(),
            text_edits: with_imports(
                &import_edits,
                {
                    let mut edits = vec![
                    TextEdit {
                        pos: init.lhs[0].end().0 as u32,
                        end: init.lhs[0].end().0 as u32,
                        new_text: format!(", {ok_name}"),
                        empty_non_nil: false,
                    },
                    // Upstream replaces the whole `pkg.TrimPrefix` selector,
                    // not just the `TrimPrefix` half, so the prefix it computed
                    // is the one that lands.
                    TextEdit {
                        pos: trim_call.fun.pos().0 as u32,
                        end: trim_call.fun.end().0 as u32,
                        new_text: format!("{prefix}{cut_name}"),
                        empty_non_nil: false,
                    },
                    TextEdit {
                        pos: if_stmt.cond.pos().0 as u32,
                        end: if_stmt.cond.end().0 as u32,
                        new_text: ok_name.clone(),
                        empty_non_nil: false,
                    },
                    ];
                    // An `after` nothing else in the package uses becomes `_`.
                    if after_uses < 2 {
                        edits.push(TextEdit {
                            pos: init.lhs[0].pos().0 as u32,
                            end: init.lhs[0].end().0 as u32,
                            new_text: "_".into(),
                            empty_non_nil: false,
                        });
                    }
                    edits
                },
            ),
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

fn is_true_or_false_lit(expr: &Expr) -> Option<bool> {
    match expr {
        Expr::Ident(id) if id.name == "true" => Some(true),
        Expr::Ident(id) if id.name == "false" => Some(false),
        _ => None,
    }
}

fn is_blank_ident(expr: &Expr) -> bool {
    matches!(expr, Expr::Ident(id) if id.name == "_")
}

/// Whether `e` is the range element (`elem`) or `s[i]`.
fn is_slice_elem(pass: &Pass<'_>, rng: &RangeStmt, e: &Expr) -> bool {
    if let Some(val) = rng.value.as_ref() {
        if !is_blank_ident(val) && code::same_non_dynamic(pass, e, val) {
            return true;
        }
    }
    if let (Some(key), Expr::IndexExpr(ix)) = (rng.key.as_ref(), e) {
        if !is_blank_ident(key)
            && code::same_non_dynamic(pass, &ix.x, &rng.x)
            && code::same_non_dynamic(pass, &ix.index, key)
        {
            return true;
        }
    }
    false
}

fn range_var_objs(pass: &Pass<'_>, rng: &RangeStmt) -> Vec<ObjectId> {
    let mut objs = Vec::new();
    for opt in [&rng.key, &rng.value] {
        let Some(Expr::Ident(id)) = opt.as_ref() else {
            continue;
        };
        if id.name == "_" {
            continue;
        }
        if let Some(obj) = ident_obj(pass, id) {
            objs.push(obj);
        }
    }
    objs
}

fn node_uses_objs(pass: &Pass<'_>, node: NodeRef<'_>, objs: &[ObjectId]) -> bool {
    if objs.is_empty() {
        return false;
    }
    let mut used = false;
    walk::inspect(node, |n| {
        let Some(n) = n else {
            return true;
        };
        if let NodeRef::Ident(id) = n {
            if let Some(obj) = ident_obj(pass, id) {
                if objs.contains(&obj) {
                    used = true;
                    return false;
                }
            }
        }
        true
    });
    used
}

fn stmt_uses_range_vars(pass: &Pass<'_>, stmt: &Stmt, rng: &RangeStmt) -> bool {
    node_uses_objs(pass, walk::stmt_ref(stmt), &range_var_objs(pass, rng))
}

fn expr_uses_range_vars(pass: &Pass<'_>, expr: &Expr, rng: &RangeStmt) -> bool {
    node_uses_objs(pass, walk::expr_ref(expr), &range_var_objs(pass, rng))
}

/// The `ContainsFunc` half of upstream's signature check: not variadic, and the
/// sole parameter's type identical to the ranged slice's element type.
///
/// A callee whose type is not a signature at all falls through, as upstream's
/// `if isSignature` does.
fn predicate_signature_matches_elem(pass: &Pass<'_>, rng: &RangeStmt, fun: &Expr) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return true;
    };
    let Some(fun_ty) = type_of(pass, fun) else {
        return true;
    };
    let under = unalias_readonly(&artifacts.types, fun_ty).underlying(&artifacts.types);
    let TypeData::Signature(sig) = artifacts.types.get(under) else {
        return true;
    };
    if sig.variadic() {
        return false;
    }
    let Some(params) = sig.params() else {
        return false;
    };
    let TypeData::Tuple(tuple) = artifacts.types.get(params) else {
        return false;
    };
    if tuple.len() != 1 {
        return false;
    }
    let ObjectData::Var(var) = artifacts.objects.get(tuple.at(0)) else {
        return false;
    };
    let param_ty = var.typ();
    let Some(x_ty) = type_of(pass, &rng.x) else {
        return true;
    };
    let x_under = unalias_readonly(&artifacts.types, x_ty).underlying(&artifacts.types);
    let TypeData::Slice(slice) = artifacts.types.get(x_under) else {
        return true;
    };
    types_identical(pass, slice.elem(), param_ty)
}

/// Analyze `if cond` for Contains / ContainsFunc. Returns (func_name, arg2_text).
fn slicescontains_cond(
    pass: &Pass<'_>,
    rng: &RangeStmt,
    cond: &Expr,
) -> Option<(&'static str, String)> {
    match cond {
        Expr::BinaryExpr(BinaryExpr { x, op, y, .. }) if *op == Token::EQL => {
            let (elem, needle) = if is_slice_elem(pass, rng, x) {
                (x.as_ref(), y.as_ref())
            } else if is_slice_elem(pass, rng, y) {
                (y.as_ref(), x.as_ref())
            } else {
                return None;
            };
            let Some(elem_ty) = type_of(pass, elem) else {
                return None;
            };
            let Some(needle_ty) = type_of(pass, needle) else {
                return None;
            };
            if !types_identical(pass, elem_ty, needle_ty) {
                return None;
            }
            if expr_uses_range_vars(pass, needle, rng) {
                return None;
            }
            // `if !typesinternal.NoEffects(info, arg2) { return }`, new in
            // x/tools v0.50 (golangci-lint 2.14.0): `slices.Contains(s,
            // strings.ToLower(k))` evaluates the needle once where the loop
            // evaluated it per element. v0.44 had no such check and rewrote
            // it — which is why an invented guard here was once removed.
            if expr_has_effects(pass, needle) {
                return None;
            }
            // `astutil.Format(fset, arg2)`: source text, which cannot fail.
            // `expr_text` renders a call only when it has exactly one argument.
            let needle_text = expr_text_src(pass, needle)?;
            Some(("Contains", needle_text))
        }
        Expr::CallExpr(call) if call.args.len() == 1 && !call.ellipsis.is_valid() => {
            // Skip type conversions: `T(x)`.
            let is_type = pass.types_info().is_some_and(|info| {
                info.types
                    .get(&call.fun.id())
                    .is_some_and(|tav| tav.mode == OperandMode::TypeExpr)
            });
            if is_type {
                return None;
            }
            if !is_slice_elem(pass, rng, &call.args[0]) {
                return None;
            }
            if expr_uses_range_vars(pass, &call.fun, rng) {
                return None;
            }
            // Upstream reads the callee's signature and declines twice: a
            // variadic predicate, and one whose parameter type is not
            // *identical* to the slice's element type.
            //
            //     tElem  = CoreType(info.TypeOf(rng.X)).(*types.Slice).Elem()
            //     tParam = sig.Params().At(0).Type()
            //     if !types.Identical(tElem, tParam) { return }
            //
            // Assignability is not enough, and that is the whole of k6
            // `internal/js/modules/k6/grpc/client.go:445`: `stack` is
            // `[]*sobek.Object` while `SameAs(other Value) bool` takes the
            // interface, so `slices.ContainsFunc(stack, obj.SameAs)` would not
            // even compile. guff checked neither.
            if !predicate_signature_matches_elem(pass, rng, &call.fun) {
                return None;
            }
            let pred_text = expr_text(&call.fun)?;
            // The same `NoEffects(info, arg2)` as the needle above; arg2 is
            // the predicate expression here.
            if expr_has_effects(pass, &call.fun) {
                return None;
            }
            Some(("ContainsFunc", pred_text))
        }
        _ => None,
    }
}

fn is_unlabeled_break(stmt: &Stmt) -> bool {
    matches!(
        stmt,
        Stmt::BranchStmt(BranchStmt {
            tok: Token::BREAK,
            label: None,
            ..
        })
    )
}

fn body_has_free_branch(stmts: &[Stmt], skip_last: bool) -> bool {
    let end = if skip_last {
        stmts.len().saturating_sub(1)
    } else {
        stmts.len()
    };
    for stmt in &stmts[..end] {
        let mut found = false;
        walk::inspect(walk::stmt_ref(stmt), |n| {
            let Some(n) = n else {
                return true;
            };
            match n {
                NodeRef::BranchStmt(b)
                    if matches!(b.tok, Token::BREAK | Token::CONTINUE) && b.label.is_none() =>
                {
                    found = true;
                    return false;
                }
                NodeRef::ReturnStmt(_) => {
                    found = true;
                    return false;
                }
                // Don't descend into nested function literals.
                NodeRef::FuncLit(_) => return false,
                _ => {}
            }
            true
        });
        if found {
            return true;
        }
    }
    false
}

/// Upstream builds each fix as `append(importEdits, ...)`; the import edits
/// come first and every fix in the file carries the same copy. golangci's
/// fixer deduplicates equivalent edits, so the import is inserted once.
fn with_imports(import_edits: &[TextEdit], rest: Vec<TextEdit>) -> Vec<TextEdit> {
    let mut edits = import_edits.to_vec();
    edits.extend(rest);
    edits
}

/// slicescontains' `report` is `append(edits, importEdits...)`: the import
/// comes *last*, where every other analyzer puts it first. The order is what
/// golangci-lint's json prints.
fn with_imports_after(import_edits: &[TextEdit], mut rest: Vec<TextEdit>) -> Vec<TextEdit> {
    rest.extend_from_slice(import_edits);
    rest
}

fn check_slicescontains(
    pass: &Pass<'_>,
    file: &File,
    list: &[Stmt],
    pending: &mut Vec<Diagnostic>,
) {
    if pass.pkg().pkg_path == "slices" || pass.pkg().pkg_path.starts_with("slices/") {
        return;
    }
    for i in 0..list.len() {
        let Stmt::RangeStmt(rng) = &list[i] else {
            continue;
        };
        let pos = rng.for_.0 as u32;
        if !go_at_least(pass, pos, "go1.21") {
            continue;
        }
        if type_kind(pass, &rng.x) != Some(TypeKind::Slice) {
            continue;
        }
        if rng.tok != Some(Token::DEFINE) {
            continue;
        }
        // Need at least a key ident (may be `_`).
        if !matches!(rng.key.as_ref(), Some(Expr::Ident(_))) {
            continue;
        }
        if rng.body.list.len() != 1 {
            continue;
        }
        let Stmt::IfStmt(if_stmt) = &rng.body.list[0] else {
            continue;
        };
        if if_stmt.init.is_some() || if_stmt.else_.is_some() {
            continue;
        }
        let body = &if_stmt.body.list;
        if body.is_empty() {
            continue;
        }
        let Some((func_name, arg2_text)) = slicescontains_cond(pass, rng, &if_stmt.cond) else {
            continue;
        };
        // Upstream rejects any body use of range vars (including last stmt).
        if body.iter().any(|s| stmt_uses_range_vars(pass, s, rng)) {
            continue;
        }
        if body_has_free_branch(body, true) {
            continue;
        }
        let Some(slice_text) = expr_text_src(pass, &rng.x) else {
            continue;
        };
        let Some((prefix, import_edits)) =
            refactor::add_import(pass, file, "slices", "slices", func_name, pos)
        else {
            continue;
        };
        let contains = format!("{prefix}{func_name}({slice_text}, {arg2_text})");
        let last = body.last().unwrap();
        let msg = format!("Loop can be simplified using slices.{func_name}");

        // Special case: body={ return true/false } next={ return false/true }
        if let Stmt::ReturnStmt(ret_last) = last {
            if body.len() == 1 {
                if let Some(Stmt::ReturnStmt(after)) = list.get(i + 1) {
                    let tval = if ret_last.results.len() == 1 {
                        is_true_or_false_lit(&ret_last.results[0])
                    } else {
                        None
                    };
                    let fval = if after.results.len() == 1 {
                        is_true_or_false_lit(&after.results[0])
                    } else {
                        None
                    };
                    if let (Some(t), Some(f)) = (tval, fval) {
                        if t != f {
                            let neg = if t { "" } else { "!" };
                            let end = after
                                .results
                                .last()
                                .map(|e| e.end().0 as u32)
                                .unwrap_or(after.return_.0 as u32);
                            pending.push(Diagnostic {
                                pos,
                                end,
                                category: String::new(),
                                message: msg.clone(),
                                suggested_fixes: vec![SuggestedFix {
                                    message: format!("Replace loop by call to slices.{func_name}"),
                                    text_edits: with_imports_after(
                                        &import_edits,
                                        // Two edits, as upstream: delete the
                                        // loop up to the next statement, then
                                        // rewrite that `return`.
                                        vec![
                                            TextEdit {
                                                pos,
                                                end: after.return_.0 as u32,
                                                new_text: String::new(),
                                                empty_non_nil: false,
                                            },
                                            TextEdit {
                                                pos: after.return_.0 as u32,
                                                end,
                                                new_text: format!("return {neg}{contains}"),
                                                empty_non_nil: false,
                                            },
                                        ],
                                    ),
                                }],
                                related: Vec::new(),
                                url: String::new(),
                                severity: String::new(),
                                ..Diagnostic::default()
                            });
                            continue;
                        }
                    }
                }
            }
            // General return: for ... { if cond { stmts; return x } } → if Contains { ... }
            let end = rng.body.end().0 as u32;
            pending.push(Diagnostic {
                pos,
                end,
                category: String::new(),
                message: msg,
                suggested_fixes: vec![SuggestedFix {
                    message: format!("Replace loop by call to slices.{func_name}"),
                    text_edits: with_imports_after(
                        &import_edits,
                        vec![
                            TextEdit {
                                pos,
                                end: if_stmt.body.pos().0 as u32,
                                new_text: format!("if {contains} "),
                                empty_non_nil: false,
                            },
                            TextEdit {
                                pos: if_stmt.body.end().0 as u32,
                                end,
                                new_text: String::new(),
                                empty_non_nil: false,
                            },
                        ],
                    ),
                }],
                related: Vec::new(),
                url: String::new(),
                severity: String::new(),
                ..Diagnostic::default()
            });
            continue;
        }

        // break variants
        if !is_unlabeled_break(last) {
            continue;
        }
        // Sole break → empty if; skip (upstream #77677).
        if body.len() == 1 {
            continue;
        }

        // Special: prev=`lhs = false`; body=`lhs = true; break`
        if body.len() == 2 {
            if let Stmt::AssignStmt(assign) = &body[0] {
                if assign.tok == Some(Token::ASSIGN)
                    && assign.lhs.len() == 1
                    && assign.rhs.len() == 1
                {
                    if let Some(assign_bool) = is_true_or_false_lit(&assign.rhs[0]) {
                        if let Some(j) = i.checked_sub(1) {
                            if let Stmt::AssignStmt(prev) = &list[j] {
                                if (prev.tok == Some(Token::ASSIGN)
                                    || prev.tok == Some(Token::DEFINE))
                                    && prev.lhs.len() == 1
                                    && prev.rhs.len() == 1
                                    && code::same_non_dynamic(pass, &prev.lhs[0], &assign.lhs[0])
                                {
                                    if let Some(prev_bool) = is_true_or_false_lit(&prev.rhs[0]) {
                                        if assign_bool != prev_bool {
                                            let neg = if assign_bool { "" } else { "!" };
                                            let end = rng.body.end().0 as u32;
                                            // Upstream replaces the previous
                                            // assignment's *right-hand side*
                                            // only, so whichever token the
                                            // source used survives. Rewriting
                                            // from the lhs and spelling `=`
                                            // turned `found := false` into
                                            // `found = slices.Contains(…)` —
                                            // `undefined: found`, a fix that
                                            // does not compile.
                                            let rhs_pos = prev.rhs[0].pos().0 as u32;
                                            let rhs_end = prev.rhs[0].end().0 as u32;
                                            pending.push(Diagnostic {
                                                // `Pos: rng.Pos()` for every
                                                // spelling. The fix starts at
                                                // `found := false`; the finding
                                                // does not.
                                                pos,
                                                end,
                                                category: String::new(),
                                                message: msg.clone(),
                                                suggested_fixes: vec![SuggestedFix {
                                                    message: format!(
                                                        "Replace loop by call to slices.{func_name}"
                                                    ),
                                                    text_edits: with_imports_after(
                                                        &import_edits,
                                                        vec![
                                                            TextEdit {
                                                                pos: rhs_pos,
                                                                end: rhs_end,
                                                                new_text: format!(
                                                                    "{neg}{contains}"
                                                                ),
                                                                empty_non_nil: false,
                                                            },
                                                            // Delete the loop
                                                            // and the space
                                                            // before it.
                                                            TextEdit {
                                                                pos: rhs_end,
                                                                end,
                                                                new_text: String::new(),
                                                                empty_non_nil: false,
                                                            },
                                                        ],
                                                    ),
                                                }],
                                                related: Vec::new(),
                                                url: String::new(),
                                                severity: String::new(),
                                                ..Diagnostic::default()
                                            });
                                            continue;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // General: for ... { if cond { stmts; break } } → if Contains { stmts }
        let end = rng.body.end().0 as u32;
        let before_break_end = body[body.len() - 2].end().0 as u32;
        pending.push(Diagnostic {
            pos,
            end,
            category: String::new(),
            message: msg,
            suggested_fixes: vec![SuggestedFix {
                message: format!("Replace loop by call to slices.{func_name}"),
                text_edits: with_imports_after(
                    &import_edits,
                    vec![
                        TextEdit {
                            pos,
                            end: if_stmt.body.pos().0 as u32,
                            new_text: format!("if {contains} "),
                            empty_non_nil: false,
                        },
                        TextEdit {
                            pos: before_break_end,
                            end: last.end().0 as u32,
                            new_text: String::new(),
                            empty_non_nil: false,
                        },
                        TextEdit {
                            pos: if_stmt.body.end().0 as u32,
                            end,
                            new_text: String::new(),
                            empty_non_nil: false,
                        },
                    ],
                ),
            }],
            related: Vec::new(),
            url: String::new(),
            severity: String::new(),
            ..Diagnostic::default()
        });
    }
}

fn check_mapsloop(
    pass: &Pass<'_>,
    file: &File,
    range_stmt: &RangeStmt,
    pending: &mut Vec<Diagnostic>,
) {
    // Skip stdlib packages where a maps import would cycle (maps itself).
    if pass.pkg().pkg_path == "maps" || pass.pkg().pkg_path.starts_with("maps/") {
        return;
    }
    let pos = range_stmt.for_.0 as u32;
    if !go_at_least(pass, pos, "go1.23") {
        return;
    }
    if range_stmt.tok != Some(Token::DEFINE) {
        return;
    }
    let Some(key) = range_stmt.key.as_ref() else {
        return;
    };
    let Some(value) = range_stmt.value.as_ref() else {
        return;
    };
    // Body must be a single `m[k] = v` (or `:=`) assignment.
    if range_stmt.body.list.len() != 1 {
        return;
    }
    let Stmt::AssignStmt(assign) = &range_stmt.body.list[0] else {
        return;
    };
    if assign.tok != Some(Token::ASSIGN) && assign.tok != Some(Token::DEFINE) {
        return;
    }
    if assign.lhs.len() != 1 || assign.rhs.len() != 1 {
        return;
    }
    let Expr::IndexExpr(index) = &assign.lhs[0] else {
        return;
    };
    if !code::same_non_dynamic(pass, key, &index.index) {
        return;
    }
    if !code::same_non_dynamic(pass, value, &assign.rhs[0]) {
        return;
    }
    // Reject e.g. f(k, v)[k] = v
    if expr_uses_loop_vars(pass, &index.x, key, value) {
        return;
    }
    // Source x must be a map (iter.Seq2 → Insert/Collect is DEFERRED).
    let Some(src_map) = underlying_map(pass, &range_stmt.x) else {
        return;
    };
    let Some(dst_map) = underlying_map(pass, &index.x) else {
        return;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    let Some(index_ty) = type_of(pass, &assign.lhs[0]) else {
        return;
    };
    let Some(value_ty) = type_of(pass, value) else {
        return;
    };
    let Some(key_ty) = type_of(pass, key) else {
        return;
    };
    // No implicit conversion of key or value.
    if !types_identical(pass, index_ty, value_ty) {
        return;
    }
    if !types_identical(pass, map_key(&artifacts.types, dst_map), key_ty) {
        return;
    }
    // Also require source map key/elem match (defensive; usually follows from assignability).
    if !types_identical(pass, map_key(&artifacts.types, src_map), key_ty)
        || !types_identical(pass, map_elem(&artifacts.types, src_map), value_ty)
    {
        return;
    }

    let Some(m_text) = expr_text_src(pass, &index.x) else {
        return;
    };
    let Some(x_text) = expr_text_src(pass, &range_stmt.x) else {
        return;
    };
    let end = range_stmt.body.end().0 as u32;
    let report_pos = assign.lhs[0].pos().0 as u32;
    let report_end = assign.lhs[0].end().0 as u32;
    let Some((prefix, mut text_edits)) = refactor::add_import(pass, file, "maps", "maps", "Copy", pos)
    else {
        return;
    };
    text_edits.push(TextEdit {
        pos,
        end,
        new_text: format!("{prefix}Copy({m_text}, {x_text})"),
        empty_non_nil: false,
    });
    pending.push(Diagnostic {
        pos: report_pos,
        end: report_end,
        category: String::new(),
        message: "Replace m[k]=v loop with maps.Copy".into(),
        suggested_fixes: vec![SuggestedFix {
            message: "Replace m[k]=v loop with maps.Copy".into(),
            text_edits,
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

/// The four functions upstream's index looks up: `strings.Split`,
/// `strings.Fields`, **`bytes.Split` and `bytes.Fields`**. `bytes` grew
/// `SplitSeq`/`FieldsSeq` in the same release, and the analyzer's own doc
/// comment lists them; guff had only the `strings` half, so syncthing's
/// `bytes.Split(data, []byte("\n"))` in `cmd/syncthing/crash_reporting.go`
/// went unreported.
fn split_or_fields_seq_name(pass: &Pass<'_>, call: &CallExpr) -> Option<&'static str> {
    if code::is_call_to(pass, call, "strings.Split") || code::is_call_to(pass, call, "bytes.Split")
    {
        Some("SplitSeq")
    } else if code::is_call_to(pass, call, "strings.Fields")
        || code::is_call_to(pass, call, "bytes.Fields")
    {
        Some("FieldsSeq")
    } else {
        None
    }
}

fn check_stringsseq(pass: &Pass<'_>, range_stmt: &RangeStmt, pending: &mut Vec<Diagnostic>) {
    let pos = range_stmt.for_.0 as u32;
    if !go_at_least(pass, pos, "go1.24") {
        return;
    }
    // SplitSeq/FieldsSeq are iter.Seq (value only); reject non-blank keys.
    if let Some(key) = range_stmt.key.as_ref() {
        if ident_name(key) != Some("_") {
            return;
        }
    }
    let Expr::CallExpr(call) = &range_stmt.x else {
        return;
    };
    let Some(seq_name) = split_or_fields_seq_name(pass, call) else {
        return;
    };
    let Some(fun_text) = expr_text_src(pass, &call.fun) else {
        return;
    };
    // strings.Split → strings.SplitSeq (replace the selector leaf).
    let new_fun = if let Some(prefix) = fun_text.rsplit_once('.') {
        format!("{}.{}", prefix.0, seq_name)
    } else {
        seq_name.to_string()
    };
    let _ = new_fun;
    let old_fn_name = fun_text.rsplit_once('.').map_or(fun_text.as_str(), |p| p.1);
    report_stringsseq(range_stmt, call, old_fn_name, seq_name, pending);
}

/// The report both spellings share. Upstream names only the *function*, not the
/// qualified selector: `Ranging over SplitSeq is more efficient`, never
/// `strings.SplitSeq` (x/tools v0.44.0 `modernize/stringsseq.go:126`).
fn report_stringsseq(
    range_stmt: &RangeStmt,
    call: &CallExpr,
    old_fn_name: &str,
    seq_name: &str,
    pending: &mut Vec<Diagnostic>,
) {
    let Expr::SelectorExpr(sel) = &*call.fun else {
        return;
    };
    // The fix first deletes the blank key: `for _, line :=` → `for line :=`,
    // `for _ :=` → `for`.
    let mut text_edits = Vec::new();
    if let Some(key) = range_stmt.key.as_ref() {
        let end = range_stmt
            .value
            .as_ref()
            .map(|v| v.pos())
            .unwrap_or(range_stmt.range_);
        text_edits.push(TextEdit {
            pos: key.pos().0 as u32,
            end: end.0 as u32,
            new_text: String::new(),
            empty_non_nil: false,
        });
    }
    text_edits.push(TextEdit {
        pos: sel.sel.pos().0 as u32,
        end: sel.sel.end().0 as u32,
        new_text: seq_name.to_string(),
        empty_non_nil: false,
    });
    pending.push(Diagnostic {
        pos: call.fun.pos().0 as u32,
        end: call.fun.end().0 as u32,
        category: String::new(),
        message: format!("Ranging over {seq_name} is more efficient"),
        suggested_fixes: vec![SuggestedFix {
            message: format!("Replace {old_fn_name} with {seq_name}"),
            text_edits,
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

/// The *indirect* spelling, which guff did not have at all:
///
/// ```go
/// lines := strings.Split(s, "\n")
/// for _, line := range lines {
/// ```
///
/// Upstream accepts it when the range operand is an identifier defined by the
/// immediately preceding `:=` in the same block, that statement has exactly one
/// name and one value, and the range is the variable's **sole** use — otherwise
/// rewriting the call would change what the other uses see
/// (`stringsseq.go:72-92`, `soleUseIs`). syncthing writes it seven times, and
/// two of those are this form.
fn check_stringsseq_block(pass: &Pass<'_>, block: &BlockStmt, pending: &mut Vec<Diagnostic>) {
    for i in 1..block.list.len() {
        let Stmt::RangeStmt(range_stmt) = &block.list[i] else {
            continue;
        };
        if !go_at_least(pass, range_stmt.for_.0 as u32, "go1.24") {
            continue;
        }
        if let Some(key) = range_stmt.key.as_ref() {
            if ident_name(key) != Some("_") {
                continue;
            }
        }
        let Expr::Ident(operand) = &range_stmt.x else {
            continue;
        };
        let Stmt::AssignStmt(assign) = &block.list[i - 1] else {
            continue;
        };
        if assign.tok != Some(Token::DEFINE) || assign.lhs.len() != 1 || assign.rhs.len() != 1 {
            continue;
        }
        let Expr::Ident(defined) = &assign.lhs[0] else {
            continue;
        };
        let Expr::CallExpr(call) = &assign.rhs[0] else {
            continue;
        };
        let Some(info) = pass.types_info() else {
            return;
        };
        let Some(def_obj) = info.defs.get(&defined.id).copied().flatten() else {
            continue;
        };
        if info.uses.get(&operand.id).copied() != Some(def_obj) {
            continue;
        }
        if !sole_use_is(pass, def_obj, operand.id) {
            continue;
        }
        let Some(seq_name) = split_or_fields_seq_name(pass, call) else {
            continue;
        };
        let Some(fun_text) = expr_text_src(pass, &call.fun) else {
            continue;
        };
        let old_fn_name = fun_text.rsplit_once('.').map_or(fun_text.as_str(), |p| p.1);
        report_stringsseq(range_stmt, call, old_fn_name, seq_name, pending);
    }
}

/// `soleUseIs` (x/tools `modernize/testingcontext.go:162`): `obj` is used, and
/// every use of it is `ident_id`.
fn sole_use_is(pass: &Pass<'_>, obj: ObjectId, ident_id: u32) -> bool {
    let Some(info) = pass.types_info() else {
        return false;
    };
    let mut seen = false;
    for (id, used) in &info.uses {
        if *used != obj {
            continue;
        }
        if *id != ident_id {
            return false;
        }
        seen = true;
    }
    seen
}

fn is_named_pkg_type(pass: &Pass<'_>, typ: TypeId, pkg: &str, name: &str) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let typ = unalias_readonly(&artifacts.types, typ);
    let typ = match artifacts.types.get(typ) {
        TypeData::Pointer(p) => unalias_readonly(&artifacts.types, p.elem()),
        _ => typ,
    };
    let TypeData::Named(_) = artifacts.types.get(typ) else {
        return false;
    };
    let obj = named_obj(&artifacts.types, typ);
    if obj.name(&artifacts.objects) != name {
        return false;
    }
    obj.pkg(&artifacts.objects)
        .is_some_and(|p| artifacts.packages.get(p).path() == pkg)
}

fn is_waitgroup_method(pass: &Pass<'_>, call: &CallExpr, method: &str) -> bool {
    let Expr::SelectorExpr(sel) = &*call.fun else {
        return false;
    };
    if sel.sel.name != method {
        return false;
    }
    let Some(info) = pass.types_info() else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(obj_id) = info.uses.get(&sel.sel.id).copied() else {
        return false;
    };
    if !matches!(artifacts.objects.get(obj_id), ObjectData::Func(_)) {
        return false;
    }
    let Some(sig_id) = obj_id.typ(&artifacts.objects) else {
        return false;
    };
    let Some(recv) = signature_recv(&artifacts.types, sig_id) else {
        return false;
    };
    let Some(recv_typ) = recv.typ(&artifacts.objects) else {
        return false;
    };
    is_named_pkg_type(pass, recv_typ, "sync", "WaitGroup")
}

fn waitgroup_recv(call: &CallExpr) -> Option<&Expr> {
    match &*call.fun {
        Expr::SelectorExpr(sel) => Some(sel.x.as_ref()),
        _ => None,
    }
}

/// The span of the `wg.Done()` statement upstream pairs with a `wg.Add(1)`,
/// if the literal's body has one.
///
/// Two shapes, and the order of the test is upstream's: a leading
/// `defer wg.Done()` wins over a trailing `wg.Done()` when a body has both.
/// The receiver has to be the same one the `Add` was called on — a
/// `go func(){ b.Done() }()` after `a.Add(1)` is not a pair.
/// `cannotRecover`: no `defer` directly in `body` (not in a nested func
/// literal) can recover — each one defers a func literal that calls no
/// `recover` outside its own nested literals. Any other deferred call (a named
/// function) might.
fn cannot_recover(pass: &Pass<'_>, body: &BlockStmt) -> bool {
    let mut res = true;
    walk::inspect(NodeRef::BlockStmt(body), |n| match n {
        Some(NodeRef::DeferStmt(d)) => {
            match unparen_expr(&d.call.fun) {
                Expr::FuncLit(lit) if !contains_recover(pass, &lit.body) => {}
                _ => res = false,
            }
            false
        }
        Some(NodeRef::FuncLit(_)) => false,
        _ => true,
    });
    res
}

fn contains_recover(pass: &Pass<'_>, body: &BlockStmt) -> bool {
    let mut found = false;
    walk::inspect(NodeRef::BlockStmt(body), |n| match n {
        _ if found => false,
        Some(NodeRef::CallExpr(c)) if code::is_call_to(pass, c, "recover") => {
            found = true;
            false
        }
        Some(NodeRef::FuncLit(_)) => false,
        _ => true,
    });
    found
}

fn waitgroupgo_done_span(
    pass: &Pass<'_>,
    body: &BlockStmt,
    add_recv: &Expr,
) -> Option<(u32, u32)> {
    let matches_recv = |call: &CallExpr| {
        is_waitgroup_method(pass, call, "Done")
            && waitgroup_recv(call)
                .is_some_and(|recv| code::same_non_dynamic(pass, add_recv, recv))
    };
    if let Some(Stmt::DeferStmt(defer_stmt)) = body.list.first() {
        if matches_recv(&defer_stmt.call) {
            return Some((defer_stmt.defer_.0 as u32, defer_stmt.call.end().0 as u32));
        }
    }
    // x/tools v0.50: the trailing form only when nothing in the body can
    // recover a panic — then `Done` at the end and `wg.Go`'s deferred `Done`
    // behave alike.
    if let Some(Stmt::ExprStmt(last)) = body.list.last().filter(|_| cannot_recover(pass, body)) {
        if let Expr::CallExpr(done_call) = &last.x {
            if matches_recv(done_call) {
                return Some((last.x.pos().0 as u32, last.x.end().0 as u32));
            }
        }
    }
    None
}

fn check_waitgroupgo(
    pass: &Pass<'_>,
    file: &File,
    list: &[Stmt],
    pending: &mut Vec<Diagnostic>,
) {
    for i in 0..list.len().saturating_sub(1) {
        let Stmt::ExprStmt(add_stmt) = &list[i] else {
            continue;
        };
        let Expr::CallExpr(add_call) = &add_stmt.x else {
            continue;
        };
        if !is_waitgroup_method(pass, add_call, "Add") || add_call.args.len() != 1 {
            continue;
        }
        if !code::is_integer_constant(pass, &add_call.args[0], 1) {
            continue;
        }
        let Some(add_recv) = waitgroup_recv(add_call) else {
            continue;
        };
        let Stmt::GoStmt(GoStmt { go_, call: go_call }) = &list[i + 1] else {
            continue;
        };
        if !go_call.args.is_empty() {
            continue;
        }
        let Expr::FuncLit(lit) = &*go_call.fun else {
            continue;
        };
        if lit.ty.results.as_ref().is_some_and(|f| !f.list.is_empty()) {
            continue;
        }
        if lit.body.list.is_empty() {
            continue;
        }
        // "Body must start with `defer wg.Done()` or end with `wg.Done()`."
        //
        // guff had only the first. beats' synthexec writes the second three
        // times in a row, and it is the shape a goroutine that does its own
        // error logging naturally takes.
        let done_span = waitgroupgo_done_span(pass, &lit.body, add_recv);
        let Some((done_pos, done_end)) = done_span else {
            continue;
        };
        let pos = go_.0 as u32;
        if !go_at_least(pass, pos, "go1.25") {
            continue;
        }
        let Some(recv_text) = expr_text_src(pass, add_recv) else {
            continue;
        };
        pending.push(Diagnostic {
            pos,
            end: lit.ty.end().0 as u32,
            category: String::new(),
            message: "Goroutine creation can be simplified using WaitGroup.Go".into(),
            suggested_fixes: vec![SuggestedFix {
                message: "Simplify by using WaitGroup.Go".into(),
                text_edits: {
                    // Upstream deletes both statements with
                    // `refactor.DeleteStmt`, which takes the line as well —
                    // leaving the span alone strands a line of whitespace where
                    // `wg.Add(1)` used to be.
                    let mut edits = refactor::delete_stmt(
                        pass,
                        file,
                        add_stmt.x.pos().0 as u32,
                        add_stmt.x.end().0 as u32,
                    );
                    // `slices.Concat(DeleteStmt(add), DeleteStmt(done), …)`:
                    // the `wg.Done()` deletion comes before the `go` rewrite
                    // in the json, though it lies after it in the file.
                    edits.extend(refactor::delete_stmt(pass, file, done_pos, done_end));
                    edits.push(TextEdit {
                        pos,
                        end: go_call.pos().0 as u32,
                        new_text: format!("{recv_text}.Go("),
                        empty_non_nil: false,
                    });
                    // ... }()
                    //      -
                    // ... } )
                    //
                    // Without this the call the goroutine used to make is left
                    // behind inside the one being built: `wg.Go(func() {…}()`,
                    // which does not parse. A missing edit is invisible to
                    // every finding-set gate — the diagnostic is identical
                    // either way — and shows up only as a tree that stops
                    // compiling (COMPAT-HARDENING, `compat/fix/`).
                    edits.push(TextEdit {
                        pos: go_call.lparen.0 as u32,
                        end: go_call.rparen.0 as u32,
                        new_text: String::new(),
                        empty_non_nil: false,
                    });
                    edits
                },
            }],
            related: Vec::new(),
            url: String::new(),
            severity: String::new(),
            ..Diagnostic::default()
        });
    }
}

fn is_simple_dec(post: &Stmt, index_name: &str) -> bool {
    match post {
        Stmt::IncDecStmt(IncDecStmt { x, tok, .. }) => {
            *tok == Token::DEC && ident_name(x) == Some(index_name)
        }
        Stmt::AssignStmt(a)
            if a.tok == Some(Token::SubAssign)
                && a.lhs.len() == 1
                && a.rhs.len() == 1
                && ident_name(&a.lhs[0]) == Some(index_name) =>
        {
            matches!(&a.rhs[0], Expr::BasicLit(lit) if lit.value == "1")
        }
        _ => false,
    }
}

fn index_mutated_in_body(pass: &Pass<'_>, body: &BlockStmt, index_obj: ObjectId) -> bool {
    let mut mutated = false;
    walk::inspect(NodeRef::BlockStmt(body), |n| {
        let Some(n) = n else {
            return true;
        };
        match n {
            NodeRef::AssignStmt(a) => {
                for lhs in &a.lhs {
                    if let Expr::Ident(id) = lhs {
                        if ident_obj(pass, id) == Some(index_obj) {
                            mutated = true;
                            return false;
                        }
                    }
                }
            }
            NodeRef::IncDecStmt(IncDecStmt { x, .. }) => {
                if let Expr::Ident(id) = x {
                    if ident_obj(pass, id) == Some(index_obj) {
                        mutated = true;
                        return false;
                    }
                }
            }
            NodeRef::UnaryExpr(u) if u.op == Token::AND => {
                if let Expr::Ident(id) = u.x.as_ref() {
                    if ident_obj(pass, id) == Some(index_obj) {
                        mutated = true;
                        return false;
                    }
                }
            }
            _ => {}
        }
        true
    });
    mutated
}

/// `slicesclip` (x/tools v0.50, new in golangci-lint 2.14.0):
/// `x[:len(x):len(x)]` on a slice → `slices.Clip(x)`, when `x` has no effects
/// and `len` is the builtin.
fn check_slicesclip(pass: &Pass<'_>, file: &File, slice: &SliceExpr, pending: &mut Vec<Diagnostic>) {
    // `within(pass, "slices", "runtime")`.
    let path = pass.pkg().pkg_path.as_str();
    if ["slices", "runtime"].iter().any(|p| path == *p || path.starts_with(&format!("{p}/"))) {
        return;
    }
    let pos = slice.x.pos().0 as u32;
    if !go_at_least(pass, pos, "go1.21") {
        return;
    }
    if !slice.slice3 || slice.low.is_some() || type_kind(pass, &slice.x) != Some(TypeKind::Slice) {
        return;
    }
    let is_len_x = |e: Option<&Expr>| {
        matches!(e, Some(Expr::CallExpr(c))
            if c.args.len() == 1
                && code::is_call_to(pass, c, "len")
                && code::equal_syntax(&c.args[0], &slice.x))
    };
    if !is_len_x(slice.high.as_deref()) || !is_len_x(slice.max.as_deref()) {
        return;
    }
    if expr_has_effects(pass, &slice.x) {
        return;
    }
    let Some(sx) = expr_text_src(pass, &slice.x) else {
        return;
    };
    let Some((prefix, mut edits)) = refactor::add_import(pass, file, "slices", "slices", "Clip", pos)
    else {
        return;
    };
    let end = (slice.rbrack.0 + 1) as u32;
    edits.push(TextEdit {
        pos,
        end,
        new_text: format!("{prefix}Clip({sx})"),
        empty_non_nil: false,
    });
    pending.push(Diagnostic {
        pos,
        end,
        category: String::new(),
        message: "x[:len(x):len(x)] can be simplified using slices.Clip".into(),
        suggested_fixes: vec![SuggestedFix {
            message: format!("Replace with slices.Clip({sx})"),
            text_edits: edits,
        }],
        ..Diagnostic::default()
    });
}

fn check_slicesbackward(
    pass: &Pass<'_>,
    file: &File,
    for_stmt: &ForStmt,
    pending: &mut Vec<Diagnostic>,
) {
    if pass.pkg().pkg_path == "slices" || pass.pkg().pkg_path.starts_with("slices/") {
        return;
    }
    let pos = for_stmt.for_.0 as u32;
    if !go_at_least(pass, pos, "go1.23") {
        return;
    }
    let Some(Stmt::AssignStmt(init)) = for_stmt.init.as_deref() else {
        return;
    };
    if init.lhs.len() != 1 || init.rhs.len() != 1 {
        return;
    }
    // x/tools v0.50: only `i := len(s) - 1`. Rewriting an assignment to an
    // existing variable would change its value after the loop (-1).
    if init.tok != Some(Token::DEFINE) {
        return;
    }
    let Some(index_name) = ident_name(&init.lhs[0]) else {
        return;
    };
    let Expr::BinaryExpr(bin) = &init.rhs[0] else {
        return;
    };
    if bin.op != Token::SUB || !code::is_integer_constant(pass, &bin.y, 1) {
        return;
    }
    let Expr::CallExpr(len_call) = bin.x.as_ref() else {
        return;
    };
    if !code::is_call_to(pass, len_call, "len") || len_call.args.len() != 1 {
        return;
    }
    if type_kind(pass, &len_call.args[0]) != Some(TypeKind::Slice) {
        return;
    }
    let Some(Expr::BinaryExpr(cond)) = for_stmt.cond.as_ref() else {
        return;
    };
    if cond.op != Token::GEQ
        || ident_name(&cond.x) != Some(index_name)
        || !code::is_integer_constant(pass, &cond.y, 0)
    {
        return;
    }
    let Some(post) = for_stmt.post.as_deref() else {
        return;
    };
    if !is_simple_dec(post, index_name) {
        return;
    }
    let Expr::Ident(index_id) = &init.lhs[0] else {
        return;
    };
    let Some(index_obj) = ident_obj(pass, index_id) else {
        return;
    };
    let slice_expr = &len_call.args[0];
    let Some(slice_text) = expr_text_src(pass, slice_expr) else {
        return;
    };

    // One walk over the body classifies every use of i (source order is
    // `index.Uses` order):
    //   i assigned or address-taken            -> no fix at all
    //   s[i] that is itself assigned/addressed  -> no fix (v would be a copy)
    //   s[i]                                    -> replaced by the value var,
    //                                              or, for the first
    //                                              `name := s[i]`, deleted
    //   s'[i] for another s', or anything else  -> other use
    let mut bail = false;
    let mut first_assign: Option<&guff::ast::AssignStmt> = None;
    let mut first_assign_site: (u32, u32) = (0, 0);
    let mut replace: Vec<(u32, u32)> = Vec::new();
    let mut slice_idxs = 0usize;
    let mut other_uses = 0usize;
    let mut stack = Vec::new();
    walk::preorder_stack(NodeRef::BlockStmt(&for_stmt.body), &mut stack, |n, anc| {
        if bail {
            return false;
        }
        let NodeRef::Ident(id) = n else { return true };
        if ident_obj(pass, id) != Some(index_obj) {
            return true;
        }
        if guff_analysis::typesinternal::is_assigned_or_address_taken(pass, n, anc) {
            bail = true; // i is mutated in the loop body
            return false;
        }
        let parent = anc.last().copied();
        if let Some(NodeRef::IndexExpr(ix)) = parent {
            if walk::expr_ref(&ix.index).erased_ptr() == n.erased_ptr() {
                let pa = &anc[..anc.len() - 1];
                if guff_analysis::typesinternal::is_assigned_or_address_taken(pass, parent.unwrap(), pa) {
                    bail = true;
                    return false;
                }
                // x/tools v0.53.0: compare by object, not just by name: a
                // declaration in the body may shadow a variable of the slice
                // expression, and then ix.x denotes a different slice.
                let same_obj = |x: &guff::ast::Ident, y: &guff::ast::Ident| {
                    x.name == y.name && ident_obj(pass, x) == ident_obj(pass, y)
                };
                if code::equal_with(&ix.x, slice_expr, &same_obj) {
                    slice_idxs += 1;
                    if first_assign.is_none() {
                        if let Some(NodeRef::AssignStmt(a)) = pa.last().copied() {
                            let in_rhs = a
                                .rhs
                                .iter()
                                .any(|r| walk::expr_ref(r).erased_ptr() == parent.unwrap().erased_ptr());
                            // x/tools v0.52: the declaration must be the
                            // body's first statement. Anywhere else (inner
                            // loop, func lit, if, after a label) it may run
                            // zero or several times per iteration, while the
                            // range variable is assigned exactly once.
                            let is_first_stmt = matches!(
                                for_stmt.body.list.first(),
                                Some(Stmt::AssignStmt(first)) if std::ptr::eq(first, a)
                            );
                            if in_rhs && a.lhs.len() == 1 && a.tok == Some(Token::DEFINE) && is_first_stmt {
                                first_assign = Some(a);
                                first_assign_site = (ix.x.pos().0 as u32, (ix.rbrack.0 + 1) as u32);
                                return true;
                            }
                        }
                    }
                    replace.push((ix.x.pos().0 as u32, (ix.rbrack.0 + 1) as u32));
                    return true;
                }
            }
        }
        other_uses += 1;
        true
    });
    if bail {
        return;
    }
    // x/tools v0.52: the fix evaluates s once, in the range header; if the
    // body evaluates it again in s[i] and it has effects, that changes the
    // program.
    if slice_idxs > 0 && expr_has_effects(pass, slice_expr) {
        return;
    }
    // x/tools v0.53.0: the iterator captures the slice once; if a variable of
    // the slice expression is assigned or address-taken in the body, a later
    // s[i] may index a different slice.
    if slice_idxs > 0 && slicesbackward_slice_vars_mutated(pass, for_stmt, slice_expr) {
        return;
    }
    // x/tools v0.52: the body reads neither i nor s[i], so the direction is
    // not observable and there is nothing for slices.Backward to express.
    if other_uses == 0 && slice_idxs == 0 {
        return;
    }

    let end = post.end().0 as u32;
    let header_pos = init.lhs[0].pos().0 as u32;
    let Some((prefix, mut text_edits)) =
        refactor::add_import(pass, file, "slices", "slices", "Backward", pos)
    else {
        return;
    };
    let elem_name = slicesbackward_value_name(
        pass,
        for_stmt,
        &mut first_assign,
        first_assign_site,
        &mut replace,
        &slice_text,
    );
    for (ipos, iend) in &replace {
        text_edits.push(TextEdit {
            pos: *ipos,
            end: *iend,
            new_text: elem_name.clone(),
            empty_non_nil: false,
        });
    }
    if let Some(a) = first_assign {
        text_edits.push(TextEdit {
            pos: node_pos(NodeRef::AssignStmt(a)).0 as u32,
            end: node_end(NodeRef::AssignStmt(a)).0 as u32,
            new_text: String::new(),
            empty_non_nil: false,
        });
    }
    let vars = if other_uses == 0 {
        format!("_, {elem_name}")
    } else if slice_idxs == 0 {
        index_name.to_string()
    } else {
        format!("{index_name}, {elem_name}")
    };
    text_edits.push(TextEdit {
        pos: header_pos,
        end,
        new_text: format!("{vars} := range {prefix}Backward({slice_text})"),
        empty_non_nil: false,
    });
    pending.push(Diagnostic {
        pos: header_pos,
        end,
        category: "slicesbackward".into(),
        message: "backward loop over slice can be modernized using slices.Backward".into(),
        suggested_fixes: vec![SuggestedFix {
            // Upstream names the package here literally, not through the
            // prefix: the fix message says slices.Backward even when the edit
            // writes an alias.
            message: format!("Replace with range slices.Backward({slice_text})"),
            text_edits,
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

/// slicesbackward (x/tools v0.53.0): whether some `*types.Var` used in
/// `slice_expr` has a use in the loop body that is assigned or address-taken.
/// A field use is judged by its whole selector: `ptr.items = …` assigns the
/// field, not `ptr`.
fn slicesbackward_slice_vars_mutated(pass: &Pass<'_>, for_stmt: &ForStmt, slice_expr: &Expr) -> bool {
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return false;
    };
    let mut vars: Vec<ObjectId> = Vec::new();
    walk::preorder(walk::expr_ref(slice_expr), |n| {
        if let NodeRef::Ident(id) = n {
            if let Some(&obj) = info.uses.get(&id.id) {
                if matches!(artifacts.objects.get(obj), ObjectData::Var(_)) && !vars.contains(&obj) {
                    vars.push(obj);
                }
            }
        }
        true
    });
    if vars.is_empty() {
        return false;
    }
    let mut mutated = false;
    let mut stack = Vec::new();
    walk::preorder_stack(NodeRef::BlockStmt(&for_stmt.body), &mut stack, |n, anc| {
        if mutated {
            return false;
        }
        let NodeRef::Ident(id) = n else { return true };
        if !info.uses.get(&id.id).is_some_and(|o| vars.contains(o)) {
            return true;
        }
        let (cur, up) = match anc.last().copied() {
            Some(sel @ NodeRef::SelectorExpr(se)) if std::ptr::eq(&se.sel, id) => {
                (sel, &anc[..anc.len() - 1])
            }
            _ => (n, anc),
        };
        mutated = guff_analysis::typesinternal::is_assigned_or_address_taken(pass, cur, up);
        !mutated
    });
    mutated
}

/// slicesbackward's choice of the value variable (x/tools v0.53.0
/// slicesbackward.go:273-350).
///
/// The first `name := s[i]` lends its name unless `name` is shadowed at one of
/// the s[i] sites to replace, or (with other sites to replace) `name` is
/// assigned or address-taken — then the declaration stays, its s[i] joins
/// `replace`, and `first_assign` is cleared. Otherwise the name comes from
/// `chooseValueName`, numbered (`v0`, `v1`, …) until it is fresh: not a
/// universe name, not an object visible at the body's start that the body
/// uses outside the s[i] sites being replaced, and not shadowed at any site.
fn slicesbackward_value_name(
    pass: &Pass<'_>,
    for_stmt: &ForStmt,
    first_assign: &mut Option<&guff::ast::AssignStmt>,
    first_assign_site: (u32, u32),
    replace: &mut Vec<(u32, u32)>,
    slice_text: &str,
) -> String {
    let preferred = slicesbackward_choose_value_name(slice_text);
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return match first_assign {
            Some(guff::ast::AssignStmt { lhs, .. }) => ident_name(&lhs[0]).unwrap_or("v").to_string(),
            None => preferred,
        };
    };
    let (scopes, objects) = (&artifacts.scopes, &artifacts.objects);
    let pkg_scope = artifacts.packages.get(artifacts.type_pkg).scope();
    // `lookup(info, cur, name)`: name resolved in the innermost scope at pos.
    let lookup = |pos: u32, name: &str| -> Option<ObjectId> {
        let at = guff_types::scope::innermost(scopes, pkg_scope, pos).unwrap_or(pkg_scope);
        guff_types::scope::lookup_parent(scopes, objects, at, name, pos).map(|(_, o)| o)
    };
    let shadowed = |replace: &[(u32, u32)], name: &str, want: Option<ObjectId>| {
        replace.iter().any(|&(p, _)| lookup(p, name) != want)
    };
    // Uses (not declarations) of obj in the loop body, with their ancestors.
    let body = NodeRef::BlockStmt(&for_stmt.body);

    if let Some(a) = *first_assign {
        if let Expr::Ident(ident) = &a.lhs[0] {
            let obj = info.defs.get(&ident.id).copied().flatten();
            let mutated = || {
                let Some(obj) = obj else { return false };
                let mut found = false;
                let mut stack = Vec::new();
                walk::preorder_stack(body, &mut stack, |n, anc| {
                    if found {
                        return false;
                    }
                    if let NodeRef::Ident(id) = n {
                        if info.uses.get(&id.id) == Some(&obj)
                            && guff_analysis::typesinternal::is_assigned_or_address_taken(pass, n, anc)
                        {
                            found = true;
                            return false;
                        }
                    }
                    true
                });
                found
            };
            if shadowed(replace, &ident.name, obj) || (!replace.is_empty() && mutated()) {
                // Also replace s[i] in "name := s[i]", and pick another name.
                replace.push(first_assign_site);
                *first_assign = None;
            } else {
                return ident.name.clone();
            }
        }
    }

    let in_universe = crate::predeclared::is_predeclared;
    let body_pos = for_stmt.body.lbrace.0 as u32;
    let fresh = |name: &str| {
        let outer = lookup(body_pos, name);
        if let Some(outer) = outer {
            let mut used = false;
            walk::preorder(body, |n| {
                if let NodeRef::Ident(id) = n {
                    let p = id.pos().0 as u32;
                    if info.uses.get(&id.id) == Some(&outer)
                        && !replace.iter().any(|&(lo, hi)| p >= lo && p < hi)
                    {
                        used = true; // a use that survives the fix
                    }
                }
                !used
            });
            if used {
                return false;
            }
        }
        !shadowed(replace, name, outer)
    };
    let mut elem_name = preferred.clone();
    let mut n = 0u32;
    while !fresh(&elem_name) || in_universe(&elem_name) {
        elem_name = format!("{preferred}{n}");
        n += 1;
    }
    elem_name
}

/// `chooseValueName`: the slice's name less a plural `s` (unless that is a
/// keyword, a universe name or `_`), else its first letter unless that is `_`,
/// else `v`.
fn slicesbackward_choose_value_name(slice_text: &str) -> String {
    if is_go_identifier(slice_text) && slice_text.len() > 1 {
        if let Some(single) = slice_text.strip_suffix('s') {
            if !is_go_keyword(single) && !crate::predeclared::is_predeclared(single) && single != "_" {
                return single.to_string();
            }
        }
        if !slice_text.starts_with('_') {
            return slice_text.chars().next().unwrap().to_string();
        }
    }
    "v".to_string()
}

/// modernize's `freshName(info, index, scope, pos, defCur, useCur,
/// useAfterPos, preferred)`, with the cursors as source spans: `preferred`
/// unless it is visible at `def_pos` *and* referred to within `uses`
/// (`[lo, hi)`), in which case `refactor.FreshName` picks a new one in the
/// scope enclosing `scope_pos`, at `pos`.
fn modernize_fresh_name(
    pass: &Pass<'_>,
    def_pos: u32,
    uses: (u32, u32),
    scope_pos: u32,
    pos: u32,
    preferred: &str,
) -> String {
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return preferred.to_string();
    };
    let pkg_scope = artifacts.packages.get(artifacts.type_pkg).scope();
    let at = guff_types::scope::innermost(&artifacts.scopes, pkg_scope, def_pos).unwrap_or(pkg_scope);
    let Some((_, obj)) =
        guff_types::scope::lookup_parent(&artifacts.scopes, &artifacts.objects, at, preferred, def_pos)
    else {
        return preferred.to_string();
    };
    let mut used = false;
    for file in pass.files() {
        walk::preorder(NodeRef::File(file), |n| {
            if let NodeRef::Ident(id) = n {
                let p = id.pos().0 as u32;
                if p >= uses.0 && p < uses.1 && info.uses.get(&id.id) == Some(&obj) {
                    used = true;
                }
            }
            !used
        });
        if used {
            break;
        }
    }
    if !used {
        return preferred.to_string(); // shadowing is fine
    }
    let scope = guff_types::scope::innermost(&artifacts.scopes, pkg_scope, scope_pos).unwrap_or(pkg_scope);
    refactor::fresh_name(&artifacts.scopes, &artifacts.objects, scope, pos, preferred)
}

fn count_ident_uses_in_file(pass: &Pass<'_>, file: &File, obj: ObjectId) -> usize {
    let Some(info) = pass.types_info() else { return 0 };
    let mut n = 0;
    walk::preorder(NodeRef::File(file), |node| {
        if let NodeRef::Ident(id) = node {
            if info.uses.get(&id.id) == Some(&obj) {
                n += 1;
            }
        }
        true
    });
    n
}

fn is_go_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c == '_' || c.is_alphabetic())
        && chars.all(|c| c == '_' || c.is_alphanumeric())
        && !is_go_keyword(s)
}

fn is_go_keyword(s: &str) -> bool {
    matches!(
        s,
        "break" | "case" | "chan" | "const" | "continue" | "default" | "defer" | "else"
            | "fallthrough" | "for" | "func" | "go" | "goto" | "if" | "import" | "interface"
            | "map" | "package" | "range" | "return" | "select" | "struct" | "switch" | "type"
            | "var"
    )
}

fn format_type(pass: &Pass<'_>, typ: TypeId) -> Option<String> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let pkg = pass.type_pkg();
    let qf = pkg.map(|p| {
        move |id: guff_types::arena::PackageId, parena: &guff_types::arena::PackageArena| {
            if id == p {
                String::new()
            } else {
                parena.get(id).name().to_string()
            }
        }
    });
    let qf_ref = qf.as_ref().map(|f| {
        f as &dyn Fn(guff_types::arena::PackageId, &guff_types::arena::PackageArena) -> String
    });
    Some(type_string(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        typ,
        qf_ref,
    ))
}

/// Port of `modernize.isComplicatedType`: would spelling this type out
/// duplicate an unnamed struct, interface or signature?
///
/// The order of the arms is the whole rule. Upstream tests
/// `typesinternal.NamedOrAlias` *first*, so a named type or an alias answers
/// "no" without anyone looking at what it stands for — and `any` is an alias.
/// An earlier revision unaliased up front, which turned `any` into an unnamed
/// `interface{}` and made `map[string]any` complicated. beats writes
/// `reflect.TypeOf(map[string]any(nil))` and upstream rewrites it.
///
/// The `NamedOrAlias` arm is not a dead end: upstream descends into the type
/// arguments, so `List[struct{}]` is complicated even though `List` is named.
fn is_complicated_type(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return true;
    };
    match artifacts.types.get(typ) {
        TypeData::Named(_) => named_type_args(&artifacts.types, typ)
            .is_some_and(|args| args.list().iter().any(|&a| is_complicated_type(pass, a))),
        TypeData::Alias(a) => a
            .type_args()
            .is_some_and(|args| args.list().iter().any(|&a| is_complicated_type(pass, a))),
        TypeData::Basic(_) | TypeData::TypeParam(_) => false,
        TypeData::Pointer(p) => is_complicated_type(pass, p.elem()),
        TypeData::Slice(s) => is_complicated_type(pass, s.elem()),
        TypeData::Array(a) => is_complicated_type(pass, a.elem()),
        TypeData::Chan(c) => is_complicated_type(pass, c.elem()),
        TypeData::Map(m) => {
            is_complicated_type(pass, m.key()) || is_complicated_type(pass, m.elem())
        }
        // Struct, Interface and Signature are the point of the predicate;
        // everything else (Union, Tuple, …) upstream treats as complicated too.
        _ => true,
    }
}

/// Port of `typesinternal.NoEffects`, negated.
///
/// Upstream walks the whole expression with `ast.Inspect` and flips a flag, so
/// the shapes below are not "this node is safe" — they are "this node adds no
/// effect of its own", and the walk keeps going into its children. An earlier
/// revision matched only the outermost node and answered "no effects" for
/// `hold().s` and `holder{s: effectful()}`, whose effects are one level down.
///
/// The other half of the same defect was a list that was too short. Upstream
/// accepts `BinaryExpr`, `SliceExpr`, `TypeAssertExpr` and `IndexListExpr`, and
/// — through `CallsPureBuiltin` — a call of `len`, `cap`, `complex`, `imag`,
/// `real`, `make`, `new`, `max` or `min`. The last one is why
/// `reflect.TypeOf(*new(string))` is a diagnostic: `*new(T)` is upstream's own
/// spelling for a zero value, and beats' cassandra marshaller writes eleven of
/// them in a row.
///
/// Type syntax and a `FuncLit` have no effects *and* prune the descent, which
/// matters: a `func() { launchMissiles() }` literal is a value, not a call.
fn expr_has_effects(pass: &Pass<'_>, expr: &Expr) -> bool {
    let any = |list: &[Expr]| list.iter().any(|e| expr_has_effects(pass, e));
    let opt = |e: &Option<Box<Expr>>| e.as_deref().is_some_and(|e| expr_has_effects(pass, e));
    match expr {
        Expr::Ident(_) | Expr::BasicLit(_) => false,
        Expr::Ellipsis(e) => opt(&e.elt),
        Expr::ParenExpr(p) => expr_has_effects(pass, &p.x),
        Expr::SelectorExpr(sel) => expr_has_effects(pass, &sel.x),
        Expr::IndexExpr(ix) => expr_has_effects(pass, &ix.x) || expr_has_effects(pass, &ix.index),
        Expr::IndexListExpr(ix) => expr_has_effects(pass, &ix.x) || any(&ix.indices),
        Expr::SliceExpr(sl) => {
            expr_has_effects(pass, &sl.x) || opt(&sl.low) || opt(&sl.high) || opt(&sl.max)
        }
        Expr::TypeAssertExpr(ta) => expr_has_effects(pass, &ta.x) || opt(&ta.ty),
        Expr::StarExpr(st) => expr_has_effects(pass, &st.x),
        Expr::BinaryExpr(b) => expr_has_effects(pass, &b.x) || expr_has_effects(pass, &b.y),
        Expr::KeyValueExpr(kv) => {
            expr_has_effects(pass, &kv.key) || expr_has_effects(pass, &kv.value)
        }
        Expr::CompositeLit(c) => opt(&c.ty) || any(&c.elts),
        // Channel receive (`<-ch`) has effects.
        Expr::UnaryExpr(u) => u.op == Token::ARROW || expr_has_effects(pass, &u.x),
        Expr::CallExpr(call) => {
            let is_conversion = pass
                .types_info()
                .and_then(|i| i.types.get(&call.fun.id()))
                .is_some_and(|tav| tav.mode == OperandMode::TypeExpr);
            if !is_conversion && !calls_pure_builtin(pass, call) {
                return true;
            }
            // The call itself is pure; its operands still might not be.
            expr_has_effects(pass, &call.fun) || any(&call.args)
        }
        // Type syntax: no effects, and the descent stops here.
        Expr::ArrayType(_)
        | Expr::StructType(_)
        | Expr::FuncType(_)
        | Expr::InterfaceType(_)
        | Expr::MapType(_)
        | Expr::ChanType(_) => false,
        // A FuncLit is a value; upstream does not descend into its body.
        Expr::FuncLit(_) => false,
        Expr::BadExpr(_) => true,
    }
}

/// `typesinternal.CallsPureBuiltin`: a built-in that is a pure computation over
/// its operands. Not `append`, `clear`, `close`, `copy`, `delete`, `panic`,
/// `print`, `println` or `recover`.
fn calls_pure_builtin(pass: &Pass<'_>, call: &CallExpr) -> bool {
    let Expr::Ident(id) = unparen_expr(&call.fun) else {
        return false;
    };
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return false;
    };
    let Some(obj) = info.uses.get(&id.id).copied() else {
        return false;
    };
    let ObjectData::Builtin(b) = artifacts.objects.get(obj) else {
        return false;
    };
    matches!(
        b.name(),
        "len" | "cap" | "complex" | "imag" | "real" | "make" | "new" | "max" | "min"
    )
}


/// Like [`is_named_pkg_type`] but does **not** unwrap pointers — needed so
/// `*reflect.Value` is not treated as `reflect.Value` (upstream leaves those alone).
fn is_exact_named_pkg_type(pass: &Pass<'_>, typ: TypeId, pkg: &str, name: &str) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let typ = unalias_readonly(&artifacts.types, typ);
    let TypeData::Named(_) = artifacts.types.get(typ) else {
        return false;
    };
    let obj = named_obj(&artifacts.types, typ);
    if obj.name(&artifacts.objects) != name {
        return false;
    }
    obj.pkg(&artifacts.objects)
        .is_some_and(|p| artifacts.packages.get(p).path() == pkg)
}

/// `x, ok := v.Interface().(T)` → `reflect.TypeAssert[T](v)` (Go 1.25+).
fn check_reflecttypeassert(
    pass: &Pass<'_>,
    file: &File,
    assign: &AssignStmt,
    pending: &mut Vec<Diagnostic>,
) {
    if assign.lhs.len() != 2 || assign.rhs.len() != 1 {
        return;
    }
    if assign.tok != Some(Token::ASSIGN) && assign.tok != Some(Token::DEFINE) {
        return;
    }
    let Expr::TypeAssertExpr(assert) = unparen_expr(&assign.rhs[0]) else {
        return;
    };
    let Some(ty) = assert.ty.as_ref() else {
        return; // type switch
    };
    let Expr::CallExpr(call) = unparen_expr(&assert.x) else {
        return;
    };
    let Expr::SelectorExpr(sel) = unparen_expr(&call.fun) else {
        return; // method expression reflect.Value.Interface(v)
    };
    if sel.sel.name != "Interface" || !call.args.is_empty() {
        return;
    }
    let Some(recv_ty) = type_of(pass, &sel.x) else {
        return;
    };
    // Pointer receiver would need an explicit dereference in the rewrite.
    if !is_exact_named_pkg_type(pass, recv_ty, "reflect", "Value") {
        return;
    }
    let pos = assert.x.pos().0 as u32;
    if !go_at_least(pass, pos, "go1.25") {
        return;
    }
    let Some(tstr) = expr_text_src(pass, ty) else {
        return;
    };
    let end = (assert.rparen.0 + 1) as u32;
    let Some((prefix, import_edits)) =
        refactor::add_import(pass, file, "reflect", "reflect", "TypeAssert", pos)
    else {
        return;
    };
    pending.push(Diagnostic {
        pos,
        end,
        category: String::new(),
        message: format!(
            "Interface().({tstr}) can be simplified using reflect.TypeAssert"
        ),
        suggested_fixes: vec![SuggestedFix {
            message: format!(
                "Replace Interface().({tstr}) by reflect.TypeAssert[{tstr}]"
            ),
            text_edits: with_imports(
                &import_edits,
                vec![
                    TextEdit {
                        pos,
                        end: sel.x.pos().0 as u32,
                        new_text: format!("{prefix}TypeAssert[{tstr}]("),
                        empty_non_nil: false,
                    },
                    TextEdit {
                        pos: sel.x.end().0 as u32,
                        end,
                        new_text: ")".into(),
                        empty_non_nil: false,
                    },
                ],
            ),
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

/// Port of `usesNonTypeSymbol` (x/tools v0.50, golangci-lint 2.14.0): does
/// `expr` name a value — a var, const or func, or anything else whose
/// identifier would vanish in a `TypeFor` rewrite? `TypeOf(pkg.Var)` keeps a
/// deliberate link to `pkg.Var` that `TypeFor[int]()` would cut, so upstream
/// declines. Type names, package names, `nil` and builtins either reappear in
/// the type argument or do not matter to it.
///
/// Upstream walks every node (`ast.Preorder`) and switches on `info.Uses[id]`,
/// so an identifier with no `Uses` entry at all lands in `default` and counts
/// as a value too.
///
/// This replaced `refactor.DeleteUnusedVars`, which v0.44 called on the
/// operand to delete a `var zero T` the rewrite left unused: v0.50 never
/// erases a variable reference, so there is nothing left to delete.
fn uses_non_type_symbol(pass: &Pass<'_>, expr: &Expr) -> bool {
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return false;
    };
    let mut found = false;
    walk::inspect(walk::expr_ref(expr), |n| {
        if found {
            return false;
        }
        if let Some(NodeRef::Ident(id)) = n {
            let type_level = info.uses.get(&id.id).is_some_and(|obj| {
                matches!(
                    artifacts.objects.get(*obj),
                    ObjectData::TypeName(_)
                        | ObjectData::PkgName(_)
                        | ObjectData::Nil(_)
                        | ObjectData::Builtin(_)
                )
            });
            if !type_level {
                found = true;
                return false;
            }
        }
        true
    });
    found
}

/// Upstream declines the rewrite when spelling the type out is "too long":
/// more than three times the operand's own length, and at least 16 characters
/// (so a 3x blow-up of something very short is still worth doing).
///
/// Both arms need it. The `.Elem()` arm did not have it, which is why guff
/// reported `reflect.TypeOf(resp).Elem()` in beats' awss3 input where upstream
/// is silent: the operand is four characters and the element's type name is
/// eighteen.
fn too_long_to_spell(tstr: &str, operand: &Expr) -> bool {
    let old_len = (operand.end().0 - operand.pos().0).max(1) as usize;
    tstr.len() >= 16 && tstr.len() > 3 * old_len
}

fn check_reflecttypefor(
    pass: &Pass<'_>,
    call: &CallExpr,
    claimed: &HashSet<u32>,
    pending: &mut Vec<Diagnostic>,
) {
    if !code::is_call_to(pass, call, "reflect.TypeOf") || call.args.len() != 1 {
        return;
    }
    // Upstream is one loop over `reflect.TypeOf` calls, with `.Elem()` handled
    // as a branch inside it; this port is two functions over the same nodes, so
    // the `.Elem()` one claims its inner call and this one steps aside. The
    // walk is preorder, so the enclosing `.Elem()` call has already been seen.
    //
    // An earlier revision stepped aside for `TypeOf((*T)(nil))` instead, on the
    // theory that such an argument is "usually paired with `.Elem()`". When it
    // is not — `reflect.TypeOf((*Short)(nil))` standing alone — upstream reports
    // it as `TypeFor[*Short]`, and guff said nothing.
    if claimed.contains(&call.id) {
        return;
    }
    let pos = call.fun.pos().0 as u32;
    if !go_at_least(pass, pos, "go1.22") {
        return;
    }
    if code::is_nil(pass, &call.args[0]) {
        return;
    }
    if expr_has_effects(pass, &call.args[0]) {
        return;
    }
    if uses_non_type_symbol(pass, &call.args[0]) {
        return;
    }
    let Some(arg_ty) = type_of(pass, &call.args[0]) else {
        return;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    // TypeOf(x) where x has an interface type is a dynamic operation; don't
    // transform it to TypeFor (x/tools reflecttypefor). Also skip when the
    // static type is Invalid or an incomplete Named/Alias — under
    // `run_despite_errors`, TypesInfo can carry Invalid for otherwise
    // well-typed interface params (seen on prometheus `parser.Expr`), and
    // suggesting TypeFor would be a false positive.
    let typ = unalias_readonly(&artifacts.types, arg_ty);
    if is_interface(&artifacts.types, typ) {
        return;
    }
    let under = typ.underlying(&artifacts.types);
    match artifacts.types.get(under) {
        TypeData::Basic(b) if b.kind() == BasicKind::Invalid => return,
        TypeData::Named(_) | TypeData::Alias(_) => return,
        _ => {}
    }
    // x/tools v0.53 (go.dev/issue/82954): `TypeFor[T]` would spell a cgo
    // name that exists only in the cooked file.
    if has_cgo_type(&artifacts.types, &artifacts.objects, arg_ty) {
        return;
    }
    if is_complicated_type(pass, arg_ty) {
        return;
    }
    let Some(tstr) = format_type(pass, arg_ty) else {
        return;
    };
    if too_long_to_spell(&tstr, &call.args[0]) {
        return;
    }
    let Expr::SelectorExpr(sel) = call.fun.as_ref() else {
        return; // e.g. dot-import
    };
    let end = call.fun.end().0 as u32;
    pending.push(Diagnostic {
        pos,
        end,
        category: String::new(),
        message: "reflect.TypeOf call can be simplified using TypeFor".into(),
        suggested_fixes: vec![SuggestedFix {
            message: "Replace TypeOf by TypeFor".into(),
            text_edits: vec![
                TextEdit {
                    pos: sel.sel.pos().0 as u32,
                    end: sel.sel.end().0 as u32,
                    new_text: format!("TypeFor[{tstr}]"),
                    empty_non_nil: false,
                },
                TextEdit {
                    pos: (call.lparen.0 + 1) as u32,
                    end: call.rparen.0 as u32,
                    new_text: String::new(),
                    empty_non_nil: false,
                },
            ],
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

fn check_reflecttypefor_elem(
    pass: &Pass<'_>,
    call: &CallExpr,
    claimed: &mut HashSet<u32>,
    pending: &mut Vec<Diagnostic>,
) {
    // Match reflect.TypeOf(expr).Elem()
    let Expr::SelectorExpr(sel) = call.fun.as_ref() else {
        return;
    };
    if sel.sel.name != "Elem" || !call.args.is_empty() {
        return;
    }
    let Expr::CallExpr(typeof_call) = sel.x.as_ref() else {
        return;
    };
    if !code::is_call_to(pass, typeof_call, "reflect.TypeOf") || typeof_call.args.len() != 1 {
        return;
    }
    let Some(arg_ty) = type_of(pass, &typeof_call.args[0]) else {
        return;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    // Upstream takes this branch only when the operand's type itself has an
    // `Elem()` method — `t.(interface{ Elem() types.Type })` — which the
    // structural types do and *types.Named, *types.Alias and *types.TypeParam
    // do not. So `reflect.TypeOf(P(nil)).Elem()` with `type P *T` (or
    // `type P = *T`) is not this branch: it is the plain one, rewritten to
    // `reflect.TypeFor[P]().Elem()`. No unaliasing, no underlying.
    let elem = match artifacts.types.get(arg_ty) {
        TypeData::Pointer(p) => p.elem(),
        TypeData::Slice(s) => s.elem(),
        TypeData::Array(a) => a.elem(),
        TypeData::Chan(c) => c.elem(),
        TypeData::Map(m) => m.elem(),
        _ => return,
    };
    // Claimed whether or not this arm ends up reporting: upstream decides both
    // answers in one pass over the same call, so when the `.Elem()` branch
    // declines (an interface element, a type too long to spell) the plain arm
    // must not step in behind it.
    claimed.insert(typeof_call.id);
    let pos = typeof_call.fun.pos().0 as u32;
    if !go_at_least(pass, pos, "go1.22") {
        return;
    }
    if expr_has_effects(pass, &typeof_call.args[0]) {
        return;
    }
    if uses_non_type_symbol(pass, &typeof_call.args[0]) {
        return;
    }
    // The `.Elem()` branch checks the element type (upstream's `t` after the
    // Elem special case).
    if has_cgo_type(&artifacts.types, &artifacts.objects, elem) {
        return;
    }
    if is_complicated_type(pass, elem) {
        return;
    }
    let Some(tstr) = format_type(pass, elem) else {
        return;
    };
    if too_long_to_spell(&tstr, &typeof_call.args[0]) {
        return;
    }
    let Expr::SelectorExpr(typeof_sel) = typeof_call.fun.as_ref() else {
        return;
    };
    pending.push(Diagnostic {
        pos,
        // Upstream's range is `call.Fun` of the TypeOf call in both branches.
        end: typeof_call.fun.end().0 as u32,
        category: String::new(),
        message: "reflect.TypeOf call can be simplified using TypeFor".into(),
        suggested_fixes: vec![SuggestedFix {
            message: "Replace TypeOf by TypeFor".into(),
            text_edits: vec![
                TextEdit {
                    pos: typeof_sel.sel.pos().0 as u32,
                    end: typeof_sel.sel.end().0 as u32,
                    new_text: format!("TypeFor[{tstr}]"),
                    empty_non_nil: false,
                },
                TextEdit {
                    pos: (typeof_call.lparen.0 + 1) as u32,
                    end: typeof_call.rparen.0 as u32,
                    new_text: String::new(),
                    empty_non_nil: false,
                },
                // delete `.Elem()`
                TextEdit {
                    pos: typeof_call.end().0 as u32,
                    end: call.end().0 as u32,
                    new_text: String::new(),
                    empty_non_nil: false,
                },
            ],
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

fn test_kind_prefix(name: &str) -> Option<&'static str> {
    for prefix in ["Test", "Benchmark", "Fuzz"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            if rest.is_empty() {
                return Some(prefix);
            }
            let first = rest.chars().next()?;
            // `testKind`: only a lower-case letter makes it another name.
            if !first.is_lowercase() {
                return Some(prefix);
            }
        }
    }
    None
}

fn testing_param_name(fd: &FuncDecl) -> Option<&str> {
    test_kind_prefix(&fd.name.name)?;
    let params = fd.ty.params.as_ref()?;
    if params.list.len() != 1 {
        return None;
    }
    if fd.ty.results.as_ref().is_some_and(|r| !r.list.is_empty()) {
        return None;
    }
    let field = &params.list[0];
    if field.names.len() != 1 || field.names[0].name == "_" {
        return None;
    }
    let ty = field.ty.as_ref()?;
    let Expr::StarExpr(star) = ty else {
        return None;
    };
    let Expr::SelectorExpr(sel) = star.x.as_ref() else {
        return None;
    };
    let Expr::Ident(pkg) = sel.x.as_ref() else {
        return None;
    };
    if pkg.name != "testing" {
        return None;
    }
    let want = match test_kind_prefix(&fd.name.name)? {
        "Test" => "T",
        "Benchmark" => "B",
        "Fuzz" => "F",
        _ => return None,
    };
    if sel.sel.name != want {
        return None;
    }
    Some(field.names[0].name.as_str())
}

fn count_ident_uses(pass: &Pass<'_>, body: &BlockStmt, obj: ObjectId) -> usize {
    let mut n = 0;
    walk::inspect(NodeRef::BlockStmt(body), |node| {
        let Some(node) = node else {
            return true;
        };
        if let NodeRef::Ident(id) = node {
            if ident_obj(pass, id) == Some(obj) {
                n += 1;
            }
        }
        true
    });
    n
}

/// The `testing.{T,B,F}` parameter that governs a statement list, as upstream's
/// `testingContext` computes it from the *enclosing function* of the call.
struct TestFn<'a> {
    name: &'a str,
    obj: ObjectId,
    body: &'a BlockStmt,
}

/// x/tools `testingcontext.go`: walk out to the nearest enclosing function and
/// ask whether it is a test.
///
/// A `*ast.FuncLit` only counts when it is the **second argument of a call to
/// `testing.{T,B}.Run`**. vitess writes its subtests as
///
/// ```go
/// synctest.Test(t, func(t *testing.T) { ctx, cancel := … })
/// ```
///
/// which has the same shape — a literal taking a `*testing.T`, at argument
/// index 1 — and upstream still declines, because the callee is not `Run`.
/// guff accepted any literal with a `testing` parameter and reported five
/// findings vitess does not have; `f.Fuzz(func(t *testing.T, s string))` is the
/// same mistake at argument index 0.
fn enclosing_test_fn<'a>(pass: &Pass<'_>, stack: &[NodeRef<'a>]) -> Option<TestFn<'a>> {
    for i in (0..stack.len()).rev() {
        match stack[i] {
            NodeRef::FuncLit(fl) => {
                let NodeRef::CallExpr(call) = *stack.get(i.checked_sub(1)?)? else {
                    return None;
                };
                if call.args.len() < 2 {
                    return None;
                }
                let Expr::FuncLit(arg1) = &call.args[1] else {
                    return None;
                };
                if arg1.id != fl.id {
                    return None;
                }
                let Expr::SelectorExpr(sel) = call.fun.as_ref() else {
                    return None;
                };
                if sel.sel.name != "Run"
                    || !(code::is_of_pointer_to_type_with_name(pass, &sel.x, "testing.T")
                        || code::is_of_pointer_to_type_with_name(pass, &sel.x, "testing.B"))
                {
                    return None;
                }
                let field = fl.ty.params.as_ref()?.list.first()?;
                if field.names.len() != 1 || field.names[0].name == "_" {
                    return None;
                }
                return Some(TestFn {
                    name: field.names[0].name.as_str(),
                    obj: ident_obj(pass, &field.names[0])?,
                    body: &fl.body,
                });
            }
            NodeRef::FuncDecl(fd) => {
                let name = testing_param_name(fd)?;
                let field = fd.ty.params.as_ref()?.list.first()?;
                return Some(TestFn {
                    name,
                    obj: ident_obj(pass, &field.names[0])?,
                    body: fd.body.as_ref()?,
                });
            }
            _ => {}
        }
    }
    None
}

/// `lhs[0].Parent().LookupParent(testObj.Name(), lhs[0].Pos()) == testObj` —
/// the fix writes `t.Context()`, so `t` has to still mean the test at that
/// point. Without this a plain
///
/// ```go
/// func TestX(t *testing.T) { { t := 1; _ = t; ctx, cancel := … } }
/// ```
///
/// would be rewritten to call `Context` on an `int`.
fn test_param_in_scope(pass: &Pass<'_>, file: &File, tf: &TestFn<'_>, pos: u32) -> bool {
    let Some(info) = pass.types_info() else {
        return false;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(file_scope) = info.scopes.get(&file.id).copied() else {
        return false;
    };
    let Some(scope) = guff_types::scope::innermost(&artifacts.scopes, file_scope, pos) else {
        return false;
    };
    guff_types::scope::lookup_parent(&artifacts.scopes, &artifacts.objects, scope, tf.name, pos)
        .is_some_and(|(_, obj)| obj == tf.obj)
}

fn check_testingcontext_list(
    pass: &Pass<'_>,
    file: &File,
    list: &[Stmt],
    tf: &TestFn<'_>,
    pending: &mut Vec<Diagnostic>,
) {
    for i in 0..list.len().saturating_sub(1) {
        let Stmt::AssignStmt(assign) = &list[i] else {
            continue;
        };
        let Stmt::DeferStmt(defr) = &list[i + 1] else {
            continue;
        };
        if assign.tok != Some(Token::DEFINE) || assign.lhs.len() != 2 || assign.rhs.len() != 1 {
            continue;
        }
        let Expr::CallExpr(with_cancel) = &assign.rhs[0] else {
            continue;
        };
        if !code::is_call_to(pass, with_cancel, "context.WithCancel") || with_cancel.args.len() != 1
        {
            continue;
        }
        let Expr::CallExpr(bg) = &with_cancel.args[0] else {
            continue;
        };
        if !code::is_call_to_any(pass, bg, &["context.Background", "context.TODO"]) {
            continue;
        }
        let pos = with_cancel.fun.pos().0 as u32;
        if !go_at_least(pass, pos, "go1.24") {
            continue;
        }
        // `obj, ok := info.Defs[id]; if !ok { continue calls }` for *both*
        // names: `_, cancel := context.WithCancel(…)` declares no context to
        // rename, and upstream skips it rather than writing `_ := t.Context()`.
        let Expr::Ident(ctx_id) = &assign.lhs[0] else {
            continue;
        };
        let Expr::Ident(cancel_id) = &assign.lhs[1] else {
            continue;
        };
        if ctx_id.name == "_" || cancel_id.name == "_" {
            continue;
        }
        // Both names are declared here, not redeclared (`info.Defs[id]`):
        // `ctx := …; ctx, cancel := context.WithCancel(…)` reuses `ctx`.
        let declared = |id: &Ident| {
            pass.types_info()
                .is_some_and(|info| matches!(info.defs.get(&id.id), Some(Some(_))))
        };
        if !declared(ctx_id) || !declared(cancel_id) {
            continue;
        }
        let Some(cancel_obj) = ident_obj(pass, cancel_id) else {
            continue;
        };
        // defer cancel() — sole use of cancel (assignment lhs + this call = 2).
        let Expr::Ident(defer_fun) = defr.call.fun.as_ref() else {
            continue;
        };
        if ident_obj(pass, defer_fun) != Some(cancel_obj) || !defr.call.args.is_empty() {
            continue;
        }
        if count_ident_uses(pass, tf.body, cancel_obj) != 2 {
            continue;
        }
        if !test_param_in_scope(pass, file, tf, ctx_id.pos().0 as u32) {
            continue;
        }
        // x/tools v0.50: a `defer` earlier in the test function itself (not in
        // a func literal inside it) would now run in a different order.
        if defer_before_in_func(tf.body, defr.defer_.0) {
            continue;
        }
        let test_name = tf.name;
        let ctx_name = ctx_id.name.as_str();
        pending.push(Diagnostic {
            pos,
            end: with_cancel.fun.end().0 as u32,
            category: String::new(),
            message: format!("context.WithCancel can be modernized using {test_name}.Context"),
            suggested_fixes: vec![SuggestedFix {
                message: format!("Replace context.WithCancel with {test_name}.Context"),
                // Two edits, so a comment between the two statements stays:
                // the assignment is rewritten and the defer deleted with its
                // line (`refactor.DeleteStmt`).
                text_edits: {
                    let mut edits = vec![TextEdit {
                        pos: assign.lhs[0].pos().0 as u32,
                        end: with_cancel.end().0 as u32,
                        new_text: format!("{ctx_name} := {test_name}.Context()"),
                        empty_non_nil: false,
                    }];
                    edits.extend(refactor::delete_stmt(
                        pass,
                        file,
                        defr.defer_.0 as u32,
                        defr.call.end().0 as u32,
                    ));
                    edits
                },
            }],
            related: Vec::new(),
            url: String::new(),
            severity: String::new(),
            ..Diagnostic::default()
        });
    }
}

/// Whether a `defer` before `before` sits directly in `body`'s function —
/// anywhere in it, but not inside a func literal.
fn defer_before_in_func(body: &BlockStmt, before: i64) -> bool {
    let mut found = false;
    // `preorder_prune`: skip a func literal's body, keep walking its siblings.
    walk::preorder_prune(NodeRef::BlockStmt(body), |n| match n {
        _ if found => false,
        NodeRef::FuncLit(_) => false,
        NodeRef::DeferStmt(d) if d.defer_.0 < before => {
            found = true;
            false
        }
        _ => true,
    });
    found
}

/// Upstream keys off the *call*, not off the function body, so the pair can sit
/// in any statement list — a bare block, a `for` body, a `case` clause. guff
/// only scanned function and literal bodies and missed all three.
fn check_testingcontext(pass: &Pass<'_>, file: &File, pending: &mut Vec<Diagnostic>) {
    // Upstream starts from `index.Calls(index.Object("context", "WithCancel"))`,
    // and every report here needs such a call (`check_testingcontext_list`),
    // which only a file importing "context" can name.
    if !file_imports_any(file, &["context"]) {
        return;
    }
    let mut stack: Vec<NodeRef<'_>> = Vec::new();
    walk::preorder_stack(NodeRef::File(file), &mut stack, |n, stack| {
        let list: &[Stmt] = match n {
            NodeRef::BlockStmt(b) => b.list.as_slice(),
            NodeRef::CaseClause(c) => c.body.as_slice(),
            NodeRef::CommClause(c) => c.body.as_slice(),
            _ => return true,
        };
        if list.len() >= 2 {
            if let Some(tf) = enclosing_test_fn(pass, stack) {
                check_testingcontext_list(pass, file, list, &tf, pending);
            }
        }
        true
    });
}

/// Port of modernize `bloop`: `for … b.N …` → `for b.Loop()` (Go 1.24+).
///
/// Only modernizes the sole `b.N` loop directly in a `Benchmark*` function
/// (not inside a FuncLit). Preceding `b.{Start,Stop,Reset}Timer` calls in the
/// same function (outside FuncLits) are deleted in the SuggestedFix.
fn check_bloop(pass: &Pass<'_>, file: &File, pending: &mut Vec<Diagnostic>) {
    for decl in &file.decls {
        let Decl::FuncDecl(fd) = decl else {
            continue;
        };
        if !is_benchmark_func(fd) {
            continue;
        }
        let Some(body) = fd.body.as_ref() else {
            continue;
        };
        if count_benchmark_n_refs(pass, body) != 1 {
            continue;
        }
        walk::inspect(NodeRef::BlockStmt(body), |n| {
            let Some(n) = n else {
                return true;
            };
            match n {
                NodeRef::FuncLit(_) => false, // don't descend: b.Loop must be in Benchmark goroutine
                NodeRef::ForStmt(for_stmt) => {
                    check_bloop_for(pass, file, body, for_stmt, pending);
                    true
                }
                NodeRef::RangeStmt(range_stmt) => {
                    check_bloop_range(pass, file, body, range_stmt, pending);
                    true
                }
                _ => true,
            }
        });
    }
}

fn is_benchmark_func(fd: &FuncDecl) -> bool {
    fd.recv.is_none()
        && test_kind_prefix(&fd.name.name) == Some("Benchmark")
        && fd.ty.params.as_ref().is_some_and(|p| p.list.len() == 1)
}

fn is_testing_b(pass: &Pass<'_>, expr: &Expr) -> bool {
    type_of(pass, expr).is_some_and(|typ| is_named_pkg_type(pass, typ, "testing", "B"))
}

fn benchmark_n_recv<'a>(pass: &Pass<'_>, expr: &'a Expr) -> Option<&'a Expr> {
    let Expr::SelectorExpr(sel) = expr else {
        return None;
    };
    if sel.sel.name != "N" || !is_testing_b(pass, &sel.x) {
        return None;
    }
    Some(&sel.x)
}

fn count_benchmark_n_refs(pass: &Pass<'_>, body: &BlockStmt) -> usize {
    let mut n = 0;
    walk::inspect(NodeRef::BlockStmt(body), |node| {
        let Some(node) = node else {
            return true;
        };
        if let NodeRef::SelectorExpr(sel) = node {
            if sel.sel.name == "N" && is_testing_b(pass, &sel.x) {
                n += 1;
            }
        }
        true
    });
    n
}

fn is_testing_b_timer_call(pass: &Pass<'_>, call: &CallExpr, b: &Expr) -> bool {
    let Expr::SelectorExpr(sel) = unparen_expr(&call.fun) else {
        return false;
    };
    if !matches!(
        sel.sel.name.as_str(),
        "StartTimer" | "StopTimer" | "ResetTimer"
    ) {
        return false;
    }
    is_testing_b(pass, &sel.x) && code::equal_syntax(&sel.x, b)
}

/// Deletes the timer calls on `b` before the loop, each with its line.
fn bloop_timer_edits(
    pass: &Pass<'_>,
    file: &File,
    body: &BlockStmt,
    b: &Expr,
    before: u32,
) -> Vec<TextEdit> {
    let mut edits = Vec::new();
    walk::inspect(NodeRef::BlockStmt(body), |node| {
        let Some(node) = node else {
            return true;
        };
        match node {
            NodeRef::FuncLit(_) => false,
            NodeRef::ExprStmt(es) => {
                if let Expr::CallExpr(call) = &es.x {
                    let pos = es.x.pos().0 as u32;
                    if pos < before && is_testing_b_timer_call(pass, call, b) {
                        let end = es.x.end().0 as u32;
                        edits.extend(refactor::delete_stmt(pass, file, pos, end));
                    }
                }
                true
            }
            _ => true,
        }
    });
    edits
}

fn increment_loop_index(pass: &Pass<'_>, for_stmt: &ForStmt) -> Option<ObjectId> {
    let Stmt::AssignStmt(init) = for_stmt.init.as_deref()? else {
        return None;
    };
    if init.tok != Some(Token::DEFINE) || init.lhs.len() != 1 || init.rhs.len() != 1 {
        return None;
    }
    if !code::is_integer_constant(pass, &init.rhs[0], 0) {
        return None;
    }
    let Expr::Ident(lhs) = &init.lhs[0] else {
        return None;
    };
    let post = for_stmt.post.as_deref()?;
    if !is_simple_inc(post, lhs.name.as_str()) {
        return None;
    }
    ident_obj(pass, lhs)
}

fn check_bloop_for(
    pass: &Pass<'_>,
    file: &File,
    fn_body: &BlockStmt,
    for_stmt: &ForStmt,
    pending: &mut Vec<Diagnostic>,
) {
    let pos = for_stmt.for_.0 as u32;
    if !go_at_least(pass, pos, "go1.24") {
        return;
    }
    let Some(cond) = for_stmt.cond.as_ref() else {
        return;
    };
    let Expr::BinaryExpr(cmp) = cond else {
        return;
    };
    if cmp.op != Token::LSS {
        return;
    }
    let Some(b_recv) = benchmark_n_recv(pass, &cmp.y) else {
        return;
    };
    let Some(b_text) = expr_text_src(pass, b_recv) else {
        return;
    };

    let cond_pos = cond.pos().0 as u32;
    let cond_end = cond.end().0 as u32;
    let mut del_pos = cond_pos;
    let mut del_end = cond_end;

    // Eliminate `i := 0; …; i++` when `i` is unused in the body.
    if let Some(idx) = increment_loop_index(pass, for_stmt) {
        if count_ident_uses(pass, &for_stmt.body, idx) == 0 {
            if let (Some(init), Some(post)) = (for_stmt.init.as_ref(), for_stmt.post.as_ref()) {
                del_pos = init.pos().0 as u32;
                del_end = post.end().0 as u32;
            }
        }
    }

    let mut edits = bloop_timer_edits(pass, file, fn_body, b_recv, del_pos);
    edits.push(TextEdit {
        pos: del_pos,
        end: del_end,
        new_text: format!("{b_text}.Loop()"),
        empty_non_nil: false,
    });

    pending.push(Diagnostic {
        pos: cond_pos,
        end: cond_end,
        category: String::new(),
        message: "b.N can be modernized using b.Loop()".into(),
        suggested_fixes: vec![SuggestedFix {
            message: "Replace b.N with b.Loop()".into(),
            text_edits: edits,
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

fn check_bloop_range(
    pass: &Pass<'_>,
    file: &File,
    fn_body: &BlockStmt,
    range_stmt: &RangeStmt,
    pending: &mut Vec<Diagnostic>,
) {
    // DEFERRED: `for i := range b.N` (keyed form).
    if range_stmt.key.is_some() || range_stmt.value.is_some() {
        return;
    }
    let pos = range_stmt.for_.0 as u32;
    if !go_at_least(pass, pos, "go1.24") {
        return;
    }
    let Some(b_recv) = benchmark_n_recv(pass, &range_stmt.x) else {
        return;
    };
    let Some(b_text) = expr_text_src(pass, b_recv) else {
        return;
    };

    let del_pos = range_stmt.range_.0 as u32;
    let del_end = range_stmt.x.end().0 as u32;
    let mut edits = bloop_timer_edits(pass, file, fn_body, b_recv, del_pos);
    edits.push(TextEdit {
        pos: del_pos,
        end: del_end,
        new_text: format!("{b_text}.Loop()"),
        empty_non_nil: false,
    });

    pending.push(Diagnostic {
        pos: del_pos,
        end: del_end,
        category: String::new(),
        message: "b.N can be modernized using b.Loop()".into(),
        suggested_fixes: vec![SuggestedFix {
            message: "Replace b.N with b.Loop()".into(),
            text_edits: edits,
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

fn is_basic_kind(pass: &Pass<'_>, typ: TypeId, kind: BasicKind) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let typ = unalias_readonly(&artifacts.types, typ);
    matches!(artifacts.types.get(typ), TypeData::Basic(b) if b.kind() == kind)
}

fn as_type_conversion<'a>(pass: &Pass<'_>, expr: &'a Expr) -> Option<(TypeId, &'a Expr)> {
    let expr = match expr {
        Expr::ParenExpr(p) => p.x.as_ref(),
        other => other,
    };
    let Expr::CallExpr(call) = expr else {
        return None;
    };
    if call.args.len() != 1 {
        return None;
    }
    let info = pass.types_info()?;
    let tav = info.types.get(&call.fun.id())?;
    if tav.mode != OperandMode::TypeExpr {
        return None;
    }
    Some((tav.typ, &call.args[0]))
}

/// `unsafe.Pointer(uintptr(ptr) + offset)` → `unsafe.Add(ptr, offset)` (Go 1.17+).
///
/// x/tools v0.53 `unsafefuncs`. Upstream starts from the sum and asks the
/// cursor for its parent; here the walk reaches the conversion first.
/// A parenthesised conversion operand (`(uintptr(p)) + 8`) makes upstream's
/// `isConversion` call `ChildAt` on the ParenExpr and panic — an analysis
/// error, not a diagnostic — so guff's answer there has nothing to match.
fn check_unsafefuncs(
    pass: &Pass<'_>,
    file: &File,
    call: &CallExpr,
    pending: &mut Vec<Diagnostic>,
) {
    if call.args.len() != 1 {
        return;
    }
    let Some(info) = pass.types_info() else {
        return;
    };
    let Some(tav) = info.types.get(&call.fun.id()) else {
        return;
    };
    if tav.mode != OperandMode::TypeExpr {
        return;
    }
    if !is_basic_kind(pass, tav.typ, BasicKind::UnsafePointer) {
        return;
    }
    let Expr::BinaryExpr(sum) = &call.args[0] else {
        return;
    };
    if sum.op != Token::ADD {
        return;
    }
    // `typesinternal.Imports(pass.Pkg, "unsafe")`: a package that reaches
    // unsafe.Pointer only through another package's alias is skipped.
    if !pass.pkg().imports.contains_key("unsafe")
        && !pass.files().iter().any(|f| file_imports_any(f, &["unsafe"]))
    {
        return;
    }
    let Some(x_ty) = type_of(pass, &sum.x) else {
        return;
    };
    if !is_basic_kind(pass, x_ty, BasicKind::Uintptr) {
        return;
    }
    let Some((_, ptr_expr)) = as_type_conversion(pass, &sum.x) else {
        return;
    };
    let Some(ptr_ty) = type_of(pass, ptr_expr) else {
        return;
    };
    if !is_basic_kind(pass, ptr_ty, BasicKind::UnsafePointer) {
        return;
    }
    // A constant operand of unsafe.Add must be representable as an int,
    // which is only 32 bits on some platforms.
    if let Some(v) = info.types.get(&sum.y.id()).and_then(|t| t.val.as_ref()) {
        if guff_constant::compare(
            v.clone(),
            Token::GTR,
            guff_constant::make_int64(i64::from(i32::MAX)),
        ) {
            return;
        }
    }
    let pos = call.pos().0 as u32;
    if !go_at_least(pass, pos, "go1.17") {
        return;
    }
    let sum_pos = sum.x.pos().0 as u32;
    let sum_end = sum.y.end().0 as u32;
    let Some((unsafedot, import_edits)) =
        // `sum.Pos()`: a BinaryExpr starts at its left operand.
        refactor::add_import(pass, file, "unsafe", "unsafe", "Add", sum_pos)
    else {
        return;
    };
    let mut edits = Vec::new();
    // unsafe.Pointer(x + y)
    // ---------------     -
    let parent_uses_prec = unsafefuncs_parent_uses_prec(file, call);
    edits.extend(unsafefuncs_delete_conv(call, parent_uses_prec));
    // uintptr   (ptr) + offset
    // -----------   ----      -
    // unsafe.Add(ptr,   offset)
    edits.push(TextEdit {
        pos: sum_pos,
        end: ptr_expr.pos().0 as u32,
        new_text: format!("{unsafedot}Add("),
        empty_non_nil: false,
    });
    edits.push(TextEdit {
        pos: ptr_expr.end().0 as u32,
        end: sum.y.pos().0 as u32,
        new_text: ", ".into(),
        empty_non_nil: false,
    });
    edits.push(TextEdit {
        pos: sum_end,
        end: sum_end,
        new_text: ")".into(),
        empty_non_nil: false,
    });
    // Variant: the offset was converted from another integer type. Discard
    // the conversion, as Add is generic over integers — a type parameter
    // counts if its type set is all integers.
    if let Some((_, inner)) = as_type_conversion(pass, &sum.y) {
        if let Expr::CallExpr(conv_y) = sum.y.as_ref() {
            if unsafefuncs_type_set_all_integer(pass, inner) {
                // The parent of the offset is the sum: a binary expression.
                edits.extend(unsafefuncs_delete_conv(conv_y, true));
            }
        }
    }
    pending.push(Diagnostic {
        pos: sum_pos,
        end: sum_end,
        category: String::new(),
        message: "pointer + integer can be simplified using unsafe.Add".into(),
        suggested_fixes: vec![SuggestedFix {
            message: "Simplify pointer addition using unsafe.Add".into(),
            text_edits: with_imports(&import_edits, edits),
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

/// `typeparams.TypeSetOf(info.TypeOf(n))` is non-empty and every term's
/// underlying type is an integer (x/tools v0.53 unsafefuncs).
fn unsafefuncs_type_set_all_integer(pass: &Pass<'_>, n: &Expr) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(t) = type_of(pass, n) else {
        return false;
    };
    // `!types.IsInterface(t)`: the type set is `{t}` — no need to clone the
    // arena that `typeparams_type_set_of` borrows mutably.
    let ta = &artifacts.types;
    let mut u = unalias_readonly(ta, t);
    if matches!(ta.get(u), TypeData::Named(_)) {
        u = u.underlying(ta);
    }
    if !matches!(
        ta.get(u),
        TypeData::TypeParam(_) | TypeData::Interface(_) | TypeData::Union(_)
    ) {
        return is_integer(ta, u.underlying(ta));
    }
    let mut types = artifacts.types.clone();
    let Some(terms) = guff_types::typeset::typeparams_type_set_of(
        &mut types,
        &artifacts.objects,
        &artifacts.packages,
        t,
    ) else {
        return false; // unrestricted: `TypeSet.Len() == 0`
    };
    !terms.is_empty()
        && terms.iter().all(|&(_, ty)| {
            let under = ty.underlying(&types);
            is_integer(&types, under)
        })
}

/// `usesPrec(cur.Parent().Node())` for the `unsafe.Pointer(…)` conversion:
/// whether it sits directly under a binary or unary expression.
fn unsafefuncs_parent_uses_prec(file: &File, call: &CallExpr) -> bool {
    let target: *const CallExpr = call;
    let mut found = false;
    let mut stack = Vec::new();
    walk::preorder_stack(NodeRef::File(file), &mut stack, |n, stack| {
        if found {
            return false;
        }
        if let NodeRef::CallExpr(c) = n {
            if std::ptr::eq(c, target) {
                found = matches!(
                    stack.last(),
                    Some(NodeRef::BinaryExpr(_) | NodeRef::UnaryExpr(_))
                );
                return false;
            }
        }
        true
    });
    found
}

/// `deleteConv`: edits for changing `T(x)` to `x`, respecting precedence.
/// Under a binary or unary parent, `T(x+y)` keeps its parentheses.
fn unsafefuncs_delete_conv(conv: &CallExpr, parent_uses_prec: bool) -> Vec<TextEdit> {
    let arg = &conv.args[0];
    let arg_uses_prec = matches!(arg, Expr::BinaryExpr(_) | Expr::UnaryExpr(_));
    if parent_uses_prec && arg_uses_prec {
        return vec![TextEdit {
            pos: conv.fun.pos().0 as u32,
            end: conv.fun.end().0 as u32,
            new_text: String::new(),
            empty_non_nil: false,
        }];
    }
    vec![
        TextEdit {
            pos: conv.pos().0 as u32,
            end: arg.pos().0 as u32,
            new_text: String::new(),
            empty_non_nil: false,
        },
        TextEdit {
            pos: arg.end().0 as u32,
            end: conv.end().0 as u32,
            new_text: String::new(),
            empty_non_nil: false,
        },
    ]
}

fn is_import_comment(text: &str) -> bool {
    let text = text.trim();
    text.starts_with("import \"") && text.ends_with('"')
}

/// Can a comment start on the package line after the package name?
///
/// Only such a comment is reported, and it begins with `/` somewhere between
/// the end of the name and the end of that line. When that stretch of the
/// source has no `/` at all, the re-parse below can only come back empty, so
/// it is skipped — nearly every file, and it was a full parse with comments
/// per file (V9-22). Answers `true` (re-parse) whenever the source does not
/// line up with the loaded file, so the shortcut can never drop a finding.
fn package_line_may_hold_comment(ft: &guff::position::File, file: &File, src: &[u8]) -> bool {
    if ft.size() != src.len() as i64 {
        return true;
    }
    let off = ft.offset(file.name.end());
    let Some(rest) = usize::try_from(off).ok().and_then(|o| src.get(o..)) else {
        return true;
    };
    let line = match memchr::memchr(b'\n', rest) {
        Some(nl) => &rest[..nl],
        None => rest,
    };
    memchr::memchr(b'/', line).is_some()
}

/// Obsolete `package p // import "path"` comments (ignored in module mode).
///
/// Package-line trailing comments are dropped unless `PARSE_COMMENTS` is set,
/// so we re-parse like gocritic's comment checkers.
fn check_importcomment(
    pass: &Pass<'_>,
    file_idx: usize,
    file: &File,
    pending: &mut Vec<Diagnostic>,
) {
    // DEFERRED: skip when Package.module is None (GOPATH mode), matching upstream.
    let pkg = pass.pkg();
    let Some(path) = pkg.compiled_go_files.get(file_idx) else {
        return;
    };
    // Retained source when the typechecker kept it, the file otherwise (as
    // `package_uses_kubebuilder` does).
    let owned;
    let src: &[u8] = match pkg.source_bytes(file_idx) {
        Some(bytes) => bytes,
        None => match fs::read(path) {
            Ok(bytes) => {
                owned = bytes;
                &owned
            }
            Err(_) => return,
        },
    };
    let Some(ft) = pass.fset().file(file.pos()) else {
        return;
    };
    if !package_line_may_hold_comment(&ft, file, src) {
        return;
    }
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return;
    };
    let re_fset = FileSet::new();
    let Ok(parsed) = parse_file(&re_fset, name, src, PARSE_COMMENTS) else {
        return;
    };
    let pkg_end = parsed.name.end();
    let pkg_line = re_fset.position(pkg_end).line;
    for group in &parsed.comments {
        if group.list.len() != 1 {
            continue;
        }
        let c = &group.list[0];
        if c.pos().0 < pkg_end.0 {
            continue;
        }
        let comment_line = re_fset.position(c.pos()).line;
        if comment_line > pkg_line {
            break;
        }
        if comment_line != pkg_line {
            continue;
        }
        let text = CommentGroup {
            list: group.list.clone(),
        }
        .text();
        if !is_import_comment(&text) {
            continue;
        }
        // Map by byte offset: both parses read the same bytes. The adjusted
        // line of a `//line` file is not a physical line of the pass file.
        let Some(mapped) =
            guff_analysis::code::remap_reparsed_pos(pass.fset(), file.pos(), &re_fset, c.pos())
        else {
            continue;
        };
        let mapped_start = mapped.0 as u32;
        let mapped_end = mapped_start + (c.end().0 - c.pos().0) as u32;
        pending.push(Diagnostic {
            pos: mapped_start,
            end: mapped_end,
            category: String::new(),
            message: "canonical import path comment is ignored in module mode".into(),
            suggested_fixes: vec![SuggestedFix {
                message: "Remove obsolete import path comment".into(),
                text_edits: vec![TextEdit {
                    pos: file.name.end().0 as u32,
                    end: mapped_end,
                    new_text: String::new(),
                    empty_non_nil: false,
                }],
            }],
            related: Vec::new(),
            url: String::new(),
            severity: String::new(),
            ..Diagnostic::default()
        });
    }
}

// ---------------------------------------------------------------------------
// stringscut — x/tools v0.44 `modernize/stringscut.go`
// ---------------------------------------------------------------------------

/// A use of a variable, with the ancestors a `Cursor` would give it: `stack`
/// runs from the file down to the ident's parent.
struct CutUse<'a> {
    ident: &'a Ident,
    stack: Vec<NodeRef<'a>>,
}

impl CutUse<'_> {
    fn parent(&self) -> Option<NodeRef<'_>> {
        self.stack.last().copied()
    }
    fn grandparent(&self) -> Option<NodeRef<'_>> {
        self.stack.len().checked_sub(2).map(|i| self.stack[i])
    }
}

fn is_node(n: NodeRef<'_>, e: &Expr) -> bool {
    n.erased_ptr() == expr_ref(e).erased_ptr()
}

/// `sameObject`: both are identifiers that resolve (as uses) to one object.
fn cut_same_object(info: &guff_types::Info, a: &Expr, b: &Expr) -> bool {
    match (a, b) {
        (Expr::Ident(x), Expr::Ident(y)) => match (info.uses.get(&x.id), info.uses.get(&y.id)) {
            (Some(p), Some(q)) => p == q,
            _ => false,
        },
        _ => false,
    }
}

/// `types.Identical(t, []byte)`: an unnamed slice of `byte`/`uint8`.
fn is_byte_slice_type(arena: &guff_types::arena::TypeArena, t: TypeId) -> bool {
    match arena.get(t) {
        TypeData::Slice(s) => matches!(
            arena.get(s.elem()),
            TypeData::Basic(b) if b.kind() == guff_types::basic::BasicKind::Uint8
        ),
        _ => false,
    }
}

/// `constSubstrLen`: the constant length of `substr` (seen through a
/// `[]byte(…)` conversion), 1 for a byte constant, or -1.
fn cut_const_substr_len(pass: &Pass<'_>, info: &guff_types::Info, arena: &guff_types::arena::TypeArena, substr: &Expr) -> i64 {
    let mut substr = substr;
    if let Expr::CallExpr(call) = substr {
        if let Some(tv) = info.types.get(&call.fun.id()) {
            if tv.mode == OperandMode::TypeExpr && is_byte_slice_type(arena, tv.typ) {
                if let Some(arg) = call.args.first() {
                    substr = arg;
                }
            }
        }
    }
    let Some(val) = info.types.get(&substr.id()).and_then(|tv| tv.val.as_ref()) else {
        return -1;
    };
    match val.kind() {
        guff_constant::Kind::String => code::expr_to_bytes(pass, substr).map_or(-1, |b| b.len() as i64),
        guff_constant::Kind::Int => 1,
        _ => -1,
    }
}

/// `flip`: the comparison with its operands swapped.
fn cut_flip(op: Token) -> Token {
    match op {
        Token::GEQ => Token::LEQ,
        Token::GTR => Token::LSS,
        Token::LEQ => Token::GEQ,
        Token::LSS => Token::GTR,
        other => other,
    }
}

/// `checkIdxComparison`: -1 when `check` means `i < 0`, +1 when it means
/// `i >= 0`, 0 otherwise. Only the exact forms: `i > 0` says more than
/// "found" and is left alone (golang/go#76687).
fn cut_check_idx_comparison(pass: &Pass<'_>, info: &guff_types::Info, check: &BinaryExpr, i_obj: ObjectId) -> i32 {
    let is_i = |e: &Expr| matches!(e, Expr::Ident(id) if info.uses.get(&id.id) == Some(&i_obj));
    if !is_i(&check.x) && !is_i(&check.y) {
        return 0;
    }
    // The constant, if any, on the right.
    let (mut op, mut y) = (check.op, &*check.y);
    if info.types.get(&check.x.id()).is_some_and(|tv| tv.val.is_some()) {
        op = cut_flip(op);
        y = &check.x;
    }
    let y_is = |k: i64| code::is_integer_constant(pass, y, k);
    if (op == Token::LSS && y_is(0)) || (op == Token::EQL && y_is(-1)) || (op == Token::LEQ && y_is(-1)) {
        return -1;
    }
    if (op == Token::GEQ && y_is(0)) || (op == Token::NEQ && y_is(-1)) || (op == Token::GTR && y_is(-1)) {
        return 1;
    }
    0
}

fn cut_cond_checks_idx(pass: &Pass<'_>, info: &guff_types::Info, cond: &Expr, i_obj: ObjectId) -> i32 {
    match cond {
        Expr::BinaryExpr(b) => cut_check_idx_comparison(pass, info, b, i_obj),
        _ => 0,
    }
}

/// `bodyTerminates`: the block ends in `return` or any branch statement.
fn cut_body_terminates(block: &BlockStmt) -> bool {
    matches!(block.list.last(), Some(Stmt::ReturnStmt(_) | Stmt::BranchStmt(_)))
}

/// `isSliceIndexGuarded`: is this use of `i` dominated by a check that it is
/// non-negative — inside the body of `if i >= 0`, the else of `if i < 0`, or
/// after an `if i < 0 { return }` in the same block? The innermost deciding
/// ancestor answers; a function boundary answers no.
fn cut_slice_index_guarded(pass: &Pass<'_>, info: &guff_types::Info, u: &CutUse<'_>, i_obj: ObjectId) -> bool {
    // `Enclosing()` starts at the use itself.
    let mut chain: Vec<NodeRef<'_>> = u.stack.clone();
    chain.push(NodeRef::Ident(u.ident));
    for k in (1..chain.len()).rev() {
        let (anc, parent) = (chain[k], chain[k - 1]);
        match parent {
            NodeRef::IfStmt(ifs) => {
                let in_body = anc.erased_ptr() == NodeRef::BlockStmt(&ifs.body).erased_ptr();
                let in_else = ifs.else_.as_deref().is_some_and(|e| anc.erased_ptr() == stmt_ref(e).erased_ptr());
                if in_body || in_else {
                    let mut check = cut_cond_checks_idx(pass, info, &ifs.cond, i_obj);
                    if in_else {
                        check = -check;
                    }
                    if check > 0 {
                        return true;
                    }
                    if check < 0 {
                        return false;
                    }
                }
            }
            NodeRef::BlockStmt(blk) => {
                if let Some(j) = blk.list.iter().position(|s| stmt_ref(s).erased_ptr() == anc.erased_ptr()) {
                    for sib in blk.list[..j].iter().rev() {
                        if let Stmt::IfStmt(ifs) = sib {
                            if cut_cond_checks_idx(pass, info, &ifs.cond, i_obj) < 0 && cut_body_terminates(&ifs.body) {
                                return true;
                            }
                        }
                    }
                }
            }
            NodeRef::FuncDecl(fd) => {
                if fd.body.as_ref().is_some_and(|b| anc.erased_ptr() == NodeRef::BlockStmt(b).erased_ptr()) {
                    return false;
                }
            }
            NodeRef::FuncLit(fl) => {
                if anc.erased_ptr() == NodeRef::BlockStmt(&fl.body).erased_ptr() {
                    return false;
                }
            }
            _ => {}
        }
    }
    false
}

/// `isAfterSlice`, entered from the `i` ident's edge in its parent binary
/// expression (`from_x`: `i` is its left operand). Like upstream it reads the
/// slice's `Low` whatever the ident's parent is, and it does not check the
/// operator of `i + k` — only that `k` is `len(substr)`.
fn cut_is_after_slice(pass: &Pass<'_>, info: &guff_types::Info, arena: &guff_types::arena::TypeArena, from_x: bool, slice: &SliceExpr, substr: &Expr) -> bool {
    let Some(Expr::BinaryExpr(low)) = slice.low.as_deref() else {
        return false;
    };
    if slice.high.is_some() {
        return false;
    }
    let is_len_call = |e: &Expr| -> bool {
        let Expr::CallExpr(call) = e else {
            return false;
        };
        if call.args.len() != 1 || !cut_same_object(info, substr, &call.args[0]) {
            return false;
        }
        let Expr::Ident(fun) = &*call.fun else {
            return false;
        };
        info.uses.get(&fun.id).is_some_and(|&o| {
            matches!(pass.pkg().type_artifacts.as_ref().map(|a| a.objects.get(o)),
                Some(guff_types::arena::ObjectData::Builtin(b)) if b.name() == "len")
        })
    };
    let substr_len = cut_const_substr_len(pass, info, arena, substr);
    let other = if from_x { &*low.y } else { &*low.x };
    match info.types.get(&other.id()).and_then(|tv| tv.val.as_ref()) {
        None => low.op == Token::ADD && is_len_call(other),
        Some(_) => code::expr_to_int(pass, other).is_some_and(|k| k == substr_len),
    }
}

/// Spans of the four kinds of use `checkIdxUses` accepts.
#[derive(Default)]
struct CutUses {
    negative: Vec<(u32, u32)>,
    nonnegative: Vec<(u32, u32)>,
    before: Vec<(u32, u32)>,
    after: Vec<(u32, u32)>,
}

/// `checkIdxUses`: classify every use of `i`; `None` if any is none of
/// "`i` negative", "`i` non-negative", `s[:i]`, or `s[i+len(substr):]`.
fn cut_check_idx_uses(pass: &Pass<'_>, info: &guff_types::Info, arena: &guff_types::arena::TypeArena, uses: &[CutUse<'_>], s: &Expr, substr: &Expr, i_obj: ObjectId) -> Option<CutUses> {
    // Upstream's own polarity: a *known* length other than 1 needs no guard.
    let l = cut_const_substr_len(pass, info, arena, substr);
    let require_guard = !(l != -1 && l != 1);
    let span = |n: NodeRef<'_>| (node_pos(n).0 as u32, node_end(n).0 as u32);
    let mut out = CutUses::default();
    for u in uses {
        let me = NodeRef::Ident(u.ident).erased_ptr();
        let guarded = || !require_guard || cut_slice_index_guarded(pass, info, u, i_obj);
        let ok = match u.parent() {
            Some(p @ NodeRef::BinaryExpr(b)) if is_node(NodeRef::Ident(u.ident), &b.x) || is_node(NodeRef::Ident(u.ident), &b.y) => {
                let from_x = expr_ref(&b.x).erased_ptr() == me;
                match cut_check_idx_comparison(pass, info, b, i_obj) {
                    -1 => {
                        out.negative.push(span(p));
                        true
                    }
                    1 => {
                        out.nonnegative.push(span(p));
                        true
                    }
                    _ => match u.grandparent() {
                        Some(g @ NodeRef::SliceExpr(sl)) if cut_same_object(info, s, &sl.x) && sl.max.is_none() => {
                            // `isBeforeSlice` needs the `SliceExpr_High` edge,
                            // which an operand of a binary expression never is.
                            if cut_is_after_slice(pass, info, arena, from_x, sl, substr) && guarded() {
                                out.after.push(span(g));
                                true
                            } else {
                                false
                            }
                        }
                        _ => false,
                    },
                }
            }
            Some(p @ NodeRef::SliceExpr(sl)) => {
                let is_high = sl.high.as_deref().is_some_and(|h| expr_ref(h).erased_ptr() == me);
                let is_low = sl.low.as_deref().is_some_and(|l| expr_ref(l).erased_ptr() == me);
                if (is_high || is_low) && cut_same_object(info, s, &sl.x) && sl.max.is_none() {
                    // `isBeforeSlice`: `s[:i]` or `s[0:i]`. (`isAfterSlice`
                    // has no arm for a slice-index edge.)
                    let before = is_high && sl.low.as_deref().is_none_or(|l| code::is_integer_constant(pass, l, 0));
                    if before && guarded() {
                        out.before.push(span(p));
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            }
            _ => false,
        };
        if !ok {
            return None;
        }
    }
    Some(out)
}


/// `indexArgValid`: a constant, a local whose value nothing changes after the
/// call, or `[]byte(x)` of either. Anything else might not be referentially
/// transparent.
fn cut_index_arg_valid(pass: &Pass<'_>, info: &guff_types::Info, arena: &guff_types::arena::TypeArena, uses: &HashMap<ObjectId, Vec<CutUse<'_>>>, expr: &Expr, after: u32) -> bool {
    let Some(tv) = info.types.get(&expr.id()) else {
        return false;
    };
    if tv.val.is_some() {
        return true;
    }
    match expr {
        Expr::CallExpr(call) => {
            is_byte_slice_type(arena, tv.typ)
                && info.types.get(&call.fun.id()).is_some_and(|f| f.mode == OperandMode::TypeExpr)
                && call.args.first().is_some_and(|a| cut_index_arg_valid(pass, info, arena, uses, a, after))
        }
        // x/tools v0.50: no use anywhere assigns or takes the address of it
        // (`IsAssignedOrAddressTaken`), before the call or after.
        Expr::Ident(id) => match info.uses.get(&id.id) {
            Some(obj) => !uses.get(obj).is_some_and(|us| {
                us.iter().any(|u| {
                    guff_analysis::typesinternal::is_assigned_or_address_taken(
                        pass,
                        NodeRef::Ident(u.ident),
                        &u.stack,
                    )
                })
            }),
            None => true,
        },
        _ => false,
    }
}

/// `i`'s defining identifier: `var i = F(…)` or `i := F(…)` (or `i = F(…)`,
/// whose own left-hand `i` then disqualifies it as a use).
fn cut_i_ident<'a>(call: &'a CallExpr, stack: &[NodeRef<'a>]) -> Option<&'a Ident> {
    let me = NodeRef::CallExpr(call).erased_ptr();
    match *stack.last()? {
        NodeRef::ValueSpec(vs) => {
            let k = vs.values.iter().position(|v| expr_ref(v).erased_ptr() == me)?;
            vs.names.get(k)
        }
        NodeRef::AssignStmt(a) => {
            let k = a.rhs.iter().position(|v| expr_ref(v).erased_ptr() == me)?;
            match a.lhs.get(k)? {
                Expr::Ident(id) => Some(id),
                _ => None,
            }
        }
        _ => None,
    }
}

/// `strings.Index{,Byte}` / `bytes.Index{,Byte}` whose result is only ever
/// tested for `< 0` / `>= 0` or used to slice `s` before or after the match →
/// `strings.Cut` (or `strings.Contains` when it is only tested).
/// `stringsplitCut` (x/tools v0.50, golangci-lint 2.14.0):
///
/// ```text
/// x := strings.SplitN(s, ",", 2)[0]   →   x, _, _ := strings.Cut(s, ",")
/// ```
///
/// Only for a non-empty constant separator — `strings.Split(s, "")[0]` is the
/// first character, `Cut`'s `before` is `""` — and only as the sole
/// right-hand side of a `:=` with one non-blank name. Upstream asks the
/// cursor's parent edges, so a parenthesised call or index does not qualify.
fn check_stringsplit_cut(pass: &Pass<'_>, pending: &mut Vec<Diagnostic>) {
    let Some(info) = pass.types_info() else {
        return;
    };
    let const_string = |e: &Expr| -> Option<String> {
        let v = info.types.get(&e.id())?.val.as_ref()?;
        (v.kind() == guff_constant::Kind::String).then(|| guff_constant::string_val_lossy(v))
    };
    // Only a file that imports "strings" can name `strings.Split`.
    for file in pass.files().iter().filter(|f| file_imports_any(f, &["strings"])) {
        walk::preorder(NodeRef::File(file), |n| {
            let NodeRef::AssignStmt(assign) = n else {
                return true;
            };
            if assign.tok != Some(Token::DEFINE) || assign.lhs.len() != 1 || assign.rhs.len() != 1 {
                return true;
            }
            let Expr::Ident(lhs) = &assign.lhs[0] else {
                return true;
            };
            if lhs.name == "_" {
                return true;
            }
            let Expr::IndexExpr(ix) = &assign.rhs[0] else {
                return true;
            };
            let Expr::CallExpr(call) = ix.x.as_ref() else {
                return true;
            };
            let (name, want_args) = if code::is_call_to(pass, call, "strings.Split") {
                ("Split", 2)
            } else if code::is_call_to(pass, call, "strings.SplitN") {
                ("SplitN", 3)
            } else {
                return true;
            };
            if call.args.len() != want_args {
                return true;
            }
            if want_args == 3 && code::expr_to_int(pass, &call.args[2]) != Some(2) {
                return true;
            }
            if const_string(&call.args[1]).is_none_or(|s| s.is_empty()) {
                return true;
            }
            if code::expr_to_int(pass, &ix.index) != Some(0) {
                return true;
            }
            let pos = call.fun.pos().0 as u32;
            if !go_at_least(pass, pos, "go1.18") {
                return true;
            }
            let Expr::SelectorExpr(sel) = call.fun.as_ref() else {
                return true; // a dot-import; `UsedIdent` would be the ident itself
            };
            let mut edits = vec![
                TextEdit {
                    pos: lhs.end().0 as u32,
                    end: lhs.end().0 as u32,
                    new_text: ", _, _".into(),
                    empty_non_nil: false,
                },
                TextEdit {
                    pos: sel.sel.pos().0 as u32,
                    end: sel.sel.end().0 as u32,
                    new_text: "Cut".into(),
                    empty_non_nil: false,
                },
            ];
            if want_args == 3 {
                edits.push(TextEdit {
                    pos: call.args[1].end().0 as u32,
                    end: call.rparen.0 as u32,
                    new_text: String::new(),
                    empty_non_nil: false,
                });
            }
            edits.push(TextEdit {
                pos: ix.lbrack.0 as u32,
                end: ix.rbrack.0 as u32 + 1,
                new_text: String::new(),
                empty_non_nil: false,
            });
            let before = pending.len();
            pending.push(Diagnostic {
                pos,
                end: call.fun.end().0 as u32,
                message: format!("strings.{name} call can be simplified using strings.Cut"),
                suggested_fixes: vec![SuggestedFix {
                    message: format!("Simplify strings.{name} call using strings.Cut"),
                    text_edits: edits,
                }],
                ..Diagnostic::default()
            });
            stamp_category(pending, before, "stringscut");
            true
        });
    }
}

/// Whether `file` imports one of `paths` (any name, `_` and `.` included).
/// Purely syntactic: a call that resolves to a package-level function of
/// `paths` can only appear in such a file. A path written with escapes
/// (`"\x73trings"`, which Go accepts) counts as a match: the answer only
/// decides whether the file is scanned, so erring towards yes is safe.
fn file_imports_any(file: &File, paths: &[&str]) -> bool {
    file.imports.iter().any(|spec| {
        let v = spec.path.value.as_str();
        v.len() >= 2 && (v.contains('\\') || paths.contains(&&v[1..v.len() - 1]))
    })
}

fn check_stringscut(pass: &Pass<'_>, pending: &mut Vec<Diagnostic>) {
    check_stringsplit_cut(pass, pending);
    // x/tools v0.50 adds the LastIndex family: `CutLast` (Go 1.27), or
    // `Contains` when the result is only a presence check.
    const FUNCS: [(&str, &str, &str); 8] = [
        ("strings.Index", "strings", "Index"),
        ("strings.IndexByte", "strings", "IndexByte"),
        ("bytes.Index", "bytes", "Index"),
        ("bytes.IndexByte", "bytes", "IndexByte"),
        ("strings.LastIndex", "strings", "LastIndex"),
        ("strings.LastIndexByte", "strings", "LastIndexByte"),
        ("bytes.LastIndex", "bytes", "LastIndex"),
        ("bytes.LastIndexByte", "bytes", "LastIndexByte"),
    ];
    let Some(info) = pass.types_info() else {
        return;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    let arena = &artifacts.types;

    // The calls, with their ancestors, and every use's position by object.
    struct Cand<'a> {
        which: usize,
        call: &'a CallExpr,
        stack: Vec<NodeRef<'a>>,
    }
    // Upstream starts from `index.Calls(index.Object("strings", "Index"))`
    // etc.: naming a package-level function of `strings`/`bytes` takes an
    // import of it in the same file, so other files cannot hold a candidate.
    // Most packages have none, and then nothing below runs.
    let mut cands: Vec<Cand<'_>> = Vec::new();
    for file in pass.files().iter().filter(|f| file_imports_any(f, &["strings", "bytes"])) {
        let mut stack = Vec::new();
        walk::preorder_stack(NodeRef::File(file), &mut stack, |n, st| {
            if let NodeRef::CallExpr(call) = n {
                if let Some(obj) = code::call_name_object(pass, &call.fun) {
                    if let Some(which) = FUNCS.iter().position(|(f, _, _)| code::object_call_name_is(pass, obj, f)) {
                        cands.push(Cand { which, call, stack: st.to_vec() });
                    }
                }
            }
            true
        });
    }
    if cands.is_empty() {
        return;
    }
    // `index.Calls(obj)` per function, each in source order.
    cands.sort_by_key(|c| (c.which, c.call.lparen.0));

    let object_of_ident = |id: &Ident| -> Option<ObjectId> {
        info.defs.get(&id.id).copied().flatten().or_else(|| info.uses.get(&id.id).copied())
    };

    // Which objects need their uses with ancestors: each `i`, and the
    // variables inside `s` and `substr`.
    let mut wanted: HashSet<ObjectId> = HashSet::new();
    for c in &cands {
        if let Some(o) = cut_i_ident(c.call, &c.stack).and_then(|id| object_of_ident(id)) {
            wanted.insert(o);
        }
        for arg in &c.call.args {
            walk::preorder(expr_ref(arg), |n| {
                if let NodeRef::Ident(id) = n {
                    if let Some(&o) = info.uses.get(&id.id) {
                        wanted.insert(o);
                    }
                }
                true
            });
        }
    }
    // The uses of the wanted objects with their ancestors. (`freshName`'s
    // "used in the block after `i`" walks just that block below.)
    let mut uses: HashMap<ObjectId, Vec<CutUse<'_>>> = HashMap::new();
    for file in pass.files() {
        let mut stack = Vec::new();
        walk::preorder_stack(NodeRef::File(file), &mut stack, |n, st| {
            if let NodeRef::Ident(id) = n {
                if let Some(&o) = info.uses.get(&id.id) {
                    if wanted.contains(&o) {
                        uses.entry(o).or_default().push(CutUse { ident: id, stack: st.to_vec() });
                    }
                }
            }
            true
        });
    }

    let pkg_scope = artifacts.packages.get(artifacts.type_pkg).scope();
    let mut scope_fix_count: HashMap<guff_types::arena::ScopeId, usize> = HashMap::new();
    for c in &cands {
        let (_, pkg_name, func_name) = FUNCS[c.which];
        let call = c.call;
        if !go_at_least(pass, call.lparen.0 as u32, "go1.18") {
            continue;
        }
        // A multi-valued call may supply the complete argument list.
        if call.args.len() != 2 {
            continue;
        }
        let cut_name = if func_name.starts_with('L') { "CutLast" } else { "Cut" };
        // Part of a multi-value declaration or assignment: the fix would not
        // compile (golang/go#78643).
        match c.stack.last() {
            Some(NodeRef::ValueSpec(vs)) if vs.names.len() != 1 => continue,
            Some(NodeRef::AssignStmt(a)) if a.lhs.len() != 1 => continue,
            _ => {}
        }
        let Some(i_ident) = cut_i_ident(c.call, &c.stack) else {
            continue;
        };
        let Some(i_obj) = object_of_ident(i_ident) else {
            continue;
        };
        let (Some(s), Some(substr)) = (call.args.first(), call.args.get(1)) else {
            continue;
        };
        let call_pos = node_pos(NodeRef::CallExpr(call)).0 as u32;
        if !cut_index_arg_valid(pass, info, arena, &uses, s, call_pos) || !cut_index_arg_valid(pass, info, arena, &uses, substr, call_pos) {
            continue;
        }
        let no_uses = Vec::new();
        let i_uses = uses.get(&i_obj).unwrap_or(&no_uses);
        let Some(found) = cut_check_idx_uses(pass, info, arena, i_uses, s, substr, i_obj) else {
            continue;
        };
        if found.negative.is_empty() && found.nonnegative.is_empty() && found.before.is_empty() && found.after.is_empty() {
            continue;
        }
        let is_contains = (!found.negative.is_empty() || !found.nonnegative.is_empty())
            && found.before.is_empty()
            && found.after.is_empty();
        // CutLast needs Go 1.27; a presence-only LastIndex → Contains does not.
        if !is_contains && cut_name == "CutLast" && !go_at_least(pass, call.lparen.0 as u32, "go1.27") {
            continue;
        }

        let Some(block) = c.stack.iter().rev().find_map(|n| match n {
            NodeRef::BlockStmt(b) => Some(*b),
            _ => None,
        }) else {
            continue;
        };
        let Some(last_stmt) = block.list.last() else {
            continue;
        };
        let Some(scope) = i_obj.parent(&artifacts.objects) else {
            continue;
        };
        let last_pos = node_pos(stmt_ref(last_stmt)).0 as u32;
        let last_end = node_end(stmt_ref(last_stmt)).0 as u32;
        let i_pos = i_ident.name_pos.0 as u32;
        // `freshName`: a new name only if `preferred` is declared at the end
        // of the block *and* referred to in it after `i`; shadowing an unused
        // name is fine.
        let fresh = |preferred: &str| -> String {
            let at = guff_types::scope::innermost(&artifacts.scopes, pkg_scope, last_pos).unwrap_or(pkg_scope);
            let Some((_, obj)) = guff_types::scope::lookup_parent(&artifacts.scopes, &artifacts.objects, at, preferred, last_pos) else {
                return preferred.to_string();
            };
            // Upstream asks `index.Uses(obj)` for one in `[block.Pos(),
            // block.End())` at or after `i`: exactly the identifiers of the
            // block's subtree, so walk that rather than the whole package.
            let mut used_after = false;
            walk::preorder(NodeRef::BlockStmt(block), |n| {
                if used_after {
                    return false;
                }
                if let NodeRef::Ident(id) = n {
                    if id.name_pos.0 as u32 >= i_pos && info.uses.get(&id.id) == Some(&obj) {
                        used_after = true;
                    }
                }
                true
            });
            if used_after {
                guff_analysis::refactor::fresh_name(&artifacts.scopes, &artifacts.objects, scope, last_end, preferred)
            } else {
                preferred.to_string()
            }
        };
        let (mut ok_name, mut before_name, mut after_name, mut found_name) =
            (String::new(), String::new(), String::new(), String::new());
        if is_contains {
            found_name = fresh("found");
        } else {
            ok_name = fresh("ok");
            before_name = fresh("before");
            after_name = fresh("after");
        }
        // A second fix in the same scope must not reuse the first one's names.
        let count = scope_fix_count.get(&scope).copied().unwrap_or(0);
        if count > 0 {
            let suffix = count - 1;
            if is_contains {
                found_name = fresh(&format!("{found_name}{suffix}"));
            } else {
                ok_name = fresh(&format!("{ok_name}{suffix}"));
                before_name = fresh(&format!("{before_name}{suffix}"));
                after_name = fresh(&format!("{after_name}{suffix}"));
            }
        }
        if found.negative.is_empty() && found.nonnegative.is_empty() {
            ok_name = "_".into();
        }
        if found.before.is_empty() {
            before_name = "_".into();
        }
        if found.after.is_empty() {
            after_name = "_".into();
        }

        let mut edits: Vec<TextEdit> = Vec::new();
        // x/tools v0.52: delete the type of `var i int = strings.Index(...)`,
        // as the new variables are not ints. Only the type, not any comment
        // before it; the formatter removes the extra space.
        if let Some(NodeRef::ValueSpec(vs)) = c.stack.last() {
            if let Some(ty) = &vs.ty {
                edits.push(TextEdit { pos: ty.pos().0 as u32, end: ty.end().0 as u32, new_text: String::new(), empty_non_nil: false });
            }
        }
        let mut replace = |spans: &[(u32, u32)], text: &str| {
            for &(pos, end) in spans {
                edits.push(TextEdit { pos, end, new_text: text.to_string(), empty_non_nil: false });
            }
        };
        // `typesinternal.UsedIdent(info, call.Fun)`: `Index` in `strings.Index`,
        // or the bare `Index` of a dot import.
        let call_id = match code::unparen(&call.fun) {
            Expr::SelectorExpr(sel) => (sel.sel.name_pos.0 as u32, sel.sel.end().0 as u32),
            other => (other.pos().0 as u32, other.end().0 as u32),
        };
        let i_span = (i_pos, i_ident.end().0 as u32);
        let replaced = if is_contains {
            replace(&found.negative, &format!("!{found_name}"));
            replace(&found.nonnegative, &found_name);
            edits.push(TextEdit { pos: i_span.0, end: i_span.1, new_text: found_name.clone(), empty_non_nil: false });
            edits.push(TextEdit { pos: call_id.0, end: call_id.1, new_text: "Contains".into(), empty_non_nil: false });
            "Contains"
        } else {
            replace(&found.negative, &format!("!{ok_name}"));
            replace(&found.nonnegative, &ok_name);
            replace(&found.before, &before_name);
            replace(&found.after, &after_name);
            edits.push(TextEdit { pos: i_span.0, end: i_span.1, new_text: format!("{before_name}, {after_name}, {ok_name}"), empty_non_nil: false });
            edits.push(TextEdit { pos: call_id.0, end: call_id.1, new_text: cut_name.into(), empty_non_nil: false });
            cut_name
        };
        // `IndexByte` takes a byte; `Cut` and `Contains` take a string or a
        // `[]byte`.
        if func_name.ends_with("Byte") {
            let (sp, se) = (substr.pos().0 as u32, substr.end().0 as u32);
            if pkg_name == "strings" {
                match code::expr_to_int(pass, substr) {
                    // x/tools v0.52: a byte variable becomes
                    // `string([]byte{b})`, not `string(b)`, which would
                    // UTF-8 encode a byte >= 0x80 as two bytes.
                    None => {
                        edits.push(TextEdit { pos: sp, end: sp, new_text: "string([]byte{".into(), empty_non_nil: false });
                        edits.push(TextEdit { pos: se, end: se, new_text: "})".into(), empty_non_nil: false });
                    }
                    Some(v) => edits.push(TextEdit {
                        pos: sp,
                        end: se,
                        new_text: guff_gostd::strconv::quote_bytes(&[v as u8]),
                        empty_non_nil: false,
                    }),
                }
            } else {
                edits.push(TextEdit { pos: sp, end: sp, new_text: "[]byte{".into(), empty_non_nil: false });
                edits.push(TextEdit { pos: se, end: se, new_text: "}".into(), empty_non_nil: false });
            }
        }
        *scope_fix_count.entry(scope).or_insert(0) += 1;
        pending.push(Diagnostic {
            pos: call.fun.pos().0 as u32,
            end: call.fun.end().0 as u32,
            category: "stringscut".into(),
            message: format!("{pkg_name}.{func_name} can be simplified using {pkg_name}.{replaced}"),
            suggested_fixes: vec![SuggestedFix {
                message: format!("Simplify {pkg_name}.{func_name} call using {pkg_name}.{replaced}"),
                text_edits: edits,
            }],
            ..Diagnostic::default()
        });
    }
}

/// Fact marking a function as "new-like": `func f(x T) *T { return &x }`.
#[derive(Clone, Debug, Default)]
struct NewLikeFact;

impl Fact for NewLikeFact {
    fn fact_type_id(&self) -> FactTypeId {
        FactTypeId::of::<Self>()
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn clone_fact(&self) -> Box<dyn Fact> {
        Box::new(self.clone())
    }

    fn type_name(&self) -> &'static str {
        "NewLikeFact"
    }

    fn encode_payload(&self) -> serde_json::Value {
        serde_json::json!({})
    }
}

fn decode_new_like_fact(_payload: &serde_json::Value) -> Option<Box<dyn Fact>> {
    Some(Box::new(NewLikeFact))
}

fn ensure_new_like_decoder() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        guff_analysis::register_fact_decoder("NewLikeFact", decode_new_like_fact);
    });
}

fn is_pointer_type(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let typ = unalias_readonly(&artifacts.types, typ);
    matches!(artifacts.types.get(typ), TypeData::Pointer(_))
}

fn type_name_of(pass: &Pass<'_>, typ: TypeId) -> Option<String> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    Some(type_string(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        typ,
        None,
    ))
}

/// Whether the doc comment of the func declaration whose `func` keyword is
/// at `func_pos` already holds a `//go:fix inline` directive: x/tools v0.52
/// `astutil.Directives(decl.Doc)` with `Tool == "go" && Name == "fix" &&
/// Args == "inline"`. Exact on the arguments, so `//go:fix inline // why`
/// is a different directive and the fix still adds the line; `/* */`
/// comments are never directives.
///
/// A file that cannot be reparsed answers `false` (add the line), which is
/// what the fix did before the doc comment could be seen at all.
fn has_go_fix_inline(reparsed: Option<&guff_analysis::comments::Reparsed>, func_pos: Pos) -> bool {
    let Some(r) = reparsed else {
        return false;
    };
    let Some(doc) = r.file.decls.iter().find_map(|d| match d {
        Decl::FuncDecl(rfd) if r.rebase(rfd.ty.func) == func_pos => Some(rfd.doc.as_ref()),
        _ => None,
    }) else {
        return false;
    };
    doc.is_some_and(|g| {
        g.list.iter().any(|c| {
            guff::parse_directive(c.slash, &c.text)
                .is_some_and(|d| d.tool == "go" && d.name == "fix" && d.args == "inline")
        })
    })
}

fn newlike_unary<'a>(body: &'a BlockStmt) -> Option<&'a UnaryExpr> {
    if body.list.len() != 1 {
        return None;
    }
    let Stmt::ReturnStmt(ret) = &body.list[0] else {
        return None;
    };
    if ret.results.len() != 1 {
        return None;
    }
    let Expr::UnaryExpr(u) = &ret.results[0] else {
        return None;
    };
    if u.op != Token::AND {
        return None;
    }
    Some(u)
}

fn call_callee_object(pass: &Pass<'_>, fun: &Expr) -> Option<ObjectId> {
    match fun {
        Expr::Ident(id) => code::object_of(pass, id),
        Expr::SelectorExpr(sel) => code::object_of(pass, &sel.sel),
        Expr::IndexExpr(ix) => call_callee_object(pass, &ix.x),
        Expr::IndexListExpr(ix) => call_callee_object(pass, &ix.x),
        Expr::ParenExpr(p) => call_callee_object(pass, &p.x),
        _ => None,
    }
}

/// What upstream's re-type-check of a `newexpr` argument concludes.
///
/// x/tools v0.53.0 `newexpr.go` runs
/// `types.CheckExpr(pass.Fset, pass.Pkg, call.Pos(), arg, info2)` on **every**
/// argument and judges the call on `types.Default(info2.Types[arg].Type)`: the
/// type the argument has *on its own*, in the lexical scope of the call. It
/// cannot use `Info.Types`, because the checker records the *converted* type
/// for an untyped operand in argument position — `int64Var(1)` records `int64`
/// for the `1`, which is exactly the case where `new(1)` (a `*int`) is wrong.
/// The same holds for untyped **non-constant** expressions, `1<<n` and `n>0`,
/// which take their type from the parameter (go.dev/issue/83039).
///
/// guff has no `CheckExpr`, so this reads the shape instead. Three answers:
///
/// * `Untyped(k)` — the expression is untyped on its own and defaults to `k`.
/// * `Typed` — the expression is typed on its own, so the recorded type is
///   already the one `new(x)` would give it.
/// * `Invalid` — the standalone type can never be the element type: untyped
///   `nil` (whose default is itself), a generic function whose type arguments
///   are inferred from the parameter (`fnOf(gen)` — `CheckExpr` allows the
///   generic signature, which is not identical to the instantiated one — and
///   `convOf(conv[int])`, whose remaining type argument no constraint core
///   type supplies, see [`newexpr_partial_inst`]), and a composite literal
///   without a type (go1.28's `{1, 2}`; upstream skips it explicitly).
///
/// Before v0.53.0 the check ran at `token.NoPos`, i.e. in the package scope,
/// and only for constants, so local and imported constants never resolved;
/// that gate is gone with the position argument. All shapes are measured
/// against golangci-lint 2.16.0 (`newexpr_untyped.go`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum NewExprArg {
    Untyped(BasicKind),
    Typed,
    Invalid,
}

fn newexpr_standalone(pass: &Pass<'_>, arg: &Expr) -> NewExprArg {
    use NewExprArg::{Invalid, Typed, Untyped};
    match arg {
        Expr::BasicLit(lit) => match lit.kind {
            Some(Token::INT) => Untyped(BasicKind::Int),
            Some(Token::FLOAT) => Untyped(BasicKind::Float64),
            Some(Token::IMAG) => Untyped(BasicKind::Complex128),
            // An untyped rune constant defaults to `rune`, which *is* `int32`.
            Some(Token::CHAR) => Untyped(BasicKind::Int32),
            Some(Token::STRING) => Untyped(BasicKind::String),
            _ => Typed,
        },
        Expr::ParenExpr(p) => newexpr_standalone(pass, &p.x),
        // `true`, `false`, `nil` and named constants are `Ident`s — which is
        // why every `boolPtr(true)` in the corpus once went unreported.
        Expr::Ident(id) => newexpr_standalone_name(pass, id),
        // A qualified identifier (`math.MaxInt8`, `time.Second`). Any other
        // selector — a field, a method value — is typed.
        Expr::SelectorExpr(sel) => {
            if is_pkg_qualifier(pass, &sel.x) {
                newexpr_standalone_name(pass, &sel.sel)
            } else {
                Typed
            }
        }
        Expr::UnaryExpr(u) => match u.op {
            // `!x` is untyped exactly when `x` is: `!f` with `f flag` is a flag.
            Token::NOT => match newexpr_standalone(pass, &u.x) {
                Untyped(_) => Untyped(BasicKind::Bool),
                other => other,
            },
            Token::ADD | Token::SUB | Token::XOR => newexpr_standalone(pass, &u.x),
            _ => Typed,
        },
        Expr::BinaryExpr(b) => match b.op {
            // A comparison is an untyped bool whatever its operands are,
            // constant or not: `flagOf(n > 0)` is silent upstream.
            Token::EQL | Token::NEQ | Token::LSS | Token::LEQ | Token::GTR | Token::GEQ => {
                Untyped(BasicKind::Bool)
            }
            // `&&`/`||` follow their operands: a typed operand makes the
            // result typed (`typedFlag && typedFlag` is a flag).
            Token::LAND | Token::LOR => {
                match (newexpr_standalone(pass, &b.x), newexpr_standalone(pass, &b.y)) {
                    (Invalid, _) | (_, Invalid) => Invalid,
                    (Untyped(_), Untyped(_)) => Untyped(BasicKind::Bool),
                    _ => Typed,
                }
            }
            // A shift takes the kind of its left operand: `'a' << 1` is a
            // `*rune`, `1 << n` a `*int`. A *constant* shift of an untyped
            // float is an integer operation (`1.0 << 2` is an untyped int).
            Token::SHL | Token::SHR => match newexpr_standalone(pass, &b.x) {
                Untyped(BasicKind::Float64 | BasicKind::Complex128)
                    if is_constant_expr(pass, &b.x) && is_constant_expr(pass, &b.y) =>
                {
                    Untyped(BasicKind::Int)
                }
                // A non-constant shift keeps the untyped float on its own
                // (`intOf(1.0 << n)` is legal Go and silent upstream).
                other => other,
            },
            _ => match (newexpr_standalone(pass, &b.x), newexpr_standalone(pass, &b.y)) {
                (Invalid, _) | (_, Invalid) => Invalid,
                (Untyped(x), Untyped(y)) => wider_untyped_kind(x, y).map_or(Typed, Untyped),
                _ => Typed,
            },
        },
        Expr::CallExpr(c) => newexpr_standalone_builtin(pass, c).unwrap_or(Typed),
        // A generic function given fewer type arguments than it has type
        // parameters: standalone, `funcInst` can only complete the list from
        // the constraints' core types; whatever is left was inferred from the
        // parameter (reverse inference), which `CheckExpr` has not got.
        Expr::IndexExpr(ix) => newexpr_partial_inst(pass, &ix.x, std::slice::from_ref(&ix.index)),
        Expr::IndexListExpr(ix) => newexpr_partial_inst(pass, &ix.x, &ix.indices),
        Expr::CompositeLit(lit) if lit.ty.is_none() => Invalid,
        _ => Typed,
    }
}

fn is_constant_expr(pass: &Pass<'_>, e: &Expr) -> bool {
    pass.types_info()
        .and_then(|info| info.types.get(&e.id()))
        .is_some_and(|tav| tav.val.is_some())
}

/// `base[targs...]` on its own, where `base` may name a generic function
/// (a plain or package-qualified identifier).
///
/// Upstream's `CheckExpr` runs `funcInst` with no assignment target, so the
/// missing type arguments come from `infer` with no arguments: only the
/// constraints' core types can supply them (`first[[]int]` with
/// `S ~[]E` gives `E = int`). When that completes the list, the expression
/// has the fully instantiated signature, which is the recorded type —
/// `Typed`. When it cannot (`conv[int]` whose `To` appears only in the
/// signature), `CheckExpr` fails — `Invalid`. Anything that is not a partial
/// instantiation of a generic function is `Typed`.
fn newexpr_partial_inst(pass: &Pass<'_>, base: &Expr, index: &[Expr]) -> NewExprArg {
    let id = match unparen_expr(base) {
        Expr::Ident(id) => id,
        Expr::SelectorExpr(sel) if is_pkg_qualifier(pass, &sel.x) => &sel.sel,
        _ => return NewExprArg::Typed,
    };
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return NewExprArg::Typed;
    };
    let Some(obj) = info.uses.get(&id.id).copied() else {
        return NewExprArg::Typed;
    };
    if !matches!(artifacts.objects.get(obj), ObjectData::Func(_)) {
        return NewExprArg::Typed;
    }
    let Some(sig) = obj.typ(&artifacts.objects) else {
        return NewExprArg::Typed;
    };
    let Some(tparams) = guff_types::signature::signature_type_params(&artifacts.types, sig)
        .map(|l| l.list().to_vec())
    else {
        return NewExprArg::Typed;
    };
    if tparams.is_empty() || index.len() >= tparams.len() {
        return NewExprArg::Typed;
    }
    let mut targs: Vec<Option<TypeId>> = Vec::with_capacity(index.len());
    for e in index {
        match info.types.get(&e.id()) {
            Some(tv) if guff_types::predicates::is_valid(&artifacts.types, tv.typ) => {
                targs.push(Some(tv.typ))
            }
            _ => return NewExprArg::Typed,
        }
    }
    // `funcInst`'s reverse-inference path with no target: rename the type
    // parameters and infer from nothing but the given type arguments.
    let mut types = artifacts.types.clone();
    let mut objects = artifacts.objects.clone();
    let (tparams2, _) =
        guff_types::infer::rename_tparams(&mut types, &mut objects, &tparams, sig);
    targs.resize(tparams2.len(), None);
    match guff_types::infer::infer(
        &mut types,
        &mut objects,
        &artifacts.packages,
        &tparams2,
        &targs,
        None,
        &[],
        &[],
        &[],
        true,
    ) {
        guff_types::infer::InferResult::Ok(_) => NewExprArg::Typed,
        guff_types::infer::InferResult::Failed(_) => NewExprArg::Invalid,
    }
}

/// An identifier on its own: an untyped constant (or `true`/`false`) defaults,
/// and `nil` and an uninstantiated generic function are `Invalid`.
fn newexpr_standalone_name(pass: &Pass<'_>, id: &guff::ast::Ident) -> NewExprArg {
    let Some(info) = pass.types_info() else {
        return NewExprArg::Typed;
    };
    let Some(obj) = info.uses.get(&id.id).copied() else {
        return NewExprArg::Typed;
    };
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return NewExprArg::Typed;
    };
    match artifacts.objects.get(obj) {
        ObjectData::Nil(_) => return NewExprArg::Invalid,
        ObjectData::Func(_) => {
            let generic = obj.typ(&artifacts.objects).is_some_and(|t| {
                guff_types::signature::signature_type_params(&artifacts.types, t)
                    .is_some_and(|l| !l.is_empty())
            });
            return if generic {
                NewExprArg::Invalid
            } else {
                NewExprArg::Typed
            };
        }
        _ => {}
    }
    let Some(typ) = obj.typ(&artifacts.objects) else {
        return NewExprArg::Typed;
    };
    let typ = unalias_readonly(&artifacts.types, typ);
    match artifacts.types.get(typ) {
        TypeData::Basic(b) if b.kind() == BasicKind::UntypedNil => NewExprArg::Invalid,
        TypeData::Basic(b) => {
            untyped_default_kind(b.kind()).map_or(NewExprArg::Typed, NewExprArg::Untyped)
        }
        _ => NewExprArg::Typed,
    }
}

/// Whether `x` (the left of a selector) names an imported package.
fn is_pkg_qualifier(pass: &Pass<'_>, x: &Expr) -> bool {
    let Expr::Ident(id) = x else {
        return false;
    };
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return false;
    };
    info.uses
        .get(&id.id)
        .is_some_and(|&o| matches!(artifacts.objects.get(o), ObjectData::PkgName(_)))
}

/// The builtins whose result is untyped when their operands are: `min`/`max`
/// take the widest operand kind, `real`/`imag` give an untyped float and
/// `complex` an untyped complex. `None` for any other call (conversions,
/// `len`, user functions), which is typed.
fn newexpr_standalone_builtin(pass: &Pass<'_>, c: &CallExpr) -> Option<NewExprArg> {
    use NewExprArg::{Invalid, Typed, Untyped};
    let Expr::Ident(fid) = unparen_expr(&c.fun) else {
        return None;
    };
    let info = pass.types_info()?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let obj = info.uses.get(&fid.id).copied()?;
    let ObjectData::Builtin(b) = artifacts.objects.get(obj) else {
        return None;
    };
    let args: Vec<NewExprArg> = c.args.iter().map(|a| newexpr_standalone(pass, a)).collect();
    if args.contains(&Invalid) {
        return Some(Invalid);
    }
    let kinds: Option<Vec<BasicKind>> = args
        .iter()
        .map(|a| match a {
            Untyped(k) => Some(*k),
            _ => None,
        })
        .collect();
    let Some(kinds) = kinds.filter(|k| !k.is_empty()) else {
        return Some(Typed);
    };
    Some(match b.name() {
        "min" | "max" => kinds
            .into_iter()
            .try_fold(None::<BasicKind>, |acc, k| match acc {
                None => Some(Some(k)),
                Some(a) => wider_untyped_kind(a, k).map(Some),
            })
            .flatten()
            .map_or(Typed, Untyped),
        "real" | "imag" => Untyped(BasicKind::Float64),
        "complex" => Untyped(BasicKind::Complex128),
        _ => Typed,
    })
}

/// `!moreiters.Empty(curArg.Preorder((*ast.FuncType)(nil)))` — upstream skips
/// any argument with a func type inside (a literal, a conversion, a composite
/// type, an interface method), because `CheckExpr` would add its scope to the
/// package's scope tree (go.dev/issue/83063).
fn contains_func_type(arg: &Expr) -> bool {
    let mut found = false;
    walk::preorder(walk::expr_ref(arg), |n| {
        if matches!(n, NodeRef::FuncType(_)) {
            found = true;
        }
        !found
    });
    found
}

/// The default kind of an untyped basic, or `None` for a typed one.
fn untyped_default_kind(kind: BasicKind) -> Option<BasicKind> {
    match kind {
        BasicKind::UntypedBool => Some(BasicKind::Bool),
        BasicKind::UntypedInt => Some(BasicKind::Int),
        BasicKind::UntypedRune => Some(BasicKind::Int32),
        BasicKind::UntypedFloat => Some(BasicKind::Float64),
        BasicKind::UntypedComplex => Some(BasicKind::Complex128),
        BasicKind::UntypedString => Some(BasicKind::String),
        _ => None,
    }
}

/// Go's rule for a binary operation on two untyped constants: the result takes
/// the kind that appears later in `int < rune < float < complex`. Bool and
/// string only combine with themselves.
fn wider_untyped_kind(x: BasicKind, y: BasicKind) -> Option<BasicKind> {
    let rank = |k: BasicKind| match k {
        BasicKind::Int => Some(0),
        BasicKind::Int32 => Some(1),
        BasicKind::Float64 => Some(2),
        BasicKind::Complex128 => Some(3),
        _ => None,
    };
    match (rank(x), rank(y)) {
        (Some(a), Some(b)) => Some(if a >= b { x } else { y }),
        _ if x == y => Some(x),
        _ => None,
    }
}

fn newexpr_arg_ok(pass: &Pass<'_>, arg: &Expr, call_typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let call_typ = unalias_readonly(&artifacts.types, call_typ);
    if !matches!(artifacts.types.get(call_typ), TypeData::Pointer(_)) {
        return false;
    }
    let elem = pointer_elem(&artifacts.types, call_typ);
    let Some(info) = pass.types_info() else {
        return false;
    };
    let Some(tav) = info.types.get(&arg.id()) else {
        return false;
    };
    if contains_func_type(arg) {
        return false;
    }
    // The argument is judged on the type it has on its own, not on the type
    // the call converted it to — see `NewExprArg`.
    match newexpr_standalone(pass, arg) {
        NewExprArg::Invalid => false,
        NewExprArg::Untyped(kind) => is_basic_kind(pass, elem, kind),
        NewExprArg::Typed => types_identical(pass, tav.typ, elem),
    }
}

struct NewExprDeclCand {
    obj: ObjectId,
    name: String,
    name_pos: u32,
    name_end: u32,
    decl_pos: u32,
    amp_pos: u32,
    x_end: u32,
    need_inline_comment: bool,
    go126: bool,
}

fn collect_newexpr_decls(pass: &Pass<'_>) -> Vec<NewExprDeclCand> {
    let mut out = Vec::new();
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return out;
    };
    for file in pass.files() {
        // The analysis AST carries no comments, so `fd.doc` is always `None`:
        // reparse the file (once, and only if it has a candidate) to read the
        // doc comment go/parser would attach.
        let mut reparsed: Option<Option<guff_analysis::comments::Reparsed>> = None;
        for decl in &file.decls {
            let Decl::FuncDecl(fd) = decl else {
                continue;
            };
            let Some(body) = fd.body.as_ref() else {
                continue;
            };
            let Some(unary) = newlike_unary(body) else {
                continue;
            };
            let Expr::Ident(x_id) = unary.x.as_ref() else {
                continue;
            };
            let Some(fn_obj) = code::object_of(pass, &fd.name) else {
                continue;
            };
            if !matches!(artifacts.objects.get(fn_obj), ObjectData::Func(_)) {
                continue;
            }
            let Some(sig) = fn_obj.typ(&artifacts.objects) else {
                continue;
            };
            if signature_variadic(&artifacts.types, sig) {
                continue;
            }
            // Methods are fine; Params excludes the receiver.
            let Some(params) = signature_params(&artifacts.types, sig) else {
                continue;
            };
            let Some(results) = signature_results(&artifacts.types, sig) else {
                continue;
            };
            if tuple_len(&artifacts.types, Some(params)) != 1 {
                continue;
            }
            if tuple_len(&artifacts.types, Some(results)) != 1 {
                continue;
            }
            let param = tuple_at(&artifacts.types, params, 0);
            let result = tuple_at(&artifacts.types, results, 0);
            let Some(result_typ) = result.typ(&artifacts.objects) else {
                continue;
            };
            if !is_pointer_type(pass, result_typ) {
                continue;
            }
            let Some(x_obj) = ident_obj(pass, x_id) else {
                continue;
            };
            if x_obj != param {
                continue;
            }
            let pos = fd.name.pos().0 as u32;
            out.push(NewExprDeclCand {
                obj: fn_obj,
                name: fd.name.name.clone(),
                name_pos: pos,
                name_end: fd.name.end().0 as u32,
                decl_pos: fd.ty.func.0 as u32,
                amp_pos: unary.op_pos.0 as u32,
                x_end: unary.x.end().0 as u32,
                need_inline_comment: !has_go_fix_inline(
                    reparsed
                        .get_or_insert_with(|| guff_analysis::comments::reparse_with_comments(pass, file))
                        .as_ref(),
                    fd.ty.func,
                ),
                go126: go_at_least(pass, pos, "go1.26"),
            });
        }
    }
    out
}

fn export_newexpr_decls(
    pass: &mut Pass<'_>,
    cands: Vec<NewExprDeclCand>,
    pending: &mut Vec<Diagnostic>,
) {
    for c in cands {
        pass.export_object_fact(c.obj, Box::new(NewLikeFact));
        if !c.go126 {
            continue;
        }
        let mut text_edits = vec![
            TextEdit {
                pos: c.amp_pos,
                end: c.amp_pos + 1,
                new_text: "new(".into(),
                empty_non_nil: false,
            },
            TextEdit {
                pos: c.x_end,
                end: c.x_end,
                new_text: ")".into(),
                empty_non_nil: false,
            },
        ];
        if c.need_inline_comment {
            text_edits.push(TextEdit {
                pos: c.decl_pos,
                end: c.decl_pos,
                new_text: "//go:fix inline\n".into(),
                empty_non_nil: false,
            });
        }
        pending.push(Diagnostic {
            pos: c.name_pos,
            end: c.name_end,
            category: "newexpr".into(),
            message: format!("{} can be an inlinable wrapper around new(expr)", c.name),
            suggested_fixes: vec![SuggestedFix {
                // newexpr.go:114 passes the format string as a plain literal
                // (no Sprintf), so upstream's Message keeps the `%s`.
                message: "Make %s an inlinable wrapper around new(expr)".into(),
                text_edits,
            }],
            related: Vec::new(),
            url: String::new(),
            severity: String::new(),
            ..Diagnostic::default()
        });
    }
}

/// Is this callee a new-like wrapper declared in a package guff did not
/// analyse?
///
/// Upstream exports a `newLike` fact while analysing the declaring package,
/// and golangci-lint runs the analyzer over dependencies, so a wrapper in
/// another module arrives as a fact. guff analyses the run set and imports the
/// rest from export data, so no fact ever comes — and azcore's
/// `func Ptr[T any](v T) *T { return &v }` plus govmomi's `NewBool` are 42 of
/// beats' diffs on their own.
///
/// Everything the predicate needs is already on hand. The signature is in
/// export data (the caller checks it before asking), and the one remaining
/// question — is the body exactly `return &x`, where `x` is the parameter — is
/// syntax, so the dependency's own sources answer it without type-checking
/// them.
///
/// Two filters keep this off the cold wall: the caller only asks about a callee
/// whose *signature* already matches, and [`DepFuncs`] says which of the
/// dependency's files declare a function of that name, so only those are
/// parsed. The dependency's files are otherwise read once per process, not once
/// per name asked about.
fn dep_is_new_like(pass: &Pass<'_>, pkg_path: &str, name: &str) -> bool {
    type Store = HashMap<String, Arc<OnceLock<DepFuncs>>>;
    static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
    // Not in this package's import graph (a method reached through another
    // import): nothing to read, and nothing to remember for the packages that
    // do import it.
    let Some(imp) = pass.pkg().imports.get(pkg_path) else {
        return false;
    };
    let slot = {
        let mut store = STORE
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match store.get(pkg_path) {
            Some(slot) => Arc::clone(slot),
            None => Arc::clone(store.entry(pkg_path.to_string()).or_default()),
        }
    };
    // Read outside the store's lock: only packages asking about the same
    // dependency wait for each other.
    let funcs = slot.get_or_init(|| {
        DepFuncs::index(if !imp.compiled_go_files.is_empty() {
            &imp.compiled_go_files
        } else {
            &imp.go_files
        })
    });
    funcs.is_new_like(name)
}

/// The package-level functions a dependency declares, by name.
#[derive(Default)]
struct DepFuncs {
    /// The files that declare at least one function.
    files: Vec<PathBuf>,
    by_name: HashMap<String, DepFunc>,
}

#[derive(Default)]
struct DepFunc {
    /// Indices into [`DepFuncs::files`]. Usually one; more when `func <name>`
    /// also occurs in a comment or a string somewhere.
    files: Vec<u32>,
    new_like: OnceLock<bool>,
}

impl DepFuncs {
    /// Reads the non-test files and records the names. Nothing is parsed and no
    /// source is kept.
    fn index(paths: &[PathBuf]) -> Self {
        let mut out = Self::default();
        for path in paths {
            let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if file_name.ends_with("_test.go") {
                continue;
            }
            let Ok(src) = fs::read(path) else {
                continue;
            };
            let file = out.files.len() as u32;
            let mut declares = false;
            for name in func_decl_names(&src) {
                if !out.by_name.contains_key(name) {
                    out.by_name.insert(name.to_string(), DepFunc::default());
                }
                let files = &mut out.by_name.get_mut(name).expect("just inserted").files;
                if files.last() != Some(&file) {
                    files.push(file);
                }
                declares = true;
            }
            if declares {
                out.files.push(path.clone());
            }
        }
        out
    }

    fn is_new_like(&self, name: &str) -> bool {
        self.by_name.get(name).is_some_and(|f| {
            *f.new_like.get_or_init(|| {
                f.files
                    .iter()
                    .any(|&i| file_declares_new_like(&self.files[i as usize], name))
            })
        })
    }
}

/// Every identifier that follows the keyword `func` in `src`: the name of each
/// package-level function, and nothing for a method or a function literal,
/// whose `func` is followed by `(`.
///
/// A byte scan, so it also sees comments and strings — [`file_declares_new_like`]
/// settles those — but it must not miss a declaration, hence the comments
/// allowed between the keyword and the name.
fn func_decl_names(src: &[u8]) -> impl Iterator<Item = &str> {
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80;
    memchr::memmem::find_iter(src, b"func").filter_map(move |at| {
        if at > 0 && is_ident(src[at - 1]) {
            return None;
        }
        let mut rest = &src[at + 4..];
        loop {
            let trimmed = rest.trim_ascii_start();
            let skip = if trimmed.starts_with(b"/*") {
                memchr::memmem::find(&trimmed[2..], b"*/")? + 4
            } else if trimmed.starts_with(b"//") {
                memchr::memchr(b'\n', trimmed)?
            } else {
                // `function`: the keyword ends where something else begins.
                if trimmed.len() == src.len() - at - 4 {
                    return None;
                }
                rest = trimmed;
                break;
            };
            rest = &trimmed[skip..];
        }
        let len = rest.iter().take_while(|&&b| is_ident(b)).count();
        if len == 0 {
            return None;
        }
        std::str::from_utf8(&rest[..len]).ok()
    })
}

/// Does the file at `path` declare `func name(x T) *T { return &x }`?
fn file_declares_new_like(path: &Path, name: &str) -> bool {
    // The tree is read for names and shape only: no object resolution, no node
    // ids.
    const MODE: Mode = Mode(SKIP_OBJECT_RESOLUTION.0 | SKIP_STAMP_NODE_IDS.0);
    let Ok(src) = fs::read(path) else {
        return false;
    };
    let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let fset = FileSet::new();
    let Ok(parsed) = parse_file(&fset, file_name, &src, MODE) else {
        return false;
    };
    parsed.decls.iter().any(|decl| {
        let Decl::FuncDecl(fd) = decl else {
            return false;
        };
        if fd.name.name != name || fd.recv.is_some() {
            return false;
        }
        let Some(unary) = fd.body.as_ref().and_then(newlike_unary) else {
            return false;
        };
        let Expr::Ident(returned) = unary.x.as_ref() else {
            return false;
        };
        // `sig.Params().At(0) == v`: the returned variable *is* the parameter.
        // Syntactically that is "the sole parameter's sole name", which is all
        // this scan can see and all it needs — the caller has already checked
        // the arity from export data.
        let Some(params) = fd.ty.params.as_ref() else {
            return false;
        };
        let mut names = params.list.iter().flat_map(|f| &f.names);
        matches!((names.next(), names.next()), (Some(n), None) if n.name == returned.name)
    })
}

/// The callee's signature, as export data has it: a function rather than a
/// method, exactly one parameter, one pointer result, not variadic.
///
/// Methods are out because [`DepFuncs`] knows functions only: asked about
/// `box.Ptr(v)`, it would answer for an unrelated `func Ptr` of the same
/// package. Upstream does report a call of a new-like *method* of a dependency,
/// which stays unreported here; within the run set the fact covers it.
///
/// This is the cheap half of upstream's predicate and the gate that keeps
/// [`dep_is_new_like`] from ever looking at a dependency's sources for an
/// ordinary call.
fn newexpr_signature_shape_ok(pass: &Pass<'_>, fn_obj: ObjectId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(sig) = fn_obj.typ(&artifacts.objects) else {
        return false;
    };
    if signature_recv(&artifacts.types, sig).is_some()
        || signature_variadic(&artifacts.types, sig)
    {
        return false;
    }
    let (Some(params), Some(results)) = (
        signature_params(&artifacts.types, sig),
        signature_results(&artifacts.types, sig),
    ) else {
        return false;
    };
    if tuple_len(&artifacts.types, Some(params)) != 1
        || tuple_len(&artifacts.types, Some(results)) != 1
    {
        return false;
    }
    let result = tuple_at(&artifacts.types, results, 0);
    result
        .typ(&artifacts.objects)
        .is_some_and(|t| is_pointer_type(pass, t))
}

fn check_newexpr_call(pass: &Pass<'_>, call: &CallExpr, pending: &mut Vec<Diagnostic>) {
    if call.args.len() != 1 {
        return;
    }
    let pos = call.pos().0 as u32;
    if !go_at_least(pass, pos, "go1.26") {
        return;
    }
    let Some(fn_obj) = call_callee_object(pass, &call.fun) else {
        return;
    };
    let mut fact = NewLikeFact;
    if !pass.import_object_fact(fn_obj, &mut fact) {
        // No fact: either the callee is not new-like, or it was declared in a
        // package guff did not analyse. Ask the dependency's sources, behind
        // the signature gate.
        if !newexpr_signature_shape_ok(pass, fn_obj) {
            return;
        }
        let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
            return;
        };
        let Some(pkg_path) = code::object_pkg_path(pass, fn_obj) else {
            return;
        };
        if pkg_path == pass.pkg().pkg_path {
            return; // same package: the fact is authoritative
        }
        let name = fn_obj.name(&artifacts.objects).to_string();
        if !dep_is_new_like(pass, &pkg_path, &name) {
            return;
        }
    }
    let Some(info) = pass.types_info() else {
        return;
    };
    let Some(tav) = info.types.get(&call.id) else {
        return;
    };
    if !newexpr_arg_ok(pass, &call.args[0], tav.typ) {
        return;
    }
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    let fname = fn_obj.name(&artifacts.objects).to_string();
    pending.push(Diagnostic {
        pos,
        end: call.end().0 as u32,
        category: "newexpr".into(),
        message: format!("call of {fname}(x) can be simplified to new(x)"),
        suggested_fixes: vec![SuggestedFix {
            message: format!("Simplify {fname}(x) to new(x)"),
            text_edits: vec![TextEdit {
                pos: call.fun.pos().0 as u32,
                end: call.fun.end().0 as u32,
                new_text: "new".into(),
                empty_non_nil: false,
            }],
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

fn type_expr_text(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Ident(id) => Some(id.name.clone()),
        Expr::SelectorExpr(sel) => {
            let x = type_expr_text(&sel.x)?;
            Some(format!("{x}.{}", sel.sel.name))
        }
        Expr::StarExpr(s) => {
            let x = type_expr_text(&s.x)?;
            Some(format!("*{x}"))
        }
        Expr::ParenExpr(p) => type_expr_text(&p.x),
        // Instances, as `TypeString` prints them: `G[A, B]`. Without these
        // arms `var e *G[int]` was never reported.
        Expr::IndexExpr(ix) => {
            let x = type_expr_text(&ix.x)?;
            let a = type_expr_text(&ix.index)?;
            Some(format!("{x}[{a}]"))
        }
        Expr::IndexListExpr(ix) => {
            let x = type_expr_text(&ix.x)?;
            let args = ix
                .indices
                .iter()
                .map(type_expr_text)
                .collect::<Option<Vec<_>>>()?;
            Some(format!("{x}[{}]", args.join(", ")))
        }
        Expr::ArrayType(a) => {
            let x = type_expr_text(&a.elt)?;
            match a.len.as_deref() {
                None => Some(format!("[]{x}")),
                // `TypeString` prints the length's value; only a plain
                // decimal literal spells it the same way.
                Some(Expr::BasicLit(lit))
                    if lit.kind == Some(Token::INT)
                        && lit.value.bytes().all(|b| b.is_ascii_digit())
                        && (lit.value == "0" || !lit.value.starts_with('0')) =>
                {
                    Some(format!("[{}]{x}", lit.value))
                }
                Some(_) => None,
            }
        }
        Expr::MapType(m) => {
            let k = type_expr_text(&m.key)?;
            let v = type_expr_text(&m.value)?;
            Some(format!("map[{k}]{v}"))
        }
        Expr::ChanType(c) => {
            let v = type_expr_text(&c.value)?;
            let mut inner = c.value.as_ref();
            while let Expr::ParenExpr(p) = inner {
                inner = &p.x;
            }
            if c.dir == ChanDir::SEND {
                Some(format!("chan<- {v}"))
            } else if c.dir == ChanDir::RECV {
                Some(format!("<-chan {v}"))
            } else if matches!(inner, Expr::ChanType(e) if e.dir == ChanDir::RECV) {
                // go/types writes `chan (<-chan T)`, the only spelling that
                // parses back to the same type.
                Some(format!("chan ({v})"))
            } else {
                Some(format!("chan {v}"))
            }
        }
        // DEFERRED: func, struct and interface types, and array lengths that
        // are not plain decimal literals (`[N]T`, `[0x10]T`), give up — the
        // check then stays silent where upstream reports (`*G[func()]`,
        // `*G[[N]int]`). A file importing one path twice (`"p"` and
        // `x "p"`) is spelled as written, where upstream's FileQualifier
        // prefers the renamed import. PHASE10-LEDGER xtools #11.
        _ => None,
    }
}

fn universe_error(pass: &Pass<'_>) -> Option<TypeId> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    for oid in artifacts.objects.ids() {
        let ObjectData::TypeName(tn) = artifacts.objects.get(oid) else {
            continue;
        };
        if tn.name() != "error" {
            continue;
        }
        if oid.pkg(&artifacts.objects).is_some() {
            continue;
        }
        return tn.typ();
    }
    None
}

fn implements_error(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let Some(err) = universe_error(pass) else {
        return false;
    };
    let mut types = artifacts.types.clone();
    api_implements(
        &mut types,
        &artifacts.objects,
        &artifacts.packages,
        typ,
        err,
    )
}

fn if_stmt_end(s: &IfStmt) -> Pos {
    s.else_
        .as_ref()
        .map(|e| e.end())
        .unwrap_or_else(|| s.body.end())
}

fn find_simple_var_decl(
    pass: &Pass<'_>,
    file: &File,
    obj: ObjectId,
) -> Option<(u32, u32, String, String)> {
    let mut found = None;
    walk::inspect(NodeRef::File(file), |n| {
        let Some(n) = n else {
            return true;
        };
        let NodeRef::DeclStmt(ds) = n else {
            return true;
        };
        let Decl::GenDecl(gd) = &ds.decl else {
            return true;
        };
        if gd.tok != Some(Token::VAR) || gd.specs.len() != 1 {
            return true;
        }
        let Spec::ValueSpec(vs) = &gd.specs[0] else {
            return true;
        };
        if vs.names.len() != 1 || !vs.values.is_empty() {
            return true;
        }
        let Some(ty) = vs.ty.as_ref() else {
            return true;
        };
        if ident_obj(pass, &vs.names[0]) != Some(obj) {
            return true;
        }
        let Some(type_text) = type_expr_text(ty) else {
            return true;
        };
        found = Some((
            ds.decl.pos().0 as u32,
            ds.decl.end().0 as u32,
            vs.names[0].name.clone(),
            type_text,
        ));
        true
    });
    found
}

fn has_use_outside_if(pass: &Pass<'_>, file: &File, obj: ObjectId, if_stmt: &IfStmt) -> bool {
    let start = if_stmt.if_.0 as u32;
    let end = if_stmt_end(if_stmt).0 as u32;
    let mut outside = false;
    walk::inspect(NodeRef::File(file), |n| {
        let Some(n) = n else {
            return true;
        };
        let NodeRef::Ident(id) = n else {
            return true;
        };
        let Some(info) = pass.types_info() else {
            return true;
        };
        if info.uses.get(&id.id).copied() != Some(obj) {
            return true;
        }
        let p = id.name_pos.0 as u32;
        if p < start || p >= end {
            outside = true;
        }
        true
    });
    outside
}

fn count_var_uses(pass: &Pass<'_>, file: &File, obj: ObjectId) -> usize {
    let mut n = 0;
    walk::inspect(NodeRef::File(file), |node| {
        let Some(node) = node else {
            return true;
        };
        if let NodeRef::Ident(id) = node {
            if pass
                .types_info()
                .and_then(|info| info.uses.get(&id.id).copied())
                == Some(obj)
            {
                n += 1;
            }
        }
        true
    });
    n
}

/// Port of modernize `errorsastype`: `var e T; if errors.As(err, &e)` → AsType.
fn check_errorsastype(
    pass: &Pass<'_>,
    file: &File,
    if_stmt: &IfStmt,
    pending: &mut Vec<Diagnostic>,
) {
    if if_stmt.init.is_some() {
        return;
    }

    let mut negated = false;
    let call = match &if_stmt.cond {
        Expr::CallExpr(c) => c,
        Expr::UnaryExpr(u) if u.op == Token::NOT => {
            negated = true;
            match u.x.as_ref() {
                Expr::CallExpr(c) => c,
                _ => return,
            }
        }
        _ => return,
    };

    if !code::is_call_to(pass, call, "errors.As") || call.args.len() < 2 {
        return;
    }

    let pos = call.fun.pos().0 as u32;
    if !go_at_least(pass, pos, "go1.26") {
        return;
    }

    let Expr::UnaryExpr(unary) = &call.args[1] else {
        return;
    };
    if unary.op != Token::AND {
        return;
    }
    let Expr::Ident(target_id) = unary.x.as_ref() else {
        return;
    };
    let Some(obj) = ident_obj(pass, target_id) else {
        return;
    };

    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    let Some(typ) = obj.typ(&artifacts.objects) else {
        return;
    };
    if !implements_error(pass, typ) {
        return;
    }

    if has_use_outside_if(pass, file, obj, if_stmt) {
        return;
    }

    let Some((decl_pos, decl_end, var_name, type_text)) = find_simple_var_decl(pass, file, obj)
    else {
        return;
    };

    let as_ident = match call.fun.as_ref() {
        Expr::Ident(id) => id,
        Expr::SelectorExpr(sel) => &sel.sel,
        _ => return,
    };

    // x/tools v0.53 (go.dev/issue/82954): `AsType[T]` would spell a cgo name
    // that exists only in the cooked file.
    if has_cgo_type(&artifacts.types, &artifacts.objects, typ) {
        return;
    }

    let uses_v = count_var_uses(pass, file, obj) > 1;
    let lhs_name = if uses_v { var_name.as_str() } else { "_" };
    // `freshName(info, index, ifScope, v.Pos(), curCall, curIfStmt, NoPos,
    // "ok")`: a fresh name only when the `ok` visible at the call is used
    // inside the if statement, and then numbered from `ok0` at v's
    // declaration.
    let if_pos = if_stmt.if_.0 as u32;
    let ok_name = modernize_fresh_name(
        pass,
        call.pos().0 as u32,
        (if_pos, if_stmt_end(if_stmt).0 as u32),
        if_pos,
        obj.pos(&artifacts.objects),
        "ok",
    );

    // `refactor.DeleteStmt`: the declaration goes with its line.
    let mut text_edits = refactor::delete_stmt(pass, file, decl_pos, decl_end);
    text_edits.extend([
        TextEdit {
            pos: call.pos().0 as u32,
            end: call.pos().0 as u32,
            new_text: format!("{lhs_name}, {ok_name} := "),
            empty_non_nil: false,
        },
        TextEdit {
            pos: as_ident.name_pos.0 as u32,
            end: as_ident.end().0 as u32,
            new_text: format!("AsType[{type_text}]"),
            empty_non_nil: false,
        },
        TextEdit {
            pos: call.args[0].end().0 as u32,
            end: call.args[1].end().0 as u32,
            new_text: String::new(),
            empty_non_nil: false,
        },
        TextEdit {
            pos: call.end().0 as u32,
            end: call.end().0 as u32,
            new_text: format!("; {}{ok_name}", if negated { "!" } else { "" }),
            empty_non_nil: false,
        },
    ]);
    if negated {
        if let Expr::UnaryExpr(u) = &if_stmt.cond {
            text_edits.push(TextEdit {
                pos: u.op_pos.0 as u32,
                end: u.x.pos().0 as u32,
                new_text: String::new(),
                empty_non_nil: false,
            });
        }
    }

    let end = call.fun.end().0 as u32;
    pending.push(Diagnostic {
        pos,
        end,
        category: String::new(),
        message: format!("errors.As can be simplified using AsType[{type_text}]"),
        suggested_fixes: vec![SuggestedFix {
            message: format!("Replace errors.As with AsType[{type_text}]"),
            text_edits,
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

/// Port of modernize `stringsbuilder`: replace `s += x` in a loop with `strings.Builder`.
///
/// SuggestedFix uses a bare `strings.Builder` name (AddImport is DEFERRED).
fn is_builtin_string_type(pass: &Pass<'_>, typ: TypeId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let typ = unalias_readonly(&artifacts.types, typ);
    match artifacts.types.get(typ) {
        TypeData::Basic(b) => b.kind() == BasicKind::String,
        _ => false,
    }
}

fn is_local_string_var(pass: &Pass<'_>, obj: ObjectId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let ObjectData::Var(v) = artifacts.objects.get(obj) else {
        return false;
    };
    if v.kind() != VarKind::Local {
        return false;
    }
    is_builtin_string_type(pass, v.typ())
}

fn unparen_expr(expr: &Expr) -> &Expr {
    match expr {
        Expr::ParenExpr(p) => unparen_expr(&p.x),
        other => other,
    }
}

fn expr_is_obj(pass: &Pass<'_>, expr: &Expr, obj: ObjectId) -> bool {
    match unparen_expr(expr) {
        Expr::Ident(id) => ident_obj(pass, id) == Some(obj),
        _ => false,
    }
}

fn is_empty_string_expr(pass: &Pass<'_>, expr: &Expr) -> bool {
    code::expr_to_string(pass, expr).is_some_and(|s| s.is_empty())
}

fn stmt_list_contains_assign<'a>(list: &'a [Stmt], assign: &AssignStmt) -> bool {
    let want = assign.tok_pos.0;
    list.iter().any(|s| match s {
        Stmt::AssignStmt(a) => a.tok_pos.0 == want,
        _ => false,
    })
}

fn short_decl_in_unrestricted_list(file: &File, assign: &AssignStmt) -> bool {
    let mut ok = false;
    walk::inspect(NodeRef::File(file), |n| {
        let Some(n) = n else {
            return true;
        };
        match n {
            NodeRef::BlockStmt(b) if stmt_list_contains_assign(&b.list, assign) => {
                ok = true;
            }
            NodeRef::CaseClause(c) if stmt_list_contains_assign(&c.body, assign) => {
                ok = true;
            }
            NodeRef::CommClause(c) if stmt_list_contains_assign(&c.body, assign) => {
                ok = true;
            }
            _ => {}
        }
        true
    });
    ok
}

enum StringsBuilderDecl<'a> {
    Short {
        assign: &'a AssignStmt,
        empty_init: bool,
    },
    Var {
        decl: &'a GenDecl,
        spec: &'a ValueSpec,
    },
}

/// `uses(index, rhsScope, lookup(info, def, v.Name()))` for a non-empty
/// initializer: whether `s := expr` / `var s = expr` refers, within `expr`,
/// to the object that `s` names just before its declaration.
fn stringsbuilder_init_uses_outer(
    pass: &Pass<'_>,
    decl: &StringsBuilderDecl<'_>,
    name: &str,
    def_pos: u32,
) -> bool {
    let init = match decl {
        StringsBuilderDecl::Short { assign, empty_init } => {
            if *empty_init {
                return false;
            }
            &assign.rhs[0]
        }
        StringsBuilderDecl::Var { spec, .. } => match spec.values.first() {
            Some(v) if !is_empty_string_expr(pass, v) => v,
            _ => return false,
        },
    };
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return false;
    };
    let pkg_scope = artifacts.packages.get(artifacts.type_pkg).scope();
    let at = guff_types::scope::innermost(&artifacts.scopes, pkg_scope, def_pos).unwrap_or(pkg_scope);
    let Some((_, outer)) =
        guff_types::scope::lookup_parent(&artifacts.scopes, &artifacts.objects, at, name, def_pos)
    else {
        return false;
    };
    let mut used = false;
    walk::preorder(expr_ref(init), |n| {
        if used {
            return false;
        }
        if let NodeRef::Ident(id) = n {
            if info.uses.get(&id.id) == Some(&outer) {
                used = true;
            }
        }
        true
    });
    used
}

fn find_stringsbuilder_decl<'a>(
    pass: &Pass<'_>,
    file: &'a File,
    obj: ObjectId,
) -> Option<StringsBuilderDecl<'a>> {
    let mut found = None;
    walk::inspect(NodeRef::File(file), |n| {
        let Some(n) = n else {
            return true;
        };
        match n {
            NodeRef::AssignStmt(assign)
                if assign.tok == Some(Token::DEFINE)
                    && assign.lhs.len() == 1
                    && assign.rhs.len() == 1
                    && expr_is_obj(pass, &assign.lhs[0], obj) =>
            {
                if short_decl_in_unrestricted_list(file, assign) {
                    found = Some(StringsBuilderDecl::Short {
                        assign,
                        empty_init: is_empty_string_expr(pass, &assign.rhs[0]),
                    });
                }
            }
            NodeRef::DeclStmt(ds) => {
                let Decl::GenDecl(gd) = &ds.decl else {
                    return true;
                };
                if gd.tok != Some(Token::VAR) {
                    return true;
                }
                // Spec containing obj must be the last child (paren form constraint).
                let Some(Spec::ValueSpec(spec)) = gd.specs.last() else {
                    return true;
                };
                if spec.names.len() != 1 || ident_obj(pass, &spec.names[0]) != Some(obj) {
                    return true;
                }
                // Reject multi-name specs earlier in the decl; only last may be ours.
                if gd.specs.len() > 1 {
                    for earlier in &gd.specs[..gd.specs.len() - 1] {
                        if let Spec::ValueSpec(vs) = earlier {
                            if vs.names.iter().any(|n| ident_obj(pass, n) == Some(obj)) {
                                return true;
                            }
                        }
                    }
                }
                found = Some(StringsBuilderDecl::Var { decl: gd, spec });
            }
            _ => {}
        }
        true
    });
    found
}

struct StringsBuilderUses {
    num_loop_assigns: usize,
    first_loop_assign_pos: u32,
    first_loop_assign_end: u32,
    seen_rvalue: bool,
    reject: bool,
    edits: Vec<TextEdit>,
    post_edits: Vec<TextEdit>,
}

/// `.String()` goes after the use with its parentheses
/// (`astutil.UnparenEnclosingCursor`): `(s)` becomes `(s).String()`.
fn record_rvalue_use(expr: &Expr, uses: &mut StringsBuilderUses) {
    uses.seen_rvalue = true;
    let end = expr.end().0 as u32;
    uses.edits.push(TextEdit {
        pos: end,
        end,
        new_text: ".String()".into(),
        empty_non_nil: false,
    });
}

fn walk_expr_for_var_uses(
    pass: &Pass<'_>,
    expr: &Expr,
    obj: ObjectId,
    var_pos: u32,
    in_loop: bool,
    uses: &mut StringsBuilderUses,
) {
    match expr {
        Expr::ParenExpr(p) => {
            if matches!(unparen_expr(expr), Expr::Ident(id) if ident_obj(pass, id) == Some(obj)) {
                record_rvalue_use(expr, uses);
            } else {
                walk_expr_for_var_uses(pass, &p.x, obj, var_pos, in_loop, uses);
            }
        }
        Expr::UnaryExpr(u) if u.op == Token::AND => {
            if expr_is_obj(pass, &u.x, obj) {
                uses.reject = true;
                return;
            }
            walk_expr_for_var_uses(pass, &u.x, obj, var_pos, in_loop, uses);
        }
        Expr::Ident(id) => {
            if ident_obj(pass, id) == Some(obj) {
                record_rvalue_use(expr, uses);
            }
        }
        Expr::CallExpr(c) => {
            walk_expr_for_var_uses(pass, &c.fun, obj, var_pos, in_loop, uses);
            for a in &c.args {
                walk_expr_for_var_uses(pass, a, obj, var_pos, in_loop, uses);
            }
        }
        Expr::SelectorExpr(s) => walk_expr_for_var_uses(pass, &s.x, obj, var_pos, in_loop, uses),
        Expr::IndexExpr(i) => {
            walk_expr_for_var_uses(pass, &i.x, obj, var_pos, in_loop, uses);
            walk_expr_for_var_uses(pass, &i.index, obj, var_pos, in_loop, uses);
        }
        Expr::SliceExpr(s) => {
            walk_expr_for_var_uses(pass, &s.x, obj, var_pos, in_loop, uses);
            if let Some(e) = &s.low {
                walk_expr_for_var_uses(pass, e, obj, var_pos, in_loop, uses);
            }
            if let Some(e) = &s.high {
                walk_expr_for_var_uses(pass, e, obj, var_pos, in_loop, uses);
            }
            if let Some(e) = &s.max {
                walk_expr_for_var_uses(pass, e, obj, var_pos, in_loop, uses);
            }
        }
        Expr::BinaryExpr(b) => {
            walk_expr_for_var_uses(pass, &b.x, obj, var_pos, in_loop, uses);
            walk_expr_for_var_uses(pass, &b.y, obj, var_pos, in_loop, uses);
        }
        Expr::StarExpr(s) => walk_expr_for_var_uses(pass, &s.x, obj, var_pos, in_loop, uses),
        Expr::UnaryExpr(u) => walk_expr_for_var_uses(pass, &u.x, obj, var_pos, in_loop, uses),
        Expr::KeyValueExpr(kv) => {
            walk_expr_for_var_uses(pass, &kv.key, obj, var_pos, in_loop, uses);
            walk_expr_for_var_uses(pass, &kv.value, obj, var_pos, in_loop, uses);
        }
        Expr::CompositeLit(c) => {
            if let Some(t) = &c.ty {
                walk_expr_for_var_uses(pass, t, obj, var_pos, in_loop, uses);
            }
            for e in &c.elts {
                walk_expr_for_var_uses(pass, e, obj, var_pos, in_loop, uses);
            }
        }
        Expr::FuncLit(f) => {
            for s in &f.body.list {
                walk_stmt_for_var_uses(pass, s, obj, var_pos, in_loop, uses);
            }
        }
        Expr::TypeAssertExpr(t) => {
            walk_expr_for_var_uses(pass, &t.x, obj, var_pos, in_loop, uses);
            if let Some(ty) = &t.ty {
                walk_expr_for_var_uses(pass, ty, obj, var_pos, in_loop, uses);
            }
        }
        Expr::IndexListExpr(i) => {
            walk_expr_for_var_uses(pass, &i.x, obj, var_pos, in_loop, uses);
            for idx in &i.indices {
                walk_expr_for_var_uses(pass, idx, obj, var_pos, in_loop, uses);
            }
        }
        _ => {}
    }
}

fn walk_stmt_for_var_uses(
    pass: &Pass<'_>,
    stmt: &Stmt,
    obj: ObjectId,
    var_pos: u32,
    in_loop: bool,
    uses: &mut StringsBuilderUses,
) {
    if uses.reject {
        return;
    }
    match stmt {
        Stmt::AssignStmt(assign) => {
            let lhs_is_ours = assign.lhs.len() == 1 && expr_is_obj(pass, &assign.lhs[0], obj);
            if lhs_is_ours {
                if assign.tok == Some(Token::DEFINE) {
                    // Declaration site of `obj` — not a later assignment.
                    return;
                }
                if assign.tok == Some(Token::AddAssign) {
                    if uses.seen_rvalue {
                        uses.reject = true;
                        return;
                    }
                    if in_loop {
                        uses.num_loop_assigns += 1;
                        if uses.first_loop_assign_pos == 0 {
                            uses.first_loop_assign_pos = assign.lhs[0].pos().0 as u32;
                            uses.first_loop_assign_end = assign
                                .rhs
                                .last()
                                .map(|e| e.end().0 as u32)
                                .unwrap_or(assign.tok_pos.0 as u32);
                        }
                    }
                    // s +=          expr  →  s.WriteString(expr)
                    uses.edits.push(TextEdit {
                        pos: assign.lhs[0].end().0 as u32,
                        end: assign.rhs[0].pos().0 as u32,
                        new_text: ".WriteString(".into(),
                        empty_non_nil: false,
                    });
                    let assign_end = assign
                        .rhs
                        .last()
                        .map(|e| e.end().0 as u32)
                        .unwrap_or(assign.tok_pos.0 as u32);
                    uses.post_edits.push(TextEdit {
                        pos: assign_end,
                        end: assign_end,
                        new_text: ")".into(),
                        empty_non_nil: false,
                    });
                    if assign.rhs.len() == 1 {
                        walk_expr_for_var_uses(pass, &assign.rhs[0], obj, var_pos, in_loop, uses);
                    }
                } else {
                    // Direct assignment of s after decl — reject.
                    uses.reject = true;
                }
                return;
            }
            for e in assign.lhs.iter().chain(assign.rhs.iter()) {
                walk_expr_for_var_uses(pass, e, obj, var_pos, in_loop, uses);
            }
        }
        Stmt::DeclStmt(ds) => {
            // Skip the defining ValueSpec for `obj`; still walk other inits.
            if let Decl::GenDecl(gd) = &ds.decl {
                for spec in &gd.specs {
                    if let Spec::ValueSpec(vs) = spec {
                        let defines_ours = vs.names.iter().any(|n| ident_obj(pass, n) == Some(obj));
                        if defines_ours {
                            continue;
                        }
                        for v in &vs.values {
                            walk_expr_for_var_uses(pass, v, obj, var_pos, in_loop, uses);
                        }
                    }
                }
            }
        }
        Stmt::ExprStmt(e) => walk_expr_for_var_uses(pass, &e.x, obj, var_pos, in_loop, uses),
        Stmt::ReturnStmt(r) => {
            for e in &r.results {
                walk_expr_for_var_uses(pass, e, obj, var_pos, in_loop, uses);
            }
        }
        Stmt::GoStmt(g) => {
            walk_expr_for_var_uses(pass, &g.call.fun, obj, var_pos, in_loop, uses);
            for a in &g.call.args {
                walk_expr_for_var_uses(pass, a, obj, var_pos, in_loop, uses);
            }
        }
        Stmt::DeferStmt(d) => {
            walk_expr_for_var_uses(pass, &d.call.fun, obj, var_pos, in_loop, uses);
            for a in &d.call.args {
                walk_expr_for_var_uses(pass, a, obj, var_pos, in_loop, uses);
            }
        }
        Stmt::SendStmt(s) => {
            walk_expr_for_var_uses(pass, &s.chan_, obj, var_pos, in_loop, uses);
            walk_expr_for_var_uses(pass, &s.value, obj, var_pos, in_loop, uses);
        }
        Stmt::IncDecStmt(i) => walk_expr_for_var_uses(pass, &i.x, obj, var_pos, in_loop, uses),
        Stmt::IfStmt(i) => {
            if let Some(init) = &i.init {
                walk_stmt_for_var_uses(pass, init, obj, var_pos, in_loop, uses);
            }
            walk_expr_for_var_uses(pass, &i.cond, obj, var_pos, in_loop, uses);
            for s in &i.body.list {
                walk_stmt_for_var_uses(pass, s, obj, var_pos, in_loop, uses);
            }
            if let Some(e) = &i.else_ {
                walk_stmt_for_var_uses(pass, e, obj, var_pos, in_loop, uses);
            }
        }
        Stmt::BlockStmt(b) => {
            for s in &b.list {
                walk_stmt_for_var_uses(pass, s, obj, var_pos, in_loop, uses);
            }
        }
        Stmt::ForStmt(f) => {
            let loop_now = in_loop || (f.for_.0 as u32) >= var_pos;
            if let Some(init) = &f.init {
                walk_stmt_for_var_uses(pass, init, obj, var_pos, loop_now, uses);
            }
            if let Some(cond) = &f.cond {
                walk_expr_for_var_uses(pass, cond, obj, var_pos, loop_now, uses);
            }
            if let Some(post) = &f.post {
                walk_stmt_for_var_uses(pass, post, obj, var_pos, loop_now, uses);
            }
            for s in &f.body.list {
                walk_stmt_for_var_uses(pass, s, obj, var_pos, loop_now, uses);
            }
        }
        Stmt::RangeStmt(r) => {
            let loop_now = in_loop || (r.for_.0 as u32) >= var_pos;
            walk_expr_for_var_uses(pass, &r.x, obj, var_pos, loop_now, uses);
            for s in &r.body.list {
                walk_stmt_for_var_uses(pass, s, obj, var_pos, loop_now, uses);
            }
        }
        Stmt::SwitchStmt(s) => {
            if let Some(init) = &s.init {
                walk_stmt_for_var_uses(pass, init, obj, var_pos, in_loop, uses);
            }
            if let Some(tag) = &s.tag {
                walk_expr_for_var_uses(pass, tag, obj, var_pos, in_loop, uses);
            }
            for c in &s.body.list {
                walk_stmt_for_var_uses(pass, c, obj, var_pos, in_loop, uses);
            }
        }
        Stmt::TypeSwitchStmt(s) => {
            if let Some(init) = &s.init {
                walk_stmt_for_var_uses(pass, init, obj, var_pos, in_loop, uses);
            }
            walk_stmt_for_var_uses(pass, &s.assign, obj, var_pos, in_loop, uses);
            for c in &s.body.list {
                walk_stmt_for_var_uses(pass, c, obj, var_pos, in_loop, uses);
            }
        }
        Stmt::CaseClause(c) => {
            for e in &c.list {
                walk_expr_for_var_uses(pass, e, obj, var_pos, in_loop, uses);
            }
            for s in &c.body {
                walk_stmt_for_var_uses(pass, s, obj, var_pos, in_loop, uses);
            }
        }
        Stmt::SelectStmt(s) => {
            for c in &s.body.list {
                walk_stmt_for_var_uses(pass, c, obj, var_pos, in_loop, uses);
            }
        }
        Stmt::CommClause(c) => {
            if let Some(comm) = &c.comm {
                walk_stmt_for_var_uses(pass, comm, obj, var_pos, in_loop, uses);
            }
            for s in &c.body {
                walk_stmt_for_var_uses(pass, s, obj, var_pos, in_loop, uses);
            }
        }
        Stmt::LabeledStmt(l) => {
            walk_stmt_for_var_uses(pass, &l.stmt, obj, var_pos, in_loop, uses);
        }
        _ => {}
    }
}

/// The declaration edits, with the `strings` import edits ahead of them.
///
/// Upstream computes the prefix at the same two points it appends the import
/// edits, so an aliased or shadowed `strings` reaches both the type name and
/// the import spec. Returns `None` when the import cannot be resolved — the
/// replacement names a package, so a fix without it would not compile.
fn build_stringsbuilder_decl_edits(
    pass: &Pass<'_>,
    file: &File,
    decl: &StringsBuilderDecl<'_>,
    var_name: &str,
    var_pos: u32,
) -> Option<Vec<TextEdit>> {
    let (prefix, import_edits) =
        refactor::add_import(pass, file, "strings", "strings", "Builder", var_pos)?;
    let prefix = prefix.as_str();
    let out = match decl {
        StringsBuilderDecl::Short { assign, empty_init } => {
            let assign_pos = assign.lhs[0].pos().0 as u32;
            let assign_end = assign
                .rhs
                .last()
                .map(|e| e.end().0 as u32)
                .unwrap_or(assign.tok_pos.0 as u32);
            if *empty_init {
                vec![TextEdit {
                    pos: assign_pos,
                    end: assign_end,
                    new_text: format!("var {var_name} {prefix}Builder"),
                    empty_non_nil: false,
                }]
            } else {
                vec![
                    TextEdit {
                        pos: assign_pos,
                        end: assign.rhs[0].pos().0 as u32,
                        new_text: format!(
                            "var {var_name} {prefix}Builder; {var_name}.WriteString("
                        ),
                        empty_non_nil: false,
                    },
                    TextEdit {
                        pos: assign_end,
                        end: assign_end,
                        new_text: ")".into(),
                        empty_non_nil: false,
                    },
                ]
            }
        }
        StringsBuilderDecl::Var { decl: gd, spec } => {
            let mut edits = Vec::new();
            let init = if let Some(ty) = &spec.ty {
                ty.end().0 as u32
            } else {
                spec.names[0].end().0 as u32
            };
            edits.push(TextEdit {
                pos: spec.names[0].end().0 as u32,
                end: init,
                new_text: format!(" {prefix}Builder"),
                empty_non_nil: false,
            });
            if !spec.values.is_empty() && !is_empty_string_expr(pass, &spec.values[0]) {
                let gd_end = if gd.rparen.is_valid() {
                    (gd.rparen.0 + 1) as u32
                } else {
                    spec.values[0].end().0 as u32
                };
                if gd.rparen.is_valid() {
                    edits.push(TextEdit {
                        pos: init,
                        end: init,
                        new_text: ")".into(),
                        empty_non_nil: false,
                    });
                    edits.push(TextEdit {
                        pos: spec.values[0].end().0 as u32,
                        end: gd_end,
                        new_text: String::new(),
                        empty_non_nil: false,
                    });
                }
                edits.push(TextEdit {
                    pos: init,
                    end: spec.values[0].pos().0 as u32,
                    new_text: format!("; {var_name}.WriteString("),
                    empty_non_nil: false,
                });
                edits.push(TextEdit {
                    pos: spec.values[0].end().0 as u32,
                    end: spec.values[0].end().0 as u32,
                    new_text: ")".into(),
                    empty_non_nil: false,
                });
            } else {
                // delete "= expr" — `{init, spec.End()}`, which upstream emits
                // even when there is no `= expr`: `var s string` gets an empty
                // edit at the end of the type, and golangci-lint's json shows
                // it.
                edits.push(TextEdit {
                    pos: init,
                    end: spec.values.last().map_or(init, |v| v.end().0 as u32),
                    new_text: String::new(),
                    empty_non_nil: false,
                });
            }
            edits
        }
    };
    Some(with_imports(&import_edits, out))
}

fn check_stringsbuilder(
    pass: &Pass<'_>,
    file: &File,
    add_assign_lhs: &[&Ident],
    pending: &mut Vec<Diagnostic>,
) {
    let pkg = pass.pkg().pkg_path.as_str();
    if pkg == "strings"
        || pkg.starts_with("strings/")
        || pkg == "runtime"
        || pkg.starts_with("runtime/")
    {
        return;
    }
    // `within(pass, "strings", "runtime")`: the two packages where the fix
    // would make an import cycle.
    //
    // And, since x/tools v0.50 (golangci-lint 2.14.0), no `_test.go` file at
    // all — "suggested fixes may increase verbosity, and performance doesn't
    // matter as much" (go.dev/issue/78613). Upstream asks per candidate, after
    // the overlap check, but every candidate here is in the same file, so the
    // answer is the same for all of them. v0.44 had no such gate, and an
    // earlier guff skip of test files with no reason recorded was removed for
    // missing beats' `summarizer_test.go:173`; this one is upstream's own.
    if pass
        .fset()
        .position(file.pos())
        .filename
        .ends_with("_test.go")
    {
        return;
    }

    // Candidates: local string vars on the LHS of some `+=` (collected by
    // `scan_file`).
    let mut candidates: HashSet<ObjectId> = HashSet::new();
    for id in add_assign_lhs {
        let Some(obj) = ident_obj(pass, id) else {
            continue;
        };
        if is_local_string_var(pass, obj) {
            candidates.insert(obj);
        }
    }

    let mut ordered: Vec<ObjectId> = candidates.into_iter().collect();
    if let Some(artifacts) = pass.pkg().type_artifacts.as_ref() {
        ordered.sort_by_key(|o| o.pos(&artifacts.objects));
    }

    let mut last_edit_end: Option<u32> = None;
    for obj in ordered {
        let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
            continue;
        };
        let var_pos = obj.pos(&artifacts.objects);
        let ObjectData::Var(v) = artifacts.objects.get(obj) else {
            continue;
        };
        let var_name = v.name().to_string();

        if let Some(end) = last_edit_end {
            if var_pos < end {
                continue; // overlapping fix span
            }
        }

        let Some(decl) = find_stringsbuilder_decl(pass, file, obj) else {
            continue;
        };
        // x/tools v0.53: declaring the Builder before the initializer would
        // shadow any reference to the outer object of the same name. An
        // empty string initializer is discarded, so its bindings do not
        // matter.
        if stringsbuilder_init_uses_outer(pass, &decl, &var_name, var_pos) {
            continue;
        }

        let mut uses = StringsBuilderUses {
            num_loop_assigns: 0,
            first_loop_assign_pos: 0,
            first_loop_assign_end: 0,
            seen_rvalue: false,
            reject: false,
            edits: Vec::new(),
            post_edits: Vec::new(),
        };

        // Walk the enclosing function body (or file decls) for uses.
        walk::inspect(NodeRef::File(file), |n| {
            let Some(n) = n else {
                return true;
            };
            match n {
                NodeRef::FuncDecl(fd) => {
                    if let Some(body) = &fd.body {
                        for s in &body.list {
                            walk_stmt_for_var_uses(pass, s, obj, var_pos, false, &mut uses);
                        }
                    }
                    false // don't descend via default; we handled body
                }
                NodeRef::FuncLit(_) => true, // handled via stmt walk when nested
                _ => true,
            }
        });

        if uses.reject || !uses.seen_rvalue || uses.num_loop_assigns == 0 {
            continue;
        }

        let Some(mut edits) =
            build_stringsbuilder_decl_edits(pass, file, &decl, &var_name, var_pos)
        else {
            continue;
        };
        edits.append(&mut uses.edits);
        edits.append(&mut uses.post_edits);

        // `lastEditEnd = edits[len(edits)-1].End` — the last edit appended (a
        // `)` closing the last `+=`), not the furthest one.
        last_edit_end = edits.last().map(|e| e.end);

        pending.push(Diagnostic {
            pos: uses.first_loop_assign_pos,
            end: uses.first_loop_assign_end,
            category: String::new(),
            message: "using string += string in a loop is inefficient".into(),
            suggested_fixes: vec![SuggestedFix {
                message: "Replace string += string with strings.Builder".into(),
                text_edits: edits,
            }],
            related: Vec::new(),
            url: String::new(),
            severity: String::new(),
            ..Diagnostic::default()
        });
    }
}

/// A std type with legacy `T.{Len,At}` iteration methods plus a newer `T.All`
/// iterator method. Port of upstream `stditeratorsTable`.
struct StdIterRow {
    pkgpath: &'static str,
    typename: &'static str,
    lenmethod: &'static str,
    atmethod: &'static str,
    itermethod: &'static str,
    elemname: &'static str,
    /// 1 => `for x`, 2 => `for _, x`.
    seqn: u8,
    /// Go version at which `itermethod` appeared in the stdlib.
    since: &'static str,
}

const STDITERATORS_TABLE: &[StdIterRow] = &[
    StdIterRow {
        pkgpath: "go/types",
        typename: "Interface",
        lenmethod: "NumEmbeddeds",
        atmethod: "EmbeddedType",
        itermethod: "EmbeddedTypes",
        elemname: "etyp",
        seqn: 1,
        since: "go1.24",
    },
    StdIterRow {
        pkgpath: "go/types",
        typename: "Interface",
        lenmethod: "NumExplicitMethods",
        atmethod: "ExplicitMethod",
        itermethod: "ExplicitMethods",
        elemname: "method",
        seqn: 1,
        since: "go1.24",
    },
    StdIterRow {
        pkgpath: "go/types",
        typename: "Interface",
        lenmethod: "NumMethods",
        atmethod: "Method",
        itermethod: "Methods",
        elemname: "method",
        seqn: 1,
        since: "go1.24",
    },
    StdIterRow {
        pkgpath: "go/types",
        typename: "MethodSet",
        lenmethod: "Len",
        atmethod: "At",
        itermethod: "Methods",
        elemname: "method",
        seqn: 1,
        since: "go1.24",
    },
    StdIterRow {
        pkgpath: "go/types",
        typename: "Named",
        lenmethod: "NumMethods",
        atmethod: "Method",
        itermethod: "Methods",
        elemname: "method",
        seqn: 1,
        since: "go1.24",
    },
    StdIterRow {
        pkgpath: "go/types",
        typename: "Scope",
        lenmethod: "NumChildren",
        atmethod: "Child",
        itermethod: "Children",
        elemname: "child",
        seqn: 1,
        since: "go1.24",
    },
    StdIterRow {
        pkgpath: "go/types",
        typename: "Struct",
        lenmethod: "NumFields",
        atmethod: "Field",
        itermethod: "Fields",
        elemname: "field",
        seqn: 1,
        since: "go1.24",
    },
    StdIterRow {
        pkgpath: "go/types",
        typename: "Tuple",
        lenmethod: "Len",
        atmethod: "At",
        itermethod: "Variables",
        elemname: "v",
        seqn: 1,
        since: "go1.24",
    },
    StdIterRow {
        pkgpath: "go/types",
        typename: "TypeList",
        lenmethod: "Len",
        atmethod: "At",
        itermethod: "Types",
        elemname: "t",
        seqn: 1,
        since: "go1.24",
    },
    StdIterRow {
        pkgpath: "go/types",
        typename: "TypeParamList",
        lenmethod: "Len",
        atmethod: "At",
        itermethod: "TypeParams",
        elemname: "tparam",
        seqn: 1,
        since: "go1.24",
    },
    StdIterRow {
        pkgpath: "go/types",
        typename: "Union",
        lenmethod: "Len",
        atmethod: "Term",
        itermethod: "Terms",
        elemname: "term",
        seqn: 1,
        since: "go1.24",
    },
    StdIterRow {
        pkgpath: "reflect",
        typename: "Type",
        lenmethod: "NumField",
        atmethod: "Field",
        itermethod: "Fields",
        elemname: "field",
        seqn: 1,
        since: "go1.26",
    },
    StdIterRow {
        pkgpath: "reflect",
        typename: "Type",
        lenmethod: "NumMethod",
        atmethod: "Method",
        itermethod: "Methods",
        elemname: "method",
        seqn: 1,
        since: "go1.26",
    },
    StdIterRow {
        pkgpath: "reflect",
        typename: "Type",
        lenmethod: "NumIn",
        atmethod: "In",
        itermethod: "Ins",
        elemname: "in",
        seqn: 1,
        since: "go1.26",
    },
    StdIterRow {
        pkgpath: "reflect",
        typename: "Type",
        lenmethod: "NumOut",
        atmethod: "Out",
        itermethod: "Outs",
        elemname: "out",
        seqn: 1,
        since: "go1.26",
    },
    StdIterRow {
        pkgpath: "reflect",
        typename: "Value",
        lenmethod: "NumField",
        atmethod: "Field",
        itermethod: "Fields",
        elemname: "field",
        seqn: 2,
        since: "go1.26",
    },
    StdIterRow {
        pkgpath: "reflect",
        typename: "Value",
        lenmethod: "NumMethod",
        atmethod: "Method",
        itermethod: "Methods",
        elemname: "method",
        seqn: 2,
        since: "go1.26",
    },
];

/// Resolves the package path and type name of a (possibly pointer-to) named type.
fn named_type_pkg_and_name(pass: &Pass<'_>, typ: TypeId) -> Option<(String, String)> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let typ = unalias_readonly(&artifacts.types, typ);
    let typ = if matches!(artifacts.types.get(typ), TypeData::Pointer(_)) {
        unalias_readonly(&artifacts.types, pointer_elem(&artifacts.types, typ))
    } else {
        typ
    };
    let TypeData::Named(_) = artifacts.types.get(typ) else {
        return None;
    };
    let obj = named_obj(&artifacts.types, typ);
    let name = obj.name(&artifacts.objects).to_string();
    let pkg_id = obj.pkg(&artifacts.objects)?;
    let path = artifacts.packages.get(pkg_id).path().to_string();
    Some((path, name))
}

/// Finds the table row whose type matches `recv` and whose `lenmethod` matches
/// the selector name of the `x.Len()` call.
fn stditerators_row_for(
    pass: &Pass<'_>,
    recv: &Expr,
    method_name: &str,
) -> Option<&'static StdIterRow> {
    let typ = type_of(pass, recv)?;
    let (path, name) = named_type_pkg_and_name(pass, typ)?;
    STDITERATORS_TABLE
        .iter()
        .find(|r| r.pkgpath == path && r.typename == name && r.lenmethod == method_name)
}

/// Verifies that every use of `loop_var` inside `body` is the sole argument of
/// an `recv.At(loop_var)` call, and returns the edits replacing each such call
/// with `elem`. Returns `None` when a use escapes that pattern, when the body
/// has no such call at all, or when, at some call, `elem` resolves to an
/// object declared after the index variable other than `elem_var` (upstream:
/// `lookup(info, curAtCall, elem)`; "shadowing of fresh name at use").
fn stditerators_at_edits(
    pass: &Pass<'_>,
    body: &BlockStmt,
    recv: &Expr,
    loop_var: ObjectId,
    atmethod: &str,
    elem: &str,
    elem_var: Option<ObjectId>,
) -> Option<Vec<TextEdit>> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let pkg_scope = artifacts.packages.get(artifacts.type_pkg).scope();
    let index_pos = loop_var.pos(&artifacts.objects);
    let mut at_edits: Vec<TextEdit> = Vec::new();
    let mut allowed: HashSet<u32> = HashSet::new();
    let mut uses: Vec<u32> = Vec::new();
    let mut shadowed = false;

    walk::inspect(NodeRef::BlockStmt(body), |n| {
        let Some(n) = n else {
            return true;
        };
        match n {
            NodeRef::CallExpr(call) => {
                if let Expr::SelectorExpr(sel) = unparen_expr(&call.fun) {
                    if sel.sel.name == atmethod && call.args.len() == 1 && exprs_equal(&sel.x, recv)
                    {
                        if let Expr::Ident(arg) = &call.args[0] {
                            if ident_obj(pass, arg) == Some(loop_var) {
                                allowed.insert(arg.id);
                                let call_pos = call.fun.pos().0 as u32;
                                let at = guff_types::scope::innermost(&artifacts.scopes, pkg_scope, call_pos)
                                    .unwrap_or(pkg_scope);
                                if let Some((_, obj)) = guff_types::scope::lookup_parent(
                                    &artifacts.scopes,
                                    &artifacts.objects,
                                    at,
                                    elem,
                                    call_pos,
                                ) {
                                    if Some(obj) != elem_var && obj.pos(&artifacts.objects) > index_pos {
                                        shadowed = true;
                                    }
                                }
                                at_edits.push(TextEdit {
                                    pos: call.fun.pos().0 as u32,
                                    end: call.rparen.0 as u32 + 1,
                                    new_text: elem.to_string(),
                                    empty_non_nil: false,
                                });
                            }
                        }
                    }
                }
            }
            NodeRef::Ident(id) => {
                if ident_obj(pass, id) == Some(loop_var) {
                    uses.push(id.id);
                }
            }
            _ => {}
        }
        true
    });

    if shadowed {
        return None;
    }
    if uses.iter().any(|u| !allowed.contains(u)) {
        return None;
    }
    // x/tools v0.52: no x.At(i) in the body means the new loop variable
    // would be unused and the fix would not compile; upstream does not
    // report the loop at all (both the for and the range pattern).
    if at_edits.is_empty() {
        return None;
    }
    Some(at_edits)
}

/// stditerators' `chooseName(curBody, x, i)`: if the body's first statement
/// is `e := x.At(i)`, or an `if e := x.At(i); …` whose init is, prefer `e` and
/// return its var too (the fix then leaves a redundant `e := e`, as upstream
/// does). Otherwise `freshName(info, index, info.Scopes[loop], loop.Pos(),
/// curBody, curBody, NoPos, row.elemname)`.
fn stditerators_choose_name(
    pass: &Pass<'_>,
    body: &BlockStmt,
    recv: &Expr,
    loop_var: ObjectId,
    atmethod: &str,
    elemname: &str,
    loop_pos: u32,
    loop_scope_pos: u32,
) -> (String, Option<ObjectId>) {
    let is_var_assign = |stmt: &Stmt| -> Option<(String, ObjectId)> {
        let Stmt::AssignStmt(a) = stmt else { return None };
        if a.tok != Some(Token::DEFINE) || a.lhs.len() != 1 || a.rhs.len() != 1 {
            return None;
        }
        let Expr::Ident(lhs) = &a.lhs[0] else { return None };
        let Expr::CallExpr(call) = &a.rhs[0] else { return None };
        let Expr::SelectorExpr(sel) = unparen_expr(&call.fun) else { return None };
        if sel.sel.name != atmethod || call.args.len() != 1 || !exprs_equal(&sel.x, recv) {
            return None;
        }
        let Expr::Ident(arg) = &call.args[0] else { return None };
        if pass.types_info()?.uses.get(&arg.id) != Some(&loop_var) {
            return None;
        }
        let v = pass.types_info()?.defs.get(&lhs.id).copied().flatten()?;
        Some((lhs.name.clone(), v))
    };
    if let Some(first) = body.list.first() {
        if let Some((name, v)) = is_var_assign(first) {
            return (name, Some(v));
        }
        if let Stmt::IfStmt(ifs) = first {
            if let Some((name, v)) = ifs.init.as_deref().and_then(is_var_assign) {
                return (name, Some(v));
            }
        }
    }
    let lbrace = body.lbrace.0 as u32;
    let name = modernize_fresh_name(
        pass,
        lbrace,
        (lbrace, body.rbrace.0 as u32 + 1),
        loop_scope_pos,
        loop_pos,
        elemname,
    );
    (name, None)
}

fn stditerators_message(row: &StdIterRow) -> String {
    // Upstream message text (note: "can simplified", preserved for parity).
    format!(
        "{}/{} loop can simplified using {}.{} iteration",
        row.lenmethod, row.atmethod, row.typename, row.itermethod
    )
}

fn stditerators_fix_message(row: &StdIterRow) -> String {
    format!(
        "Replace {}/{} loop with {}.{} iteration",
        row.lenmethod, row.atmethod, row.typename, row.itermethod
    )
}

/// Pattern 1: `for i := 0; i < x.Len(); i++ { use(x.At(i)) }`.
fn check_stditerators_for(pass: &Pass<'_>, for_stmt: &ForStmt, pending: &mut Vec<Diagnostic>) {
    let Some(Stmt::AssignStmt(init)) = for_stmt.init.as_deref() else {
        return;
    };
    if init.tok != Some(Token::DEFINE) || init.lhs.len() != 1 || init.rhs.len() != 1 {
        return;
    }
    let Some(index_name) = ident_name(&init.lhs[0]) else {
        return;
    };
    if !code::is_integer_constant(pass, &init.rhs[0], 0) {
        return;
    }
    let Some(Expr::BinaryExpr(cmp)) = for_stmt.cond.as_ref() else {
        return;
    };
    if cmp.op != Token::LSS || ident_name(&cmp.x) != Some(index_name) {
        return;
    }
    let Expr::Ident(cmp_x) = cmp.x.as_ref() else {
        return;
    };
    let Expr::CallExpr(len_call) = cmp.y.as_ref() else {
        return;
    };
    if !len_call.args.is_empty() {
        return;
    }
    let Expr::SelectorExpr(len_sel) = unparen_expr(&len_call.fun) else {
        return;
    };
    let Some(post) = for_stmt.post.as_deref() else {
        return;
    };
    if !is_simple_inc(post, index_name) {
        return;
    }

    let recv = &len_sel.x;
    let Some(row) = stditerators_row_for(pass, recv, &len_sel.sel.name) else {
        return;
    };
    if pass.pkg().pkg_path == row.pkgpath {
        return; // don't rewrite within the defining package
    }
    let pos = for_stmt.for_.0 as u32;
    if !go_at_least(pass, pos, row.since) {
        return;
    }
    let Some(loop_var) = ident_obj(pass, cmp_x) else {
        return;
    };
    let (elem, elem_var) = stditerators_choose_name(
        pass,
        &for_stmt.body,
        recv,
        loop_var,
        row.atmethod,
        row.elemname,
        pos,
        init.lhs[0].pos().0 as u32,
    );
    let elem = elem.as_str();
    let Some(mut at_edits) =
        stditerators_at_edits(pass, &for_stmt.body, recv, loop_var, row.atmethod, elem, elem_var)
    else {
        return;
    };

    let elem_prefix = if row.seqn == 2 { "_, " } else { "" };
    let mut edits = vec![
        TextEdit {
            pos: init.lhs[0].pos().0 as u32,
            end: init.lhs[0].end().0 as u32,
            new_text: format!("{elem_prefix}{elem}"),
            empty_non_nil: false,
        },
        TextEdit {
            pos: init.rhs[0].pos().0 as u32,
            end: cmp.y.pos().0 as u32,
            new_text: "range ".into(),
            empty_non_nil: false,
        },
        TextEdit {
            pos: len_sel.sel.pos().0 as u32,
            end: len_sel.sel.end().0 as u32,
            new_text: row.itermethod.into(),
            empty_non_nil: false,
        },
        TextEdit {
            pos: len_call.rparen.0 as u32 + 1,
            end: post.end().0 as u32,
            new_text: String::new(),
            empty_non_nil: false,
        },
    ];
    edits.append(&mut at_edits);

    pending.push(Diagnostic {
        pos,
        end: post.end().0 as u32,
        category: "stditerators".into(),
        message: stditerators_message(row),
        suggested_fixes: vec![SuggestedFix {
            message: stditerators_fix_message(row),
            text_edits: edits,
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

/// Pattern 2: `for i := range x.Len() { use(x.At(i)) }`.
fn check_stditerators_range(
    pass: &Pass<'_>,
    range_stmt: &RangeStmt,
    pending: &mut Vec<Diagnostic>,
) {
    if range_stmt.tok != Some(Token::DEFINE) || range_stmt.value.is_some() {
        return;
    }
    let Some(key) = range_stmt.key.as_ref() else {
        return;
    };
    let Expr::Ident(key_id) = key else {
        return;
    };
    let Expr::CallExpr(len_call) = &range_stmt.x else {
        return;
    };
    if !len_call.args.is_empty() {
        return;
    }
    let Expr::SelectorExpr(len_sel) = unparen_expr(&len_call.fun) else {
        return;
    };

    let recv = &len_sel.x;
    let Some(row) = stditerators_row_for(pass, recv, &len_sel.sel.name) else {
        return;
    };
    if pass.pkg().pkg_path == row.pkgpath {
        return;
    }
    if !go_at_least(pass, range_stmt.for_.0 as u32, row.since) {
        return;
    }
    let Some(loop_var) = ident_obj(pass, key_id) else {
        return;
    };
    let (elem, elem_var) = stditerators_choose_name(
        pass,
        &range_stmt.body,
        recv,
        loop_var,
        row.atmethod,
        row.elemname,
        range_stmt.for_.0 as u32,
        key.pos().0 as u32,
    );
    let elem = elem.as_str();
    let Some(mut at_edits) =
        stditerators_at_edits(pass, &range_stmt.body, recv, loop_var, row.atmethod, elem, elem_var)
    else {
        return;
    };

    let elem_prefix = if row.seqn == 2 { "_, " } else { "" };
    let mut edits = vec![
        TextEdit {
            pos: key.pos().0 as u32,
            end: key.end().0 as u32,
            new_text: format!("{elem_prefix}{elem}"),
            empty_non_nil: false,
        },
        TextEdit {
            pos: len_sel.sel.pos().0 as u32,
            end: len_sel.sel.end().0 as u32,
            new_text: row.itermethod.into(),
            empty_non_nil: false,
        },
    ];
    edits.append(&mut at_edits);

    pending.push(Diagnostic {
        pos: range_stmt.range_.0 as u32,
        end: range_stmt.x.end().0 as u32,
        category: "stditerators".into(),
        message: stditerators_message(row),
        suggested_fixes: vec![SuggestedFix {
            message: stditerators_fix_message(row),
            text_edits: edits,
        }],
        related: Vec::new(),
        url: String::new(),
        severity: String::new(),
        ..Diagnostic::default()
    });
}

/// sync/atomic funcs rewritten by `atomictypes` (Go 1.19+, And/Or Go 1.23+).
const SYNC_ATOMIC_FUNCS: &[&str] = &[
    "AddInt32",
    "AddInt64",
    "AddUint32",
    "AddUint64",
    "AddUintptr",
    "CompareAndSwapInt32",
    "CompareAndSwapInt64",
    "CompareAndSwapUint32",
    "CompareAndSwapUint64",
    "CompareAndSwapUintptr",
    "LoadInt32",
    "LoadInt64",
    "LoadUint32",
    "LoadUint64",
    "LoadUintptr",
    "StoreInt32",
    "StoreInt64",
    "StoreUint32",
    "StoreUint64",
    "StoreUintptr",
    "SwapInt32",
    "SwapInt64",
    "SwapUint32",
    "SwapUint64",
    "SwapUintptr",
    "AndInt32",
    "AndInt64",
    "AndUint32",
    "AndUint64",
    "AndUintptr",
    "OrInt32",
    "OrInt64",
    "OrUint32",
    "OrUint64",
    "OrUintptr",
];

fn atomic_type_name(under: &str) -> Option<&'static str> {
    match under {
        "int32" => Some("Int32"),
        "int64" => Some("Int64"),
        "uint32" => Some("Uint32"),
        "uint64" => Some("Uint64"),
        "uintptr" => Some("Uintptr"),
        _ => None,
    }
}

fn sync_atomic_func_name(pass: &Pass<'_>, call: &CallExpr) -> Option<String> {
    let name = code::call_name(pass, &call.fun)?;
    let short = name.strip_prefix("sync/atomic.")?;
    if SYNC_ATOMIC_FUNCS.contains(&short) {
        Some(short.to_string())
    } else {
        None
    }
}

/// Resolve `atomic.F(&v)` / `atomic.F(&recv.field)` to the addressed var and
/// the l-value expression (`v` or `recv.field`).
fn var_from_atomic_addr<'a>(
    pass: &Pass<'_>,
    arg: &'a Expr,
) -> Option<(ObjectId, &'a Expr)> {
    let Expr::UnaryExpr(u) = unparen_expr(arg) else {
        return None;
    };
    if u.op != Token::AND {
        return None;
    }
    match u.x.as_ref() {
        Expr::Ident(id) => {
            let obj = ident_obj(pass, id)?;
            Some((obj, u.x.as_ref()))
        }
        Expr::SelectorExpr(sel) => {
            let info = pass.types_info()?;
            let obj = if let Some(seln) = info.selections.get(&sel.id) {
                seln.obj()
            } else {
                ident_obj(pass, &sel.sel)?
            };
            let artifacts = pass.pkg().type_artifacts.as_ref()?;
            if !matches!(artifacts.objects.get(obj), ObjectData::Var(_)) {
                return None;
            }
            Some((obj, u.x.as_ref()))
        }
        _ => None,
    }
}

fn atomictypes_skip_kind(pass: &Pass<'_>, obj: ObjectId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return true;
    };
    if obj.exported(&artifacts.objects) {
        return true;
    }
    let ObjectData::Var(v) = artifacts.objects.get(obj) else {
        return true;
    };
    matches!(
        v.kind(),
        VarKind::Recv | VarKind::Param | VarKind::Result
    )
}

/// Upstream's `isLocal`: the object's scope is four levels deep or more, which
/// is to say it was declared inside a function. Receivers, parameters and
/// results qualify there too, but [`atomictypes_skip_kind`] has already dropped
/// those, so the survivors split cleanly into `Local` and everything else.
fn atomictypes_is_local(pass: &Pass<'_>, obj: ObjectId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let ObjectData::Var(v) = artifacts.objects.get(obj) else {
        return false;
    };
    matches!(v.kind(), VarKind::Local)
}

struct AtomicCand<'a> {
    func_name: String,
    sites: Vec<(&'a CallExpr, &'a Expr)>,
}

enum AtomicDecl<'a> {
    Var {
        name: &'a guff::ast::Ident,
        ty: &'a Expr,
    },
    Field {
        name: &'a guff::ast::Ident,
        ty: &'a Expr,
    },
}

fn find_atomictypes_decl<'a>(
    pass: &'a Pass<'_>,
    obj: ObjectId,
) -> Option<AtomicDecl<'a>> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let ObjectData::Var(v) = artifacts.objects.get(obj) else {
        return None;
    };
    let is_field = v.is_field();
    let field_name = v.name().to_string();

    let mut found = None;
    for file in pass.files() {
        if is_field {
            walk::inspect(NodeRef::File(file), |n| {
                let Some(n) = n else {
                    return true;
                };
                let NodeRef::TypeSpec(ts) = n else {
                    return true;
                };
                let Expr::StructType(st) = &ts.ty else {
                    return true;
                };
                let Some(type_obj) = ident_obj(pass, &ts.name) else {
                    return true;
                };
                let Some(typ) = type_obj.typ(&artifacts.objects) else {
                    return true;
                };
                let typ = unalias_readonly(&artifacts.types, typ);
                let under = typ.underlying(&artifacts.types);
                let nfields = guff_types::r#struct::struct_num_fields(&artifacts.types, under);
                let mut matched = false;
                for i in 0..nfields {
                    if guff_types::r#struct::struct_field(&artifacts.types, under, i) == obj {
                        matched = true;
                        break;
                    }
                }
                if !matched {
                    return true;
                }
                for field in &st.fields.list {
                    if field.names.len() == 1
                        && field.names[0].name == field_name
                        && field.ty.is_some()
                    {
                        found = Some(AtomicDecl::Field {
                            name: &field.names[0],
                            ty: field.ty.as_ref().unwrap(),
                        });
                        return false;
                    }
                }
                true
            });
        } else {
            walk::inspect(NodeRef::File(file), |n| {
                let Some(n) = n else {
                    return true;
                };
                if let NodeRef::ValueSpec(spec) = n {
                    if spec.names.len() == 1
                        && spec.values.is_empty()
                        && spec.ty.is_some()
                        && ident_obj(pass, &spec.names[0]) == Some(obj)
                    {
                        found = Some(AtomicDecl::Var {
                            name: &spec.names[0],
                            ty: spec.ty.as_ref().unwrap(),
                        });
                        return false;
                    }
                }
                true
            });
        }
        if found.is_some() {
            break;
        }
    }
    found
}

fn atomictypes_has_kv_key_use(pass: &Pass<'_>, obj: ObjectId) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let ObjectData::Var(v) = artifacts.objects.get(obj) else {
        return false;
    };
    if !v.is_field() {
        return false;
    }
    let field_name = v.name().to_string();
    let mut hit = false;
    for file in pass.files() {
        walk::inspect(NodeRef::File(file), |n| {
            let Some(n) = n else {
                return true;
            };
            let NodeRef::CompositeLit(lit) = n else {
                return true;
            };
            let Some(info) = pass.types_info() else {
                return true;
            };
            let Some(tav) = info.types.get(&lit.id) else {
                return true;
            };
            // `[]*T{{f: 1}}` elides `&T` — the literal's own type is `*T`, and
            // the field it names still belongs to `T`. Upstream never asks what
            // type the literal has (it walks the *uses of the field object* and
            // rejects any whose parent edge is a KeyValueExpr key), so a
            // pointer here must not end the search. coredns
            // `plugin/errors/errors_test.go` is `[]*pattern{{count: 4, …}}`,
            // and leaving it unpeeled made `count` look like a clean candidate.
            let typ = unalias_readonly(&artifacts.types, tav.typ);
            let mut under = typ.underlying(&artifacts.types);
            if let TypeData::Pointer(p) = artifacts.types.get(under) {
                let elem = unalias_readonly(&artifacts.types, p.elem());
                under = elem.underlying(&artifacts.types);
            }
            if !matches!(artifacts.types.get(under), TypeData::Struct(_)) {
                return true;
            }
            let nfields = guff_types::r#struct::struct_num_fields(&artifacts.types, under);
            let mut owns = false;
            for i in 0..nfields {
                if guff_types::r#struct::struct_field(&artifacts.types, under, i) == obj {
                    owns = true;
                    break;
                }
            }
            if !owns {
                return true;
            }
            for elt in &lit.elts {
                if let Expr::KeyValueExpr(kv) = elt {
                    if let Expr::Ident(id) = kv.key.as_ref() {
                        if id.name == field_name {
                            hit = true;
                        }
                    }
                }
            }
            true
        });
        if hit {
            break;
        }
    }
    hit
}

fn atomictypes_obj_pos(pass: &Pass<'_>, obj: ObjectId) -> u32 {
    pass.pkg().type_artifacts.as_ref().map_or(0, |a| obj.pos(&a.objects))
}

fn atomictypes_use_count(pass: &Pass<'_>, obj: ObjectId) -> usize {
    let Some(info) = pass.types_info() else {
        return 0;
    };
    info.uses.values().filter(|&&o| o == obj).count()
}

fn underlying_basic_name(pass: &Pass<'_>, typ: TypeId) -> Option<String> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let typ = unalias_readonly(&artifacts.types, typ);
    let under = typ.underlying(&artifacts.types);
    match artifacts.types.get(under) {
        TypeData::Basic(b) => Some(b.name().to_string()),
        _ => None,
    }
}

/// Port of modernize `atomictypes`: rewrite `sync/atomic` funcs + basic vars
/// into typed `atomic.Int32` (etc.) wrappers.
/// Every field of a struct type built by an unkeyed composite literal
/// (`T{1}`, or `{1}` with the type elided), through one pointer.
fn atomictypes_unkeyed_fields(pass: &Pass<'_>) -> HashSet<ObjectId> {
    let mut out = HashSet::new();
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return out;
    };
    let types = &artifacts.types;
    for file in pass.files() {
        walk::preorder(NodeRef::File(file), |n| {
            if let NodeRef::CompositeLit(lit) = n {
                if lit.elts.first().is_some_and(|e| !matches!(e, Expr::KeyValueExpr(_))) {
                    if let Some(tv) = info.types.get(&lit.id) {
                        let mut ty = unalias_readonly(types, tv.typ);
                        if let TypeData::Pointer(p) = types.get(ty.underlying(types)) {
                            ty = p.elem();
                        }
                        if let TypeData::Struct(st) = types.get(ty.underlying(types)) {
                            out.extend((0..st.num_fields()).map(|i| st.field(i)));
                        }
                    }
                }
            }
            true
        });
    }
    out
}

fn check_atomictypes(pass: &Pass<'_>, pending: &mut Vec<Diagnostic>) {
    let mut cands: HashMap<ObjectId, AtomicCand<'_>> = HashMap::new();
    // Upstream returns early unless the package imports "sync/atomic"; a call
    // to one of its functions can only be in a file that does.
    for file in pass.files().iter().filter(|f| file_imports_any(f, &["sync/atomic"])) {
        walk::inspect(NodeRef::File(file), |n| {
            let Some(n) = n else {
                return true;
            };
            let NodeRef::CallExpr(call) = n else {
                return true;
            };
            let Some(func_name) = sync_atomic_func_name(pass, call) else {
                return true;
            };
            if call.args.is_empty() {
                return true;
            }
            let Some((obj, vexpr)) = var_from_atomic_addr(pass, &call.args[0]) else {
                return true;
            };
            if atomictypes_skip_kind(pass, obj) {
                return true;
            }
            let entry = cands.entry(obj).or_insert_with(|| AtomicCand {
                func_name: func_name.clone(),
                sites: Vec::new(),
            });
            entry.sites.push((call, vexpr));
            true
        });
    }
    if cands.is_empty() {
        return;
    }

    // Upstream: `if !isLocal(v) && len(pass.IgnoredFiles) > 0 { continue }`.
    // A package-level var or a struct field can be used from a file the build
    // constraints excluded, which the analyzer cannot see, so the rewrite it
    // would propose might not compile there. A local var cannot be, so it is
    // reported either way.
    //
    // coredns's `plugin/forward` and `plugin/grpc` each carry a
    // `//go:build gofuzz` file, which is what makes their `robin uint32`
    // fields silent upstream and reported here.
    let package_has_ignored_files = !pass.pkg().ignored_files.is_empty();
    // x/tools v0.50: a field of a struct some unkeyed composite literal
    // builds keeps its type — its positional element may not be assignable to
    // the atomic type. Such a literal names no field, so the field's uses
    // never show it.
    let unkeyed_fields = atomictypes_unkeyed_fields(pass);
    // `for v, funcName := range vars`, a map: in source order here.
    let mut cands: Vec<(ObjectId, AtomicCand<'_>)> = cands.into_iter().collect();
    cands.sort_by_cached_key(|(obj, _)| atomictypes_obj_pos(pass, *obj));
    for (obj, cand) in cands {
        if unkeyed_fields.contains(&obj) {
            continue;
        }
        if package_has_ignored_files && !atomictypes_is_local(pass, obj) {
            continue;
        }
        if atomictypes_has_kv_key_use(pass, obj) {
            continue;
        }
        let use_count = atomictypes_use_count(pass, obj);
        if use_count != cand.sites.len() {
            continue;
        }
        let Some(decl) = find_atomictypes_decl(pass, obj) else {
            continue;
        };
        let (name_ident, ty_expr) = match &decl {
            AtomicDecl::Var { name, ty } | AtomicDecl::Field { name, ty } => (*name, *ty),
        };
        let Some(old_ty) = type_of(pass, ty_expr) else {
            continue;
        };
        let Some(under_name) = underlying_basic_name(pass, old_ty) else {
            continue;
        };
        let Some(new_type) = atomic_type_name(&under_name) else {
            continue;
        };

        let needs_123 = cand.func_name.starts_with("And") || cand.func_name.starts_with("Or");
        let pos = name_ident.pos().0 as u32;
        if needs_123 {
            if !go_at_least(pass, pos, "go1.23") {
                continue;
            }
        } else if !go_at_least(pass, pos, "go1.19") {
            continue;
        }

        // The prefix comes from the *declaration's* file, not from the alias
        // the call site happened to use: a file that spells the package
        // `myatomic` still gets `var x atomic.Int32` when the declaring file
        // imports it plainly. The import edits matter for the same reason —
        // after the fix the need for `sync/atomic` moves from the use to the
        // declaration, which may be in a file that did not import it.
        let Some(decl_file) = refactor::enclosing_file(pass, pos) else {
            continue;
        };
        let Some((prefix, import_edits)) =
            refactor::add_import(pass, decl_file, "atomic", "sync/atomic", "", pos)
        else {
            continue;
        };
        let mut edits = vec![TextEdit {
            pos: ty_expr.pos().0 as u32,
            end: ty_expr.end().0 as u32,
            new_text: format!("{prefix}{new_type}"),
            empty_non_nil: false,
        }];

        for (call, vexpr) in &cand.sites {
            let Some(fn_name) = sync_atomic_func_name(pass, call) else {
                continue;
            };
            let Some(verb) = fn_name.strip_suffix(new_type) else {
                // Mismatched atomic width vs declared type — skip whole var.
                edits.clear();
                break;
            };
            let after = if call.args.len() > 1 {
                call.args[1].pos().0 as u32
            } else {
                vexpr.end().0 as u32
            };
            edits.push(TextEdit {
                pos: call.pos().0 as u32,
                end: vexpr.pos().0 as u32,
                new_text: String::new(),
                empty_non_nil: false,
            });
            edits.push(TextEdit {
                pos: vexpr.end().0 as u32,
                end: after,
                new_text: format!(".{verb}("),
                empty_non_nil: false,
            });
        }
        if edits.len() <= 1 {
            continue;
        }
        let edits = with_imports(&import_edits, edits);

        let var_name = name_ident.name.as_str();
        pending.push(Diagnostic {
            pos,
            end: ty_expr.end().0 as u32,
            category: String::new(),
            message: format!(
                "var {var_name} {under_name} may be simplified using atomic.{new_type}"
            ),
            suggested_fixes: vec![SuggestedFix {
                message: format!("Replace {under_name} by atomic.{new_type}"),
                text_edits: edits,
            }],
            related: Vec::new(),
            url: String::new(),
            severity: String::new(),
            ..Diagnostic::default()
        });
    }
}

// ---------------------------------------------------------------------------
// embedlit — x/tools v0.52 `modernize/embedlit.go`
//
// Go 1.27 lets a struct literal name a promoted field directly. Two patterns:
// A (`embedlitUnnest`) drops a redundant embedded-field literal,
// `T{U: U{f: v}}` → `T{f: v}`; B (`embedlitCombine`) moves the field
// assignments that immediately follow a literal into it,
// `t := T{…}; t.x = v` → `t := T{…, x: v}`. Upstream runs B on a literal only
// when A reported nothing for it ("only apply edits from one pattern at a
// time").

/// Go's `LookupFieldOrMethod` triple: `(obj, index, indirect)`. An ambiguous
/// selector is `(nil, index, false)` — the index of the collision — which
/// matters to `embedlitCombine`, whose literal keys only need a non-empty path.
type GoLookup = (Option<ObjectId>, Vec<i32>, bool);

struct Embedlit<'p, 'a> {
    pass: &'p Pass<'a>,
    file: &'p File,
    types: &'p guff_types::arena::TypeArena,
    objects: &'p guff_types::arena::ObjectArena,
    packages: &'p guff_types::arena::PackageArena,
    type_pkg: guff_types::arena::PackageId,
    /// `lookup_field_or_method` needs a mutable type arena; cloned on first use.
    scratch: Option<guff_types::arena::TypeArena>,
    /// The file's comments (the production load parses without them).
    comments: Option<Vec<CommentGroup>>,
}

impl<'p, 'a> Embedlit<'p, 'a> {
    fn lookup(&mut self, t: TypeId, pkg: Option<guff_types::arena::PackageId>, name: &str) -> GoLookup {
        let (base, objects, packages) = (self.types, self.objects, self.packages);
        let types = self.scratch.get_or_insert_with(|| base.clone());
        match guff_types::lookup::lookup_field_or_method(
            types,
            objects,
            packages,
            t,
            true,
            pkg,
            name,
        ) {
            guff_types::lookup::LookupResult::Found { obj, index, indirect } => (Some(obj), index, indirect),
            guff_types::lookup::LookupResult::Ambiguous { index } => (None, index, false),
            guff_types::lookup::LookupResult::PtrRecvRequired => (None, Vec::new(), true),
            guff_types::lookup::LookupResult::NotFound => (None, Vec::new(), false),
        }
    }

    fn lit_type(&self, lit: &CompositeLit) -> Option<TypeId> {
        self.pass.types_info()?.types.get(&lit.id).map(|tav| tav.typ)
    }

    /// `Some(embedded)` when `obj` is a struct field.
    fn field_var(&self, obj: ObjectId) -> Option<bool> {
        match self.objects.get(obj) {
            ObjectData::Var(v) if v.is_field() => Some(v.embedded()),
            _ => None,
        }
    }

    /// Upstream `keyedField`: the field object a literal key names.
    fn keyed_field(&self, kv: &KeyValueExpr) -> Option<ObjectId> {
        let Expr::Ident(k) = &*kv.key else {
            return None;
        };
        let obj = code::object_of(self.pass, k)?;
        self.field_var(obj).map(|_| obj)
    }

    /// Upstream `astutil.Comments(file, start, end)` is non-empty: some comment
    /// with `End() >= start` and `Pos() <= end` — both ends inclusive, so a
    /// comment touching the range counts.
    fn has_comments(&mut self, start: Pos, end: Pos) -> bool {
        let (pass, file) = (self.pass, self.file);
        let groups = self
            .comments
            .get_or_insert_with(|| guff_analysis::comments::file_comments(pass, file));
        groups
            .iter()
            .flat_map(|g| g.list.iter())
            .any(|c| c.end() >= start && c.pos() <= end)
    }

    /// Upstream `isEmbeddedFieldLit`.
    fn embedded_field_lit<'n>(&mut self, top: TypeId, kv: &'n KeyValueExpr) -> Option<&'n CompositeLit> {
        let obj = self.keyed_field(kv)?;
        if !self.field_var(obj)? {
            return None;
        }
        let Expr::CompositeLit(lit) = &*kv.value else {
            return None;
        };
        if lit.elts.is_empty() {
            return None;
        }
        for elt in &lit.elts {
            let Expr::KeyValueExpr(kv) = elt else {
                return None;
            };
            let obj = self.keyed_field(kv)?;
            let Expr::Ident(k) = &*kv.key else {
                return None;
            };
            let pkg = obj.pkg(self.objects);
            let (parent, _, _) = self.lookup(top, pkg, &k.name);
            if parent != Some(obj) {
                return None;
            }
        }
        Some(lit)
    }

    /// Pattern A for one outermost literal; returns whether it reported.
    fn unnest(&mut self, lit: &CompositeLit, out: &mut Vec<Diagnostic>) -> bool {
        let Some(top) = self.lit_type(lit) else {
            return false;
        };
        let before = out.len();
        self.unnest_lit(top, lit, out);
        out.len() > before
    }

    fn unnest_lit(&mut self, top: TypeId, lit: &CompositeLit, out: &mut Vec<Diagnostic>) {
        for (i, elt) in lit.elts.iter().enumerate() {
            let Expr::KeyValueExpr(kv) = elt else {
                continue;
            };
            let Some(inner) = self.embedded_field_lit(top, kv) else {
                continue;
            };
            let closing = inner.elts[inner.elts.len() - 1].end();
            let kv_pos = kv.key.pos();
            let Some(tf) = self.pass.fset().file(kv_pos) else {
                continue;
            };
            let file_end = Pos(tf.base() + tf.size());
            // golang/go#81590 (v0.52).
            if !inner.lbrace.is_valid()
                || !inner.rbrace.is_valid()
                || kv_pos > inner.lbrace
                || closing > inner.rbrace
                || inner.rbrace >= file_end
            {
                continue;
            }
            let after_lbrace = Pos(inner.lbrace.0 + 1);
            let after_rbrace = Pos(inner.rbrace.0 + 1);
            if self.has_comments(kv_pos, after_lbrace) || self.has_comments(closing, after_rbrace) {
                continue;
            }
            let (mut start, mut end) = (kv_pos, after_lbrace);
            // Delete the whole line when the key and its brace sit alone on it.
            let line_of = |p: Pos| tf.line_for(p, false);
            let cur = line_of(kv_pos);
            let prev = if i == 0 {
                line_of(lit.lbrace)
            } else {
                line_of(lit.elts[i - 1].end())
            };
            if prev < cur && cur < tf.line_count() as i64 && line_of(inner.elts[0].pos()) > cur {
                let line_start = tf.line_start(cur as usize);
                let next_line_start = tf.line_start(cur as usize + 1);
                if !self.has_comments(line_start, next_line_start) {
                    start = line_start;
                    end = next_line_start;
                }
            }
            if !(start < end && end <= closing) {
                continue;
            }
            let Expr::Ident(key) = &*kv.key else {
                continue;
            };
            out.push(Diagnostic {
                pos: kv_pos.0 as u32,
                end: after_lbrace.0 as u32,
                category: "embedlit".into(),
                message: "embedded field type can be removed from struct literal".into(),
                suggested_fixes: vec![SuggestedFix {
                    message: format!("Remove embedded field type {}", key.name),
                    text_edits: vec![
                        TextEdit {
                            pos: start.0 as u32,
                            end: end.0 as u32,
                            new_text: String::new(),
                            empty_non_nil: false,
                        },
                        TextEdit {
                            pos: closing.0 as u32,
                            end: after_rbrace.0 as u32,
                            new_text: String::new(),
                            empty_non_nil: false,
                        },
                    ],
                }],
                ..Diagnostic::default()
            });
            self.unnest_lit(top, inner, out);
        }
    }

    /// The statements of one list (block, case or comm clause body).
    fn combine_list(&mut self, list: &[Stmt], out: &mut Vec<Diagnostic>) {
        for (i, stmt) in list.iter().enumerate() {
            self.combine_at(stmt, &list[i + 1..], out);
        }
    }

    /// Pattern B for the literal `stmt` initializes, if any; `rest` are the
    /// statements upstream's `Cursor.NextSibling` would walk to.
    fn combine_at(&mut self, stmt: &Stmt, rest: &[Stmt], out: &mut Vec<Diagnostic>) {
        let (lhs, rhs): (&Ident, &[Expr]) = match stmt {
            Stmt::AssignStmt(a) => {
                if a.lhs.len() != 1 {
                    return;
                }
                let Expr::Ident(id) = &a.lhs[0] else {
                    return;
                };
                (id, &a.rhs)
            }
            Stmt::DeclStmt(d) => {
                let Decl::GenDecl(g) = &d.decl else {
                    return;
                };
                if g.specs.len() != 1 {
                    return;
                }
                let Spec::ValueSpec(vs) = &g.specs[0] else {
                    return;
                };
                if vs.names.len() != 1 {
                    return;
                }
                (&vs.names[0], &vs.values)
            }
            _ => return,
        };
        for v in rhs {
            if let Expr::CompositeLit(lit) = v {
                if !self.unnest(lit, &mut Vec::new()) {
                    self.combine(lit, lhs, rest, out);
                }
            }
        }
    }

    /// Upstream `embedlitCombine` once the initializing statement is known.
    fn combine(&mut self, lit: &CompositeLit, lhs: &Ident, rest: &[Stmt], out: &mut Vec<Diagnostic>) {
        if !lit.elts.iter().all(|e| matches!(e, Expr::KeyValueExpr(_))) {
            return;
        }
        let Some(t_obj) = code::object_of(self.pass, lhs) else {
            return;
        };
        let Some(top) = self.lit_type(lit) else {
            return;
        };
        let pkg = Some(self.type_pkg);
        let mut field_paths: Vec<Vec<i32>> = Vec::new();
        for elt in &lit.elts {
            let Expr::KeyValueExpr(kv) = elt else {
                return;
            };
            let Expr::Ident(k) = &*kv.key else {
                return;
            };
            let (_, idx, _) = self.lookup(top, pkg, &k.name);
            if idx.is_empty() {
                return;
            }
            field_paths.push(idx);
        }
        let conflicts = |p1: &[i32], p2: &[i32]| {
            (p1.len() >= p2.len() && p1[..p2.len()] == *p2) || (p2.len() >= p1.len() && p2[..p1.len()] == *p1)
        };
        let mut taken = 0usize;
        let mut has_embedded = false;
        for stmt in rest {
            let Stmt::AssignStmt(a) = stmt else {
                break;
            };
            if a.lhs.len() != 1 || !matches!(a.tok, Some(Token::ASSIGN) | Some(Token::DEFINE)) {
                break;
            }
            let Expr::SelectorExpr(sel) = &a.lhs[0] else {
                break;
            };
            let Expr::Ident(x) = &*sel.x else {
                break;
            };
            if code::object_of(self.pass, x) != Some(t_obj) {
                break;
            }
            let (fobj, idx, indirect) = self.lookup(top, pkg, &sel.sel.name);
            let Some(embedded) = fobj.and_then(|o| match self.objects.get(o) {
                ObjectData::Var(v) => Some(v.embedded()),
                _ => None,
            }) else {
                break;
            };
            if idx.is_empty() || indirect {
                break;
            }
            if field_paths.iter().any(|p| conflicts(p, &idx)) {
                break;
            }
            if embedded || idx.len() > 1 {
                has_embedded = true;
            }
            let Some(rhs) = a.rhs.first() else {
                break;
            };
            let mut reads_t = false;
            walk::inspect(expr_ref(rhs), |n| {
                if let Some(NodeRef::Ident(id)) = n {
                    if code::object_of(self.pass, id) == Some(t_obj) {
                        reads_t = true;
                    }
                }
                !reads_t
            });
            if reads_t {
                break;
            }
            field_paths.push(idx);
            taken += 1;
        }
        if taken == 0 || !has_embedded {
            return;
        }
        let assigns = &rest[..taken];

        // A trailing comma after the last element, outside comments.
        let mut has_trailing_comma = false;
        if let Some(last) = lit.elts.last() {
            let (from, to) = (last.end(), lit.rbrace);
            let Some(mut span) = node_bytes(self.pass, from, to) else {
                return;
            };
            let (pass, file) = (self.pass, self.file);
            let groups = self
                .comments
                .get_or_insert_with(|| guff_analysis::comments::file_comments(pass, file));
            for c in groups.iter().flat_map(|g| g.list.iter()) {
                if c.end() < from || c.pos() > to {
                    continue;
                }
                let start = (c.pos().0 - from.0).max(0) as usize;
                let end = ((c.end().0 - from.0).max(0) as usize).min(span.len());
                if start < end {
                    span[start..end].fill(0);
                }
            }
            has_trailing_comma = span.contains(&b',');
        }

        let rbrace = lit.rbrace.0 as u32;
        let mut edits = vec![TextEdit {
            pos: rbrace,
            end: rbrace + 1,
            new_text: if !lit.elts.is_empty() && !has_trailing_comma {
                ",".into()
            } else {
                String::new()
            },
            empty_non_nil: false,
        }];
        for (k, stmt) in assigns.iter().enumerate() {
            let Stmt::AssignStmt(a) = stmt else {
                return;
            };
            let Expr::SelectorExpr(sel) = &a.lhs[0] else {
                return;
            };
            edits.push(TextEdit {
                pos: stmt.pos().0 as u32,
                end: sel.sel.pos().0 as u32,
                new_text: String::new(),
                empty_non_nil: false,
            });
            edits.push(TextEdit {
                pos: a.lhs[0].end().0 as u32,
                end: (a.tok_pos.0 + 1) as u32,
                new_text: ":".into(),
                empty_non_nil: false,
            });
            if k > 0 {
                let prev_end = assigns[k - 1].end().0 as u32;
                edits.push(TextEdit {
                    pos: prev_end,
                    end: prev_end,
                    new_text: ",".into(),
                    empty_non_nil: false,
                });
            }
            if k == taken - 1 {
                let end = stmt.end().0 as u32;
                edits.push(TextEdit {
                    pos: end,
                    end,
                    new_text: "}".into(),
                    empty_non_nil: false,
                });
            }
        }
        let lit_pos = lit.ty.as_ref().map_or(lit.lbrace, |t| t.pos());
        out.push(Diagnostic {
            pos: lit_pos.0 as u32,
            end: rbrace + 1,
            category: "embedlit".into(),
            message: "embedded field assignment can be moved to struct literal".into(),
            suggested_fixes: vec![SuggestedFix {
                message: "Move embedded field assignment to struct literal".into(),
                text_edits: edits,
            }],
            ..Diagnostic::default()
        });
    }
}

/// `embedlit` over one file. Both patterns gate on
/// `FileUsesGoVersion(go1.27)` of the enclosing file, so the gate is hoisted.
fn check_embedlit(pass: &Pass<'_>, file: &File, pending: &mut Vec<Diagnostic>) {
    if !go_at_least(pass, file.package.0 as u32, "go1.27") {
        return;
    }
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return;
    };
    if pass.types_info().is_none() {
        return;
    }
    let mut cx = Embedlit {
        pass,
        file,
        types: &artifacts.types,
        objects: &artifacts.objects,
        packages: &artifacts.packages,
        type_pkg: artifacts.type_pkg,
        scratch: None,
        comments: None,
    };
    // Upstream visits every literal whose parent edge is not
    // `KeyValueExpr_Value`. Preorder reaches the key-value pair first.
    let mut kv_values: HashSet<*const CompositeLit> = HashSet::new();
    walk::inspect(NodeRef::File(file), |n| {
        let Some(n) = n else {
            return true;
        };
        match n {
            NodeRef::KeyValueExpr(kv) => {
                if let Expr::CompositeLit(lit) = &*kv.value {
                    kv_values.insert(lit as *const CompositeLit);
                }
            }
            NodeRef::CompositeLit(lit) => {
                if !kv_values.contains(&(lit as *const CompositeLit)) {
                    cx.unnest(lit, pending);
                }
            }
            NodeRef::BlockStmt(b) => cx.combine_list(&b.list, pending),
            NodeRef::CaseClause(c) => cx.combine_list(&c.body, pending),
            NodeRef::CommClause(c) => cx.combine_list(&c.body, pending),
            // `for t := T{}; ; t.x = v {}`: with no condition the post
            // statement is the init's next sibling.
            NodeRef::ForStmt(f) => {
                if let (Some(init), None) = (&f.init, &f.cond) {
                    let post: &[Stmt] = f.post.as_deref().map_or(&[], std::slice::from_ref);
                    cx.combine_at(init, post, pending);
                }
            }
            _ => {}
        }
        true
    });
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "modernize requires inspect analyzer".to_string())?;

    let options = pass
        .settings::<ModernizeOptions>("modernize")
        .cloned()
        .unwrap_or_default();

    let mut pending = Vec::new();
    // `reflect.TypeOf` calls the `.Elem()` arm has already answered for.
    let mut reflect_elem_claimed: HashSet<u32> = HashSet::new();
    if enabled(&options, "newexpr") {
        let cands = collect_newexpr_decls(pass);
        export_newexpr_decls(pass, cands, &mut pending);
    }
    if enabled(&options, "minmax") {
        let _before = pending.len();
        check_user_defined_minmax(pass, &mut pending);
        stamp_category(&mut pending, _before, "minmax");
    }
    if enabled(&options, "atomictypes") {
        let _before = pending.len();
        check_atomictypes(pass, &mut pending);
        stamp_category(&mut pending, _before, "atomictypes");
    }
    if enabled(&options, "stringscut") {
        let _before = pending.len();
        check_stringscut(pass, &mut pending);
        stamp_category(&mut pending, _before, "stringscut");
    }
    // Computed once per package, like upstream's `sync.OnceValue`, and only
    // when `omitzero` is on — it re-parses every file for comments.
    let uses_kubebuilder = enabled(&options, "omitzero") && package_uses_kubebuilder(pass);
    for (file_idx, file) in pass.files().iter().enumerate() {
        let scan = scan_file(file, enabled(&options, "stringsbuilder"));
        if enabled(&options, "plusbuild") && go_at_least(pass, file.package.0 as u32, "go1.18") {
            let _before = pending.len();
            check_plusbuild(file, &mut pending);
            stamp_category(&mut pending, _before, "plusbuild");
        }
        if enabled(&options, "testingcontext") {
            let _before = pending.len();
            check_testingcontext(pass, file, &mut pending);
            stamp_category(&mut pending, _before, "testingcontext");
        }
        if enabled(&options, "bloop") {
            let _before = pending.len();
            check_bloop(pass, file, &mut pending);
            stamp_category(&mut pending, _before, "bloop");
        }
        if enabled(&options, "importcomment") {
            let _before = pending.len();
            check_importcomment(pass, file_idx, file, &mut pending);
            stamp_category(&mut pending, _before, "importcomment");
        }
        if enabled(&options, "stringsbuilder") {
            let _before = pending.len();
            check_stringsbuilder(pass, file, &scan.add_assign_lhs, &mut pending);
            stamp_category(&mut pending, _before, "stringsbuilder");
        }
        if enabled(&options, "embedlit") {
            check_embedlit(pass, file, &mut pending);
        }
        let else_ifs = &scan.else_ifs;
        walk::inspect(NodeRef::File(file), |n| {
            let Some(n) = n else {
                return true;
            };
            match n {
                NodeRef::InterfaceType(iface) if enabled(&options, "any") => {
                    let _before = pending.len();
                    check_any(pass, iface, &mut pending);
                    stamp_category(&mut pending, _before, "any");
                }
                NodeRef::RangeStmt(s) => {
                    if enabled(&options, "forvar") {
                        let _before = pending.len();
                        check_forvar(pass, file, s, &mut pending);
                        stamp_category(&mut pending, _before, "forvar");
                    }
                    if enabled(&options, "stringsseq") {
                        let _before = pending.len();
                        check_stringsseq(pass, s, &mut pending);
                        stamp_category(&mut pending, _before, "stringsseq");
                    }
                    if enabled(&options, "mapsloop") {
                        let _before = pending.len();
                        check_mapsloop(pass, file, s, &mut pending);
                        stamp_category(&mut pending, _before, "mapsloop");
                    }
                    if enabled(&options, "stditerators") {
                        let _before = pending.len();
                        check_stditerators_range(pass, s, &mut pending);
                        stamp_category(&mut pending, _before, "stditerators");
                    }
                }
                NodeRef::ForStmt(s) => {
                    if enabled(&options, "rangeint") {
                        let _before = pending.len();
                        check_rangeint(pass, file, s, &mut pending);
                        stamp_category(&mut pending, _before, "rangeint");
                    }
                    if enabled(&options, "slicesbackward") {
                        let _before = pending.len();
                        check_slicesbackward(pass, file, s, &mut pending);
                        stamp_category(&mut pending, _before, "slicesbackward");
                    }
                    if enabled(&options, "stditerators") {
                        let _before = pending.len();
                        check_stditerators_for(pass, s, &mut pending);
                        stamp_category(&mut pending, _before, "stditerators");
                    }
                }
                NodeRef::SliceExpr(s) => {
                    if enabled(&options, "slicesclip") {
                        let _before = pending.len();
                        check_slicesclip(pass, file, s, &mut pending);
                        stamp_category(&mut pending, _before, "slicesclip");
                    }
                }
                NodeRef::IfStmt(s) => {
                    if enabled(&options, "minmax") {
                        let _before = pending.len();
                        if !else_ifs.contains(&(s as *const IfStmt)) {
                            check_minmax(pass, file, s, &mut pending);
                        }
                        stamp_category(&mut pending, _before, "minmax");
                    }
                    if enabled(&options, "stringscutprefix") {
                        let _before = pending.len();
                        check_stringscutprefix(pass, file, s, &mut pending);
                        stamp_category(&mut pending, _before, "stringscutprefix");
                    }
                    if enabled(&options, "errorsastype") {
                        let _before = pending.len();
                        check_errorsastype(pass, file, s, &mut pending);
                        stamp_category(&mut pending, _before, "errorsastype");
                    }
                }
                NodeRef::BlockStmt(b) => {
                    // `stringsseq` is *not* in `check_stmt_list`: upstream
                    // matches its previous sibling only when the parent edge is
                    // `edge.BlockStmt_List`, so it genuinely stops at a `case`
                    // body. Measured: golangci reports the `x := Split(…)` +
                    // `range x` pair in a block and stays silent on the same
                    // pair inside `switch`/`select`.
                    if enabled(&options, "stringsseq") {
                        let _before = pending.len();
                        check_stringsseq_block(pass, b, &mut pending);
                        stamp_category(&mut pending, _before, "stringsseq");
                    }
                    check_stmt_list(pass, file, &options, &b.list, &mut pending);
                }
                NodeRef::CaseClause(c) => {
                    check_stmt_list(pass, file, &options, &c.body, &mut pending);
                }
                NodeRef::CommClause(c) => {
                    check_stmt_list(pass, file, &options, &c.body, &mut pending);
                }
                NodeRef::AssignStmt(a) => {
                    if enabled(&options, "reflecttypeassert") {
                        let _before = pending.len();
                        check_reflecttypeassert(pass, file, a, &mut pending);
                        stamp_category(&mut pending, _before, "reflecttypeassert");
                    }
                }
                NodeRef::CallExpr(c) => {
                    if enabled(&options, "fmtappendf") {
                        let _before = pending.len();
                        check_fmtappendf(pass, c, &mut pending);
                        stamp_category(&mut pending, _before, "fmtappendf");
                    }
                    if enabled(&options, "slicessort") {
                        let _before = pending.len();
                        check_slicessort(pass, file, c, &mut pending);
                        stamp_category(&mut pending, _before, "slicessort");
                    }
                    if enabled(&options, "slicesdelete") {
                        let _before = pending.len();
                        check_slicesdelete(pass, file, c, &mut pending);
                        stamp_category(&mut pending, _before, "slicesdelete");
                    }
                    if enabled(&options, "reflecttypefor") {
                        let _before = pending.len();
                        // Prefer Elem() special-case; plain TypeOf is handled when
                        // this call is not itself the X of a `.Elem()` selector.
                        check_reflecttypefor_elem(pass, c, &mut reflect_elem_claimed, &mut pending);
                        check_reflecttypefor(pass, c, &reflect_elem_claimed, &mut pending);
                        stamp_category(&mut pending, _before, "reflecttypefor");
                    }
                    if enabled(&options, "unsafefuncs") {
                        let _before = pending.len();
                        check_unsafefuncs(pass, file, c, &mut pending);
                        stamp_category(&mut pending, _before, "unsafefuncs");
                    }
                    if enabled(&options, "newexpr") {
                        let _before = pending.len();
                        check_newexpr_call(pass, c, &mut pending);
                        stamp_category(&mut pending, _before, "newexpr");
                    }
                }
                NodeRef::StructType(StructType { fields, .. })
                    if enabled(&options, "omitzero") && !uses_kubebuilder =>
                {
                    for field in &fields.list {
                        check_omitzero(pass, field, &mut pending);
                    }
                }
                _ => {}
            }
            true
        });
    }

    for d in pending {
        pass.report(d);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| {
        ensure_new_like_decoder();
        Analyzer {
            name: "modernize",
            doc: "suggests simplifications to Go code using modern language and library features",
            url: "https://pkg.go.dev/golang.org/x/tools/go/analysis/passes/modernize",
            run: run as RunFn,
            // Still useful on packages guff typechecks incompletely (e.g. missing
            // export-data deps): AST/type-local checks like slicesbackward keep working.
            run_despite_errors: true,
            requires: vec![inspect::analyzer(), typeindex::analyzer()],
            fact_types: vec![FactTypeId::of::<NewLikeFact>()],
        }
    })
}

#[cfg(test)]
mod dep_funcs_tests {
    use super::*;

    fn names(src: &str) -> Vec<&str> {
        func_decl_names(src.as_bytes()).collect()
    }

    #[test]
    fn func_decl_names_reads_every_spelling_of_a_declaration() {
        assert_eq!(names("func New(x int) *int"), ["New"]);
        assert_eq!(names("func Ptr[T any](v T) *T"), ["Ptr"]);
        assert_eq!(names("func\tTab()\nfunc\r\n Line()"), ["Tab", "Line"]);
        assert_eq!(
            names("func /* a */ A()\nfunc/**/B()\nfunc // c\n\tC()"),
            ["A", "B", "C"]
        );
        assert_eq!(names("func \u{e9}t\u{e9}()"), ["\u{e9}t\u{e9}"]);
        // Not a package-level function: a method, a literal, a type, and words
        // that only contain the keyword.
        assert!(names("func (Box) M()\nf := func() {}\ntype F func(int)").is_empty());
        assert!(names("functional xfunc A func1 x").is_empty());
        assert!(names("func").is_empty());
        assert!(names("func /* open").is_empty());
    }

    #[test]
    fn dep_funcs_answers_across_the_files_of_a_package() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, src: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, src).unwrap();
            path
        };
        let paths = [
            write(
                "a.go",
                "package dep\n\n// func Late is in b.go.\n\
                 func NewClient(x int) *int { y := x; return &y }\n\
                 func Two(x int) *int { x++; return &x }\n\
                 func Same(x *int) *int { return x }\n\
                 func (Box) Method(v int) *int { return &v }\n",
            ),
            write(
                "b.go",
                "package dep\n\nfunc New(x int) *int { return &x }\n\
                 func Ptr[T any](v T) *T { return &v }\n\
                 func Late(x string) *string { return &x }\n\
                 func\tTab(x string) *string { return &x }\n",
            ),
            write("bad.go", "package dep\n\nfunc Broken(x int) *int { return &x \n"),
            write(
                "a_test.go",
                "package dep\n\nfunc InTest(x int) *int { return &x }\n",
            ),
            dir.path().join("missing.go"),
        ];
        let funcs = DepFuncs::index(&paths);
        // Twice: the second answer comes from the memo.
        for _ in 0..2 {
            for yes in ["New", "Ptr", "Late", "Tab"] {
                assert!(funcs.is_new_like(yes), "{yes}");
            }
            for no in [
                "NewClient", "Two", "Same", "Method", "Broken", "InTest", "Absent", "Ne",
            ] {
                assert!(!funcs.is_new_like(no), "{no}");
            }
        }
        // `Late` is mentioned in a.go and declared in b.go.
        assert_eq!(funcs.by_name["Late"].files, [0, 1]);
        assert_eq!(funcs.by_name["New"].files, [1]);
    }
}
