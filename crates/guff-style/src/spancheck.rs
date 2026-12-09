//! Port of [`github.com/jjti/go-spancheck`](https://github.com/jjti/go-spancheck)
//! v0.6.5 (`spancheck.go`, `config.go`; golangci-lint wrapper in
//! `pkg/golinters/spancheck`).
//!
//! Checks OpenTelemetry / OpenCensus span `Start` / `End` pairing and (when
//! enabled) error-path `SetStatus` / `RecordError` coverage.
//!
//! Upstream walks the `go/cfg` graph `ctrlflow` builds for each function, and
//! its answers depend on that graph's exact shape: the depth-first search from
//! the span's block skips successors whose [`BlockKind`] is not in
//! `nestedBlockTypes` (so an `if`/`for`/`switch` *done* block ends the search),
//! and it only stops at a `return` whose results include an error — even for
//! the `End` check. This module is therefore a line-for-line port over
//! [`guff_analysis::cfg`], the `go/cfg` port, not an approximation of it.
//!
//! Two places translate rather than copy:
//! - upstream compares `ident.Obj.Decl` — the go/parser object resolution, which
//!   guff's lint inputs do not carry. [`Ctx::decl_key`] reproduces it from the
//!   type checker: an identifier's declaration is the statement (assignment,
//!   `ValueSpec`, parameter `Field`, `range`) that defines its object, when that
//!   is in the same file; an object declared elsewhere — which go/parser leaves
//!   unresolved — gets a key no local declaration shares.
//! - `types.Object.String()` is rendered by [`Ctx::object_string`]: exact for
//!   functions and methods (`func (recv).Name(params) results`, which every
//!   start-span and ignore signature is written against); other objects as
//!   `kind [pkgpath.]name type` (a type name with its underlying type), without
//!   upstream's alias / type-parameter / predeclared-type nuances.
//!
//! Where upstream would panic (`stack[len(stack)-3]` on a short stack, a span
//! statement missing from the CFG) the port does nothing instead.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::OnceLock;

use guff::ast::{BlockStmt, CallExpr, Expr, File, Ident};
use guff::commentmap::node_pos;
use guff::position::Pos;
use guff::token::Token;
use guff::walk::{inspect, NodeRef};
use guff_analysis::cfg::{self, BlockKind, Cfg, CfgNode, ReturnRef};
use guff_analysis::code;
use guff_analysis::passes::facts::ctrlflow::{self, CtrlFlowResult};
use guff_analysis::passes::inspect as inspect_pass;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_types::api_predicates::api_implements;
use guff_types::arena::{ObjectData, ObjectId, TypeData};
use guff_types::{Info, TypeArena, TypeId};
use regex::Regex;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpancheckOptions {
    /// Enabled checks: `"end"`, `"set-status"`, `"record-error"`.
    pub checks: Vec<String>,
    /// Function signatures that satisfy SetStatus / RecordError checks on error returns.
    pub ignore_check_signatures: Vec<String>,
    /// Extra `regex:telemetry-type` start-span signatures (see upstream config).
    pub extra_start_span_signatures: Vec<String>,
}

impl SpancheckOptions {
    /// `parseChecks` over golangci's settings: an empty `checks` keeps
    /// `NewDefaultConfig`'s `["end"]`; names are trimmed and unknown ones
    /// dropped.
    fn enabled_checks(&self) -> HashSet<&str> {
        if self.checks.is_empty() {
            return ["end"].into_iter().collect();
        }
        self.checks
            .iter()
            .map(|c| c.trim())
            .filter(|c| matches!(*c, "end" | "set-status" | "record-error"))
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SpanType {
    OpenTelemetry,
    OpenCensus,
}

struct SpanStartMatcher {
    signature: Regex,
    span_type: SpanType,
}

struct Config {
    end_check: bool,
    set_status_check: bool,
    record_error_check: bool,
    ignore_check_sigs: Option<Regex>,
    start_matchers: Vec<SpanStartMatcher>,
    custom_starter_sigs: Option<Regex>,
}

/// `defaultStartSpanSignatures`, verbatim (the dots are unescaped upstream).
const DEFAULT_START_SPAN_SIGNATURES: [&str; 3] = [
    r"\(go.opentelemetry.io/otel/trace.Tracer\).Start:opentelemetry",
    r"go.opencensus.io/trace.StartSpan:opencensus",
    r"go.opencensus.io/trace.StartSpanWithRemoteParent:opencensus",
];

/// `createRegex`.
fn create_regex(sigs: &[String]) -> Option<Regex> {
    if sigs.is_empty() {
        return None;
    }
    Regex::new(&format!("({})", sigs.join("|"))).ok()
}

/// `Config.finalize` after golangci's wrapper has filled the slices.
fn build_config(options: &SpancheckOptions) -> Config {
    let enabled = options.enabled_checks();

    // parseIgnoreSignatures
    let ignore = &options.ignore_check_signatures;
    let ignore_check_sigs = if ignore.is_empty() || (ignore.len() == 1 && ignore[0].is_empty()) {
        None
    } else {
        create_regex(ignore)
    };

    // parseStartSpanSignatures
    let mut start_matchers = Vec::new();
    let mut custom = Vec::new();
    let all = DEFAULT_START_SPAN_SIGNATURES
        .iter()
        .map(|s| s.to_string())
        .chain(options.extra_start_span_signatures.iter().cloned());
    for (i, sig) in all.enumerate() {
        let parts: Vec<&str> = sig.split(':').collect();
        if parts.len() != 2 {
            continue;
        }
        let (pat, ty) = (parts[0], parts[1]);
        if pat.is_empty() {
            continue;
        }
        let span_type = match ty {
            "opentelemetry" => SpanType::OpenTelemetry,
            "opencensus" => SpanType::OpenCensus,
            _ => continue,
        };
        let Ok(re) = Regex::new(pat) else {
            continue;
        };
        start_matchers.push(SpanStartMatcher {
            signature: re,
            span_type,
        });
        if i >= DEFAULT_START_SPAN_SIGNATURES.len() {
            custom.push(pat.to_string());
        }
    }

    Config {
        end_check: enabled.contains("end"),
        set_status_check: enabled.contains("set-status"),
        record_error_check: enabled.contains("record-error"),
        ignore_check_sigs,
        start_matchers,
        custom_starter_sigs: create_regex(&custom),
    }
}

const SEL_END: &str = "End";
const SEL_SET_STATUS: &str = "SetStatus";
const SEL_RECORD_ERROR: &str = "RecordError";

/// `nestedBlockTypes`: the successor kinds the search may enter.
fn is_nested_block_kind(kind: BlockKind) -> bool {
    matches!(
        kind,
        BlockKind::Body
            | BlockKind::ForBody
            | BlockKind::ForLoop
            | BlockKind::IfElse
            | BlockKind::IfThen
            | BlockKind::Label
            | BlockKind::RangeBody
            | BlockKind::RangeLoop
            | BlockKind::SelectCaseBody
            | BlockKind::SelectAfterCase
            | BlockKind::SwitchCaseBody
            | BlockKind::SwitchNextCase
    )
}

/// What `ident.Obj.Decl` identifies.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DeclKey {
    /// The declaring statement in this file (its erased pointer).
    Node(*const ()),
    /// An object go/parser would not have resolved in this file.
    Obj(ObjectId),
}

struct SpanVar<'a> {
    stmt: NodeRef<'a>,
    decl: Option<DeclKey>,
    name: String,
    span_type: SpanType,
}

/// `getID`.
fn get_id<'a>(node: NodeRef<'a>) -> Option<&'a Ident> {
    match node {
        NodeRef::ValueSpec(spec) => match spec.names.len() {
            0 => None,
            1 => Some(&spec.names[0]),
            _ => Some(&spec.names[1]),
        },
        NodeRef::AssignStmt(a) => {
            let e = match a.lhs.len() {
                0 => return None,
                1 => &a.lhs[0],
                _ => &a.lhs[1],
            };
            match e {
                Expr::Ident(id) => Some(id),
                _ => None,
            }
        }
        _ => None,
    }
}

fn same_node(a: NodeRef<'_>, b: NodeRef<'_>) -> bool {
    a.kind() == b.kind() && a.erased_ptr() == b.erased_ptr()
}

struct Ctx<'p, 'a> {
    pass: &'p Pass<'a>,
    info: &'p Info,
    cfg: &'p Config,
    flow: Option<&'p CtrlFlowResult>,
    /// Defining identifier position → declaring statement, for the current file.
    decls: HashMap<i64, *const ()>,
    cfgs: RefCell<HashMap<*const BlockStmt, Rc<Cfg<'a>>>>,
    err: &'p RefCell<ErrTypes>,
    /// `types.Object.String()` per object: `isSpanStart` renders the object
    /// of every selector in every function, almost all of them repeats.
    sigs: &'p RefCell<HashMap<ObjectId, Rc<str>>>,
}

#[derive(Default)]
struct ErrTypes {
    types: Option<TypeArena>,
    error: Option<TypeId>,
    cache: HashMap<TypeId, bool>,
}

impl<'p, 'a> Ctx<'p, 'a> {
    fn object_of(&self, id: &Ident) -> Option<ObjectId> {
        self.info
            .uses
            .get(&id.id)
            .copied()
            .or_else(|| self.info.defs.get(&id.id).copied().flatten())
    }

    /// `types.ObjectString(obj, nil)` — see the module doc for its extent.
    fn object_string(&self, obj: ObjectId) -> String {
        let Some(a) = self.pass.pkg().type_artifacts.as_ref() else {
            return String::new();
        };
        let kind = match a.objects.get(obj) {
            ObjectData::Func(_) => {
                let mut s = String::from("func ");
                s.push_str(&code::type_func_name(&a.types, &a.objects, &a.packages, obj));
                if let Some(sig) = obj.typ(&a.objects) {
                    s.push_str(&guff_types::typestring::signature_string(
                        &a.types, &a.objects, &a.packages, sig, None,
                    ));
                }
                return s;
            }
            ObjectData::Var(v) if v.is_field() => "field",
            ObjectData::Var(_) => "var",
            ObjectData::TypeName(_) => "type",
            ObjectData::Const(_) => "const",
            ObjectData::Nil(_) => return "nil".to_string(),
            ObjectData::Builtin(_) => "builtin",
            ObjectData::PkgName(_) => "package",
        };
        let mut s = format!("{kind} ");
        // For package-level objects, qualify the name.
        if let Some(pkg) = obj.pkg(&a.objects) {
            if obj.parent(&a.objects) == Some(a.packages.get(pkg).scope()) {
                s.push_str(a.packages.get(pkg).path());
                s.push('.');
            }
        }
        s.push_str(obj.name(&a.objects));
        if kind == "builtin" {
            return s;
        }
        if let Some(mut t) = obj.typ(&a.objects) {
            if kind == "type" {
                t = t.underlying(&a.types);
            }
            s.push(' ');
            s.push_str(&guff_types::typestring::type_string(
                &a.types, &a.objects, &a.packages, t, None,
            ));
        }
        s
    }

    fn ident_sig(&self, id: &Ident) -> Option<Rc<str>> {
        let obj = self.object_of(id)?;
        if let Some(s) = self.sigs.borrow().get(&obj) {
            return Some(s.clone());
        }
        let s: Rc<str> = self.object_string(obj).into();
        self.sigs.borrow_mut().insert(obj, s.clone());
        Some(s)
    }

    /// `ident.Obj.Decl` (see the module doc). `None` = `Obj == nil`.
    fn decl_key(&self, id: &Ident) -> Option<DeclKey> {
        if id.name == "_" {
            return None;
        }
        let obj = self.object_of(id)?;
        let a = self.pass.pkg().type_artifacts.as_ref()?;
        match a.objects.get(obj) {
            ObjectData::Var(_) | ObjectData::Const(_) | ObjectData::TypeName(_) | ObjectData::Func(_) => {}
            // Package names and universe objects are never resolved by go/parser.
            _ => return None,
        }
        let pos = obj.pos(&a.objects) as i64;
        Some(match self.decls.get(&pos) {
            Some(p) => DeclKey::Node(*p),
            None => DeclKey::Obj(obj),
        })
    }

    /// `isSpanStart`.
    fn is_span_start(&self, n: NodeRef<'_>) -> Option<SpanType> {
        let NodeRef::SelectorExpr(sel) = n else {
            return None;
        };
        let sig = self.ident_sig(&sel.sel).unwrap_or_else(|| Rc::from(""));
        self.cfg
            .start_matchers
            .iter()
            .find(|m| m.signature.is_match(&sig))
            .map(|m| m.span_type)
    }

    fn cfg_of(&self, body: &'a BlockStmt) -> Rc<Cfg<'a>> {
        let key = body as *const BlockStmt;
        if let Some(g) = self.cfgs.borrow().get(&key) {
            return g.clone();
        }
        let info = self.info;
        let flow = self.flow;
        let mut may_return = |call: &'a CallExpr| flow.is_none_or(|f| f.call_may_return(info, body, call));
        let g = Rc::new(cfg::new(body, &mut may_return));
        self.cfgs.borrow_mut().insert(key, g.clone());
        g
    }

    fn type_of(&self, e: &Expr) -> Option<TypeId> {
        if let Some(tv) = self.info.types.get(&e.id()) {
            return Some(tv.typ);
        }
        if let Expr::Ident(id) = e {
            let a = self.pass.pkg().type_artifacts.as_ref()?;
            return self.object_of(id)?.typ(&a.objects);
        }
        None
    }

    /// `isErrorType`: `types.Implements(t, error)`.
    fn is_error_type(&self, t: TypeId) -> bool {
        let Some(a) = self.pass.pkg().type_artifacts.as_ref() else {
            return false;
        };
        let mut e = self.err.borrow_mut();
        if let Some(&hit) = e.cache.get(&t) {
            return hit;
        }
        if e.types.is_none() {
            e.types = Some(a.types.clone());
            e.error = universe_error(self.pass);
        }
        let Some(error) = e.error else {
            return false;
        };
        let ErrTypes { types, cache, .. } = &mut *e;
        let ok = api_implements(types.as_mut().unwrap(), &a.objects, &a.packages, t, error);
        cache.insert(t, ok);
        ok
    }

    /// `errorsByArg` (copied from errcheck upstream): which results of the
    /// call are errors, looking only through `*types.Named` / `*types.Pointer`.
    fn errors_by_arg(&self, call: &Expr) -> Vec<bool> {
        let Some(a) = self.pass.pkg().type_artifacts.as_ref() else {
            return vec![false];
        };
        let Some(t) = self.info.types.get(&call.id()).map(|tv| tv.typ) else {
            return vec![false];
        };
        match a.types.get(t) {
            TypeData::Named(_) | TypeData::Pointer(_) => vec![self.is_error_type(t)],
            TypeData::Tuple(tup) => (0..tup.len())
                .map(|i| {
                    let Some(et) = tup.at(i).typ(&a.objects) else {
                        return false;
                    };
                    match a.types.get(et) {
                        TypeData::Named(_) | TypeData::Pointer(_) => self.is_error_type(et),
                        _ => false,
                    }
                })
                .collect(),
            _ => vec![false],
        }
    }

    /// `getErrorReturn`.
    fn get_error_return(&self, ret: Option<ReturnRef<'a>>) -> Option<ReturnRef<'a>> {
        let ret = ret?;
        for r in ret.results {
            if self.type_of(r).is_some_and(|t| self.is_error_type(t)) {
                return Some(ret);
            }
            if let Expr::CallExpr(_) = r {
                if self.errors_by_arg(r).into_iter().any(|e| e) {
                    return Some(ret);
                }
            }
        }
        None
    }

    /// `runFunc`.
    fn run_func(&self, node: NodeRef<'a>, out: &mut Vec<(Pos, String)>) {
        let body = match node {
            NodeRef::FuncDecl(fd) => {
                if let Some(re) = &self.cfg.custom_starter_sigs {
                    let sig = self.ident_sig(&fd.name).unwrap_or_else(|| Rc::from(""));
                    if re.is_match(&sig) {
                        return;
                    }
                }
                let Some(body) = fd.body.as_ref() else {
                    return;
                };
                body
            }
            NodeRef::FuncLit(fl) => &fl.body,
            _ => return,
        };
        // `funcScope.Contains`: the function scope spans the whole `func`,
        // signature included — a parameter reassigned from `Start` is analyzed
        // (measured: golden case spancheck-shapes, `paramSpan`).
        let (lo, hi) = (node_pos(node).0, body.rbrace.0);
        let in_scope = |p: i64| lo <= p && p <= hi;

        let mut span_vars: Vec<SpanVar<'a>> = Vec::new();
        let mut stack: Vec<NodeRef<'a>> = Vec::with_capacity(32);
        inspect(node, |n| {
            let Some(n) = n else {
                stack.pop();
                return true;
            };
            if let NodeRef::FuncLit(_) = n {
                if !stack.is_empty() {
                    return false; // don't stray into nested functions
                }
            }
            stack.push(n);

            let Some(span_type) = self.is_span_start(n) else {
                return true;
            };
            let len = stack.len();
            if len < 3 || !matches!(stack[len - 2], NodeRef::CallExpr(_)) {
                return true;
            }
            let stmt = stack[len - 3];
            let Some(id) = get_id(stmt) else {
                out.push((node_pos(n), "span is unassigned, probable memory leak".to_string()));
                return true;
            };
            if id.name == "_" {
                out.push((id.name_pos, "span is unassigned, probable memory leak".to_string()));
                return true;
            }
            let Some(a) = self.pass.pkg().type_artifacts.as_ref() else {
                return true;
            };
            let var = |o: ObjectId| matches!(a.objects.get(o), ObjectData::Var(_));
            let accept = if let Some(&o) = self.info.uses.get(&id.id) {
                // A span variable defined outside function scope is not analyzed.
                var(o) && in_scope(o.pos(&a.objects) as i64)
            } else if let Some(Some(o)) = self.info.defs.get(&id.id) {
                var(*o)
            } else {
                false
            };
            if accept && !span_vars.iter().any(|sv| sv.stmt.erased_ptr() == stmt.erased_ptr() && sv.name == id.name) {
                span_vars.push(SpanVar {
                    stmt,
                    decl: self.decl_key(id),
                    name: id.name.clone(),
                    span_type,
                });
            }
            true
        });

        if span_vars.is_empty() {
            return;
        }
        let g = self.cfg_of(body);

        for sv in &span_vars {
            let stmt_pos = node_pos(sv.stmt);
            if self.cfg.end_check {
                if let Some(ret) = self.get_missing_span_calls(&g, sv, SEL_END, false, None) {
                    out.push((stmt_pos, format!("{}.End is not called on all paths, possible memory leak", sv.name)));
                    out.push((ret.pos, format!("return can be reached without calling {}.End", sv.name)));
                }
            }
            let ignore = self.cfg.ignore_check_sigs.as_ref();
            if self.cfg.set_status_check {
                if let Some(ret) = self.get_missing_span_calls(&g, sv, SEL_SET_STATUS, true, ignore) {
                    out.push((stmt_pos, format!("{}.SetStatus is not called on all paths", sv.name)));
                    out.push((ret.pos, format!("return can be reached without calling {}.SetStatus", sv.name)));
                }
            }
            // RecordError only exists in OpenTelemetry.
            if self.cfg.record_error_check && sv.span_type == SpanType::OpenTelemetry {
                if let Some(ret) = self.get_missing_span_calls(&g, sv, SEL_RECORD_ERROR, true, ignore) {
                    out.push((stmt_pos, format!("{}.RecordError is not called on all paths", sv.name)));
                    out.push((ret.pos, format!("return can be reached without calling {}.RecordError", sv.name)));
                }
            }
        }
    }

    /// `getMissingSpanCalls`: a path through the CFG, from the span's
    /// statement to a return, that does not call `sel_name` on the span.
    /// `check_err` selects `getErrorReturn` over the identity for the
    /// defining block's own return.
    fn get_missing_span_calls(
        &self,
        g: &Cfg<'a>,
        sv: &SpanVar<'a>,
        sel_name: &str,
        check_err: bool,
        ignore: Option<&Regex>,
    ) -> Option<ReturnRef<'a>> {
        // Find the var's defining block, plus the rest of its statements.
        let (def_block, rest) = g.blocks.iter().find_map(|b| {
            b.nodes
                .iter()
                .position(|n| n.node_ref().is_some_and(|r| same_node(r, sv.stmt)))
                .map(|i| (b, &b.nodes[i + 1..]))
        })?;

        // Is the call "used" in the remainder of its defining block?
        if self.uses_call(rest, sv, sel_name, ignore, 0) {
            return None;
        }

        // Does the defining block return without making the call?
        if let Some(ret) = def_block.return_stmt() {
            return if check_err { self.get_error_return(Some(ret)) } else { Some(ret) };
        }

        // Search the CFG depth-first for a path, from defblock to a return
        // block, in which the span is never "used".
        let mut memo: HashMap<usize, bool> = HashMap::new();
        let mut seen = vec![false; g.blocks.len()];
        self.search(g, &def_block.succs, sv, sel_name, ignore, &mut seen, &mut memo)
    }

    #[allow(clippy::too_many_arguments)]
    fn search(
        &self,
        g: &Cfg<'a>,
        blocks: &[usize],
        sv: &SpanVar<'a>,
        sel_name: &str,
        ignore: Option<&Regex>,
        seen: &mut Vec<bool>,
        memo: &mut HashMap<usize, bool>,
    ) -> Option<ReturnRef<'a>> {
        for &bi in blocks {
            if seen[bi] {
                continue;
            }
            seen[bi] = true;
            let b = &g.blocks[bi];

            // Skip successors that are not nested within this current block.
            if !is_nested_block_kind(b.kind) {
                continue;
            }

            // Prune the search if the block uses the span.
            let uses = match memo.get(&bi) {
                Some(&u) => u,
                None => {
                    let u = self.uses_call(&b.nodes, sv, sel_name, ignore, 0);
                    memo.insert(bi, u);
                    u
                }
            };
            if uses {
                continue;
            }

            // Found path to return statement?
            if let Some(ret) = self.get_error_return(b.return_stmt()) {
                return Some(ret);
            }

            // Recur.
            let found = self.search(g, &b.succs, sv, sel_name, ignore, seen, memo);
            if let Some(ret) = self.get_error_return(found) {
                return Some(ret);
            }
        }
        None
    }

    /// `usesCall`: whether the nodes contain a `sel_name` call on the span.
    fn uses_call(
        &self,
        stmts: &[CfgNode<'a>],
        sv: &SpanVar<'a>,
        sel_name: &str,
        ignore: Option<&Regex>,
        depth: usize,
    ) -> bool {
        if depth > 1 {
            // For perf reasons, do not dive too deep thru func literals.
            return false;
        }

        let mut found = false;
        let mut reassigned = false;
        for sub in stmts {
            let Some(root) = sub.node_ref() else {
                continue;
            };
            let mut stack: Vec<NodeRef<'a>> = Vec::new();
            inspect(root, |n| {
                match n {
                    Some(NodeRef::FuncLit(fl)) if !stack.is_empty() => {
                        let g = self.cfg_of(&fl.body);
                        return match g.blocks.first() {
                            Some(b0) => self.uses_call(&b0.nodes, sv, sel_name, ignore, depth + 1),
                            None => false,
                        };
                    }
                    Some(NodeRef::CallExpr(call)) => {
                        if let (Expr::Ident(id), Some(re)) = (call.fun.as_ref(), ignore) {
                            let sig = self.ident_sig(id).unwrap_or_else(|| Rc::from(""));
                            if re.is_match(&sig) {
                                found = true;
                                return false;
                            }
                        }
                    }
                    Some(NodeRef::DeferStmt(d)) => {
                        if let Expr::FuncLit(f) = d.call.fun.as_ref() {
                            let g = self.cfg_of(&f.body);
                            if !g.blocks.is_empty() {
                                if sel_name == SEL_END {
                                    // Check if all returning blocks call End.
                                    for b in &g.blocks {
                                        if b.return_stmt().is_some()
                                            && !self.uses_call(&b.nodes, sv, sel_name, ignore, depth + 1)
                                        {
                                            return false;
                                        }
                                    }
                                    found = true;
                                    return false;
                                }
                                for b in &g.blocks {
                                    if self.uses_call(&b.nodes, sv, sel_name, ignore, depth + 1) {
                                        found = true;
                                        return false;
                                    }
                                }
                            }
                        }
                    }
                    None => {
                        if stack.pop().is_some() {
                            return true;
                        }
                        return false;
                    }
                    _ => {}
                }
                let n = n.expect("handled above");
                stack.push(n);

                // Check whether the span was assigned over top of its old value.
                if self.is_span_start(n).is_some() && stack.len() >= 3 {
                    if let Some(id) = get_id(stack[stack.len() - 3]) {
                        if let (Some(a), Some(b)) = (self.decl_key(id), sv.decl) {
                            if a == b {
                                reassigned = true;
                                return false;
                            }
                        }
                    }
                }

                if let NodeRef::SelectorExpr(sel) = n {
                    // Selector (End, SetStatus, RecordError) hit.
                    if sel.sel.name == sel_name {
                        found = match sel.x.as_ref() {
                            Expr::Ident(id) => match (self.decl_key(id), sv.decl) {
                                (Some(a), Some(b)) => a == b,
                                _ => false,
                            },
                            _ => false,
                        };
                    }
                    // Check if an ignore signature matches.
                    if let Some(re) = ignore {
                        let sig = self.ident_sig(&sel.sel).unwrap_or_else(|| Rc::from(""));
                        if re.is_match(&sig) {
                            found = true;
                        }
                    }
                }

                !found
            });
        }

        found && !reassigned
    }
}

/// Defining identifier position → declaring statement, for every declaration
/// go/parser's resolver would give an `Obj.Decl` in this file.
fn collect_decls(file: &File) -> HashMap<i64, *const ()> {
    let mut decls = HashMap::new();
    inspect(NodeRef::File(file), |n| {
        let Some(n) = n else {
            return true;
        };
        match n {
            NodeRef::AssignStmt(a) if a.tok == Some(Token::DEFINE) => {
                for l in &a.lhs {
                    if let Expr::Ident(id) = l {
                        decls.entry(id.name_pos.0).or_insert(n.erased_ptr());
                    }
                }
            }
            NodeRef::RangeStmt(r) if r.tok == Some(Token::DEFINE) => {
                for e in [&r.key, &r.value].into_iter().flatten() {
                    if let Expr::Ident(id) = e {
                        decls.entry(id.name_pos.0).or_insert(n.erased_ptr());
                    }
                }
            }
            NodeRef::ValueSpec(vs) => {
                for id in &vs.names {
                    decls.entry(id.name_pos.0).or_insert(n.erased_ptr());
                }
            }
            NodeRef::Field(f) => {
                for id in &f.names {
                    decls.entry(id.name_pos.0).or_insert(n.erased_ptr());
                }
            }
            NodeRef::FuncDecl(fd) => {
                decls.entry(fd.name.name_pos.0).or_insert(n.erased_ptr());
            }
            NodeRef::TypeSpec(ts) => {
                decls.entry(ts.name.name_pos.0).or_insert(n.erased_ptr());
            }
            _ => {}
        }
        true
    });
    decls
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

fn collect(pass: &Pass<'_>, options: &SpancheckOptions) -> Vec<(Pos, String)> {
    let Some(info) = pass.types_info() else {
        return Vec::new();
    };
    let cfg = build_config(options);
    let flow = pass.result_of::<CtrlFlowResult>(ctrlflow::analyzer());
    let err = RefCell::new(ErrTypes::default());
    let sigs = RefCell::new(HashMap::new());
    let mut out = Vec::new();
    for file in pass.files() {
        let ctx = Ctx {
            pass,
            info,
            cfg: &cfg,
            flow,
            decls: collect_decls(file),
            cfgs: RefCell::new(HashMap::new()),
            err: &err,
            sigs: &sigs,
        };
        // inspect.Preorder over FuncLit and FuncDecl.
        inspect(NodeRef::File(file), |n| {
            if let Some(n @ (NodeRef::FuncDecl(_) | NodeRef::FuncLit(_))) = n {
                ctx.run_func(n, &mut out);
            }
            true
        });
    }
    out
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect_pass::InspectResult>(inspect_pass::analyzer())
        .ok_or_else(|| "spancheck requires inspect analyzer".to_string())?;

    let options = pass
        .settings::<SpancheckOptions>("spancheck")
        .cloned()
        .unwrap_or_default();
    let pending = collect(pass, &options);
    for (pos, msg) in pending {
        pass.reportf(pos.0 as u32, &msg);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "spancheck",
        doc: "Checks for mistakes with OpenTelemetry/Census spans.",
        url: "https://github.com/jjti/spancheck",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![ctrlflow::analyzer(), inspect_pass::analyzer()],
        fact_types: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_options_enable_end_only() {
        let opts = SpancheckOptions::default();
        assert!(opts.enabled_checks().contains("end"));
        assert!(!opts.enabled_checks().contains("set-status"));
    }

    #[test]
    fn custom_regex_takes_only_valid_extra_signatures() {
        let cfg = build_config(&SpancheckOptions {
            extra_start_span_signatures: vec![
                "util.TestStartTrace:opentelemetry".into(),
                "bad".into(),
                "x:unknown".into(),
            ],
            ..Default::default()
        });
        assert_eq!(cfg.start_matchers.len(), 4);
        assert_eq!(cfg.custom_starter_sigs.unwrap().as_str(), "(util.TestStartTrace)");
    }
}
