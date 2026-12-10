//! Port of [`github.com/timakin/bodyclose`](https://github.com/timakin/bodyclose)
//! at `v0.0.0-20260723120731-857993a2939c` (golangci-lint 2.15.0), wrapped by
//! golangci-lint's `pkg/golinters/bodyclose`.
//!
//! Checks that `*net/http.Response` bodies are closed (`resp.Body.Close()`).
//!
//! Upstream walks `buildssa`'s `SrcFuncs` and follows SSA referrers from every
//! call whose type mentions `*net/http.Response`. This port does the same over
//! the shared `buildir` program, function for function (`isopen`,
//! `calledInFunc`, `isCloseCall`, …), so it inherits upstream's precise shape
//! rules — and its quirks: a closed body anywhere in the basic block of a field
//! store, any `Close` call anywhere in a callee, the first instruction of a
//! capturing closure deciding the answer.
//!
//! The one difference between the two SSA forms that this code sees is
//! `DebugRef`: buildir builds in debug mode and buildssa does not, so every
//! referrer list and instruction walk here skips them ([`refs`], [`instrs`]).
//!
//! Settings: `linters.settings.bodyclose.check-consumption` (default false).
//!
//! A package that does not **directly** import `net/http` is not checked at
//! all — see [`imports_net_http`]. That is upstream's own first act, and it is
//! not an optimisation: it decides findings.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use guff::ast::Expr;
use guff_analysis::passes::buildir::{self, BuildIrResult};
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_ssa::emit::static_callee;
use guff_ssa::function::Function;
use guff_ssa::ids::{FuncId, InstrId};
use guff_ssa::instr::{CallCommon, InstrData};
use guff_ssa::program::{value_type_of, Program};
use guff_ssa::value::Value;
use guff_types::arena::{ObjectData, ObjectId, TypeData, TypeId};
use guff_types::named::named_obj;
use guff_types::signature::{signature_recv, signature_results};
use guff_types::tuple::{tuple_at, tuple_len};

const HTTP_PKG: &str = "net/http";
const CLOSE_METHOD: &str = "Close";
const RES_TYP: &str = "*net/http.Response";
const BODY_TYP: &str = "io.ReadCloser";
const MSG_CLOSE: &str = "response body must be closed";
const MSG_CLOSE_AND_CONSUME: &str = "response body must be closed and consumed";

/// Pass-time options from `linters.settings.bodyclose`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BodycloseOptions {
    /// When true, require both Close and a known consumption call.
    pub check_consumption: bool,
}

/// `*v.Referrers()` without the `DebugRef`s buildssa never emits.
fn refs(f: &Function, v: Value) -> Vec<InstrId> {
    guff_analysis::filter_debug(guff_analysis::referrers(f, v), f)
}

/// `b.Instrs` without `DebugRef`s.
fn instrs<'a>(f: &'a Function, blk: &'a [InstrId]) -> impl Iterator<Item = InstrId> + 'a {
    blk.iter()
        .copied()
        .filter(|&iid| !matches!(f.instrs.get(iid), InstrData::DebugRef(_)))
}

fn common_of(d: &InstrData) -> Option<&CallCommon> {
    match d {
        InstrData::Call(c) => Some(&c.call),
        InstrData::Defer(d) => Some(&d.call),
        _ => None,
    }
}

struct Runner<'a> {
    pass: &'a Pass<'a>,
    prog: &'a Program,
    check_consumption: bool,
    type_strings: HashMap<TypeId, String>,
    skip_file: HashMap<usize, bool>,
    /// Callees `isopen` is currently descending into. Upstream recurses
    /// without a guard (and would overflow the stack on a cycle); a cycle is
    /// cut here and contributes nothing.
    descending: HashSet<FuncId>,
    /// `r.bodyObj.Type()`: the type of `http.Response.Body` as the package
    /// sees it (`io.ReadCloser` in the standard library), read off the first
    /// `*http.Response` value `isopen` meets.
    body_typ: Option<String>,
}

impl<'a> Runner<'a> {
    /// `types.Type.String()`: package-path qualified.
    fn ts(&mut self, t: TypeId) -> &str {
        let prog = self.prog;
        self.type_strings.entry(t).or_insert_with(|| {
            guff_types::typestring::type_string(
                &prog.type_arena,
                &prog.object_arena,
                &prog.package_arena,
                t,
                None,
            )
        })
    }

    fn value_ts(&mut self, f: &Function, v: Value) -> String {
        let t = value_type_of(self.prog, f, v);
        self.ts(t).to_string()
    }

    fn instr_ts(&mut self, f: &Function, iid: InstrId) -> Option<String> {
        let t = f.instrs.get(iid).result_type()?;
        Some(self.ts(t).to_string())
    }

    /// `callee.Object()` as a `*types.Func`.
    fn callee_func_obj(&self, f: &Function, common: &CallCommon) -> Option<ObjectId> {
        let callee = static_callee(self.prog, f, common)?;
        let obj = self.prog.functions.get(callee).object?;
        matches!(self.prog.object_arena.get(obj), ObjectData::Func(_)).then_some(obj)
    }

    fn obj_pkg_path(&self, obj: ObjectId) -> Option<&str> {
        let pkg = obj.pkg(&self.prog.object_arena)?;
        Some(self.prog.package_arena.get(pkg).path())
    }

    /// `getReqCall`: a call whose type string mentions `*net/http.Response`
    /// (a tuple, a slice, a func result …) and not `ResponseController`.
    ///
    /// Upstream calls `isHeadCall` both here and at the top of `isopen`, right
    /// after this; `isopen` is `getReqCall`'s only caller, so checking it once
    /// here covers both.
    fn req_call(&mut self, f: &Function, iid: InstrId) -> bool {
        let InstrData::Call(call) = f.instrs.get(iid) else {
            return false;
        };
        let s = self.ts(call.typ);
        if !s.contains(RES_TYP) || s.contains("net/http.ResponseController") {
            return false;
        }
        !self.is_head_call(f, &call.call)
    }

    /// `isHeadCall` (bodyclose 8bb60b19bea4): the static callee is
    /// `net/http.Head` or the `Head` method of `net/http.Client` (through a
    /// pointer or not) — a HEAD response has no body to close.
    fn is_head_call(&self, f: &Function, common: &CallCommon) -> bool {
        let Some(callee) = static_callee(self.prog, f, common) else {
            return false;
        };
        // `callee.Name()` of the *function*: a method value's `Head$bound` and
        // a method expression's `Head$thunk` wrappers have a nil `Pkg`
        // upstream and stay reported. guff-ssa leaves `pkg` empty for every
        // function of a dependency, so the package is read from the object
        // and the name tells the wrappers apart.
        let cf = self.prog.functions.get(callee);
        if cf.name != "Head" {
            return false;
        }
        let Some(obj) = cf.object else {
            return false;
        };
        if self.obj_pkg_path(obj) != Some(HTTP_PKG) {
            return false;
        }
        let objects = &self.prog.object_arena;
        let types = &self.prog.type_arena;
        let Some(sig) = obj.typ(objects) else {
            return false;
        };
        let Some(recv) = signature_recv(types, sig) else {
            return true;
        };
        let Some(mut rt) = recv.typ(objects) else {
            return false;
        };
        if let TypeData::Pointer(p) = types.get(rt) {
            rt = p.elem();
        }
        // `isNamedType`: a `*types.Named` (not unaliased) whose object is
        // net/http.Client.
        if !matches!(types.get(rt), TypeData::Named(_)) {
            return false;
        }
        let o = named_obj(types, rt);
        o.name(objects) == "Client" && self.obj_pkg_path(o) == Some(HTTP_PKG)
    }

    /// `getResVal`.
    fn res_val(&mut self, f: &Function, iid: InstrId) -> Option<Value> {
        let d = f.instrs.get(iid);
        match d {
            InstrData::FieldAddr(fa) => (self.value_ts(f, fa.x) == RES_TYP).then_some(fa.x),
            InstrData::Store(s) => (self.value_ts(f, s.val) == RES_TYP).then_some(s.val),
            _ if d.is_value() => {
                (self.instr_ts(f, iid).as_deref() == Some(RES_TYP)).then_some(Value::Instr(iid))
            }
            _ => None,
        }
    }

    /// `getBodyOp`: a `UnOp` whose type is that of `http.Response.Body`.
    fn body_op(&mut self, f: &Function, iid: InstrId) -> bool {
        let InstrData::UnOp(op) = f.instrs.get(iid) else {
            return false;
        };
        let Some(want) = self.body_typ.clone() else {
            return false;
        };
        self.ts(op.typ) == want
    }

    /// Fills [`Self::body_typ`] from `res`, a `*http.Response` value.
    fn learn_body_typ(&mut self, f: &Function, res: Value) {
        if self.body_typ.is_some() {
            return;
        }
        let types = &self.prog.type_arena;
        let t = value_type_of(self.prog, f, res);
        let TypeData::Pointer(p) = types.get(t) else {
            return;
        };
        let st = p.elem().underlying(types);
        let TypeData::Struct(s) = types.get(st) else {
            return;
        };
        let objects = &self.prog.object_arena;
        let body = (0..s.num_fields())
            .map(|i| s.field(i))
            .find(|fld| fld.name(objects) == "Body")
            .and_then(|fld| fld.typ(objects));
        if let Some(bt) = body {
            self.body_typ = Some(self.ts(bt).to_string());
        }
    }

    /// `isCloseCall`.
    fn is_close_call(&mut self, f: &Function, iid: InstrId) -> bool {
        match f.instrs.get(iid) {
            InstrData::Defer(_) | InstrData::Call(_) => {
                let common = common_of(f.instrs.get(iid)).expect("call");
                common
                    .method
                    .is_some_and(|m| m.name(&self.prog.object_arena) == CLOSE_METHOD)
            }
            InstrData::ChangeInterface(ci) => {
                if self.ts(ci.typ) != "io.Closer" {
                    return false;
                }
                for cs in refs(f, Value::Instr(iid)) {
                    if let InstrData::Defer(d) = f.instrs.get(cs) {
                        if let Value::Function(fid) = d.call.value {
                            let g = self.prog.functions.get(fid);
                            for (_, b) in g.live_blocks() {
                                for i in instrs(g, &b.instrs) {
                                    if let InstrData::Call(c) = g.instrs.get(i) {
                                        if c.call.method.is_some_and(|m| self.is_io_closer_close(m)) {
                                            return true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let InstrData::Return(ret) = f.instrs.get(cs) {
                        let results = ret.results.clone();
                        for v in results {
                            if self.value_ts(f, v) == "io.Closer" {
                                return true;
                            }
                        }
                    }
                }
                false
            }
            InstrData::Return(ret) => {
                let results = ret.results.clone();
                results.into_iter().any(|v| self.value_ts(f, v) == BODY_TYP)
            }
            _ => false,
        }
    }

    /// `c.Call.Method == closeMtd`, `closeMtd` being `io.Closer`'s only method.
    /// `io.ReadCloser` embeds `io.Closer`, so invoking `Close` on either is the
    /// same method object.
    fn is_io_closer_close(&mut self, m: ObjectId) -> bool {
        let objects = &self.prog.object_arena;
        if m.name(objects) != CLOSE_METHOD || self.obj_pkg_path(m) != Some("io") {
            return false;
        }
        let Some(sig) = m.typ(objects) else {
            return false;
        };
        let Some(recv) = signature_recv(&self.prog.type_arena, sig) else {
            return false;
        };
        let Some(rt) = recv.typ(objects) else {
            return false;
        };
        let types = &self.prog.type_arena;
        match types.get(rt) {
            TypeData::Named(_) => named_obj(types, rt).name(objects) == "Closer",
            _ => false,
        }
    }

    /// `isBodyProperlyHandled`.
    fn body_properly_handled(&mut self, f: &Function, bop: InstrId) -> bool {
        for cc in refs(f, Value::Instr(bop)) {
            if self.is_close_call(f, cc) {
                if !self.check_consumption {
                    return true;
                }
                return self.has_consumption_for_body(f, bop);
            }
        }
        false
    }

    /// `hasConsumptionForBody`.
    fn has_consumption_for_body(&mut self, f: &Function, bop: InstrId) -> bool {
        for (_, b) in f.live_blocks() {
            for i in instrs(f, &b.instrs) {
                if let InstrData::Call(call) = f.instrs.get(i) {
                    if self.is_consumption_function(f, &call.call) && is_call_using_body(f, &call.call, bop) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// `isConsumptionFunction`.
    fn is_consumption_function(&self, f: &Function, common: &CallCommon) -> bool {
        let Some(callee) = static_callee(self.prog, f, common) else {
            return false;
        };
        let callee = self.prog.functions.get(callee);
        // `callee.Pkg != nil` is not checked: guff-ssa leaves `pkg` empty for
        // every function of a dependency, and the wrappers upstream's check
        // excludes (`$bound`, `$thunk`) are of methods, never of these
        // package-level functions.
        let Some(obj) = callee.object else {
            return false;
        };
        let name = obj.name(&self.prog.object_arena);
        matches!(
            (self.obj_pkg_path(obj), name),
            (Some("io"), "Copy" | "ReadAll")
                | (Some("io/ioutil"), "ReadAll")
                | (Some("encoding/json"), "NewDecoder")
                | (Some("bufio"), "NewScanner" | "NewReader")
                | (Some("compress/gzip"), "NewReader")
        )
    }

    /// The `httptest.ResponseRecorder.Result` exemption in `isopen`.
    fn is_httptest_result(&mut self, f: &Function, common: &CallCommon) -> bool {
        let Some(callee) = static_callee(self.prog, f, common) else {
            return false;
        };
        // `callee.Name()` of the *function*: a method value's `Result$bound`
        // and a method expression's `Result$thunk` wrappers are not exempt
        // upstream (their `Pkg` is nil too). guff-ssa leaves `pkg` empty for
        // every function of a dependency, so the name alone tells them apart.
        let cf = self.prog.functions.get(callee);
        if cf.name != "Result" {
            return false;
        }
        let Some(obj) = cf.object else {
            return false;
        };
        let objects = &self.prog.object_arena;
        let Some(pkg) = obj.pkg(objects) else {
            return false;
        };
        if self.prog.package_arena.get(pkg).name() != "httptest" {
            return false;
        }
        let Some(sig) = obj.typ(objects) else {
            return false;
        };
        let Some(recv) = signature_recv(&self.prog.type_arena, sig) else {
            return false;
        };
        let Some(rt) = recv.typ(objects) else {
            return false;
        };
        self.ts(rt) == "*net/http/httptest.ResponseRecorder"
    }

    /// `responseHandledByDirective`: the static callee is declared with a
    /// `//bodyclose:handled` doc comment, so the response it returns is the
    /// callee's to close. Upstream finds the declaration by the position of
    /// the callee's object; guff's dependency objects carry no position, so it
    /// is found by name (and receiver type name) in the declaring package's
    /// files.
    fn handled_by_directive(&self, f: &Function, common: &CallCommon) -> bool {
        let Some(obj) = self.callee_func_obj(f, common) else {
            return false;
        };
        let Some(path) = self.obj_pkg_path(obj) else {
            return false;
        };
        // The standard library declares no such directive.
        if !path.split('/').next().is_some_and(|first| first.contains('.'))
            && path != self.pass.pkg().pkg_path
        {
            return false;
        }
        let objects = &self.prog.object_arena;
        let types = &self.prog.type_arena;
        let recv = obj
            .typ(objects)
            .and_then(|sig| signature_recv(types, sig))
            .and_then(|r| r.typ(objects))
            .map(|t| {
                let t = match types.get(t) {
                    TypeData::Pointer(p) => p.elem(),
                    _ => t,
                };
                match types.get(t) {
                    TypeData::Named(_) => named_obj(types, t).name(objects).to_string(),
                    _ => String::new(),
                }
            })
            .unwrap_or_default();
        let name = obj.name(objects).to_string();
        handled_decls(self.pass, path).contains(&(recv, name))
    }

    /// `noImportedNetHTTP`: the file declaring `f` does not import
    /// `net/http`. Anonymous functions have no object, so for the closures
    /// `isopen` asks about this is false.
    fn no_imported_net_http(&mut self, fid: FuncId) -> bool {
        let Some(obj) = self.prog.functions.get(fid).object else {
            return false;
        };
        let pos = obj.pos(&self.prog.object_arena);
        let Some((idx, file)) = self
            .pass
            .files()
            .iter()
            .enumerate()
            .find(|(_, file)| file.file_start.0 as u32 <= pos && pos <= file.file_end.0 as u32)
        else {
            return false;
        };
        if let Some(&skip) = self.skip_file.get(&idx) {
            return skip;
        }
        let imports = file.imports.iter().any(|spec| {
            guff_types::resolver::validated_import_path(&spec.path.value).is_ok_and(|path| {
                path.rsplit_once("/vendor/").map_or(path.as_str(), |(_, rest)| rest) == HTTP_PKG
            })
        });
        self.skip_file.insert(idx, !imports);
        !imports
    }

    /// `isopen`.
    fn isopen(&mut self, fid: FuncId, iid: InstrId) -> bool {
        let prog = self.prog;
        let f = prog.functions.get(fid);
        if !self.req_call(f, iid) {
            return false;
        }
        let InstrData::Call(call) = f.instrs.get(iid) else {
            return false;
        };
        if self.handled_by_directive(f, &call.call) {
            return false;
        }
        let c_refs = refs(f, Value::Instr(iid));
        if c_refs.is_empty() {
            return true;
        }
        // httptest.ResponseRecorder is not needed closing the response body
        // because no-op.
        if self.is_httptest_result(f, &call.call) {
            return false;
        }

        for c_ref in c_refs {
            let Some(val) = self.res_val(f, c_ref) else {
                continue;
            };
            self.learn_body_typ(f, val);
            let res_refs = refs(f, val);
            if res_refs.is_empty() {
                return true;
            }
            for res_ref in res_refs {
                match f.instrs.get(res_ref) {
                    // Call in closure function / response is a global variable.
                    InstrData::Store(st) => {
                        if matches!(st.addr, Value::Global(_)) {
                            // Referrers for globals are always nil, so skip.
                            return false;
                        }
                        let a_refs = refs(f, st.addr);
                        if a_refs.is_empty() {
                            return true;
                        }
                        for aref in a_refs {
                            match f.instrs.get(aref) {
                                InstrData::MakeClosure(c) => {
                                    let cf = c.fn_;
                                    if self.no_imported_net_http(cf) {
                                        return false;
                                    }
                                    let called = is_closure_called(f, aref);
                                    return self.called_in_func(cf, called);
                                }
                                // Case when calling Close() from struct field or method.
                                InstrData::Store(s2) => {
                                    let Value::Instr(fa) = s2.addr else {
                                        continue;
                                    };
                                    if !matches!(f.instrs.get(fa), InstrData::FieldAddr(_)) {
                                        continue;
                                    }
                                    let Some(block) = block_instrs_of(f, fa) else {
                                        continue;
                                    };
                                    for b_ref in instrs(f, block) {
                                        if !self.body_op(f, b_ref) {
                                            continue;
                                        }
                                        for ccall in refs(f, Value::Instr(b_ref)) {
                                            if self.is_close_call(f, ccall) {
                                                return false;
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    // Indirect function call.
                    InstrData::Call(_) | InstrData::Defer(_) => {
                        let common = common_of(f.instrs.get(res_ref)).expect("call");
                        let Value::Function(callee) = common.value else {
                            continue;
                        };
                        if !self.descending.insert(callee) {
                            continue;
                        }
                        let g = prog.functions.get(callee);
                        let mut verdict = None;
                        'walk: for (_, b) in g.live_blocks() {
                            for i in instrs(g, &b.instrs) {
                                if self.is_close_call(g, i) {
                                    verdict = Some(false);
                                    break 'walk;
                                }
                                if self.isopen(callee, i) {
                                    verdict = Some(true);
                                    break 'walk;
                                }
                            }
                        }
                        self.descending.remove(&callee);
                        if let Some(v) = verdict {
                            return v;
                        }
                    }
                    // Normal reference to response entity.
                    InstrData::FieldAddr(_) => {
                        if let Some(v) = self.body_ops_verdict(f, res_ref) {
                            return v;
                        }
                    }
                    // Called in the higher-level block.
                    InstrData::Phi(_) => {
                        for b_ref in refs(f, Value::Instr(res_ref)) {
                            if matches!(f.instrs.get(b_ref), InstrData::FieldAddr(_)) {
                                if let Some(v) = self.body_ops_verdict(f, b_ref) {
                                    return v;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        true
    }

    /// The loop over a `FieldAddr`'s referrers shared by the `FieldAddr` and
    /// `Phi` cases of `isopen`: `Some(true)` for a body load nobody uses,
    /// `Some(false)` for a properly handled one.
    fn body_ops_verdict(&mut self, f: &Function, field_addr: InstrId) -> Option<bool> {
        for b_ref in refs(f, Value::Instr(field_addr)) {
            if !self.body_op(f, b_ref) {
                continue;
            }
            if refs(f, Value::Instr(b_ref)).is_empty() {
                return Some(true);
            }
            if self.body_properly_handled(f, b_ref) {
                return Some(false);
            }
        }
        None
    }

    /// `calledInFunc`: decided by the closure's first instruction that is not
    /// a `UnOp`, or by the first `UnOp` whose body is closed.
    fn called_in_func(&mut self, fid: FuncId, called: bool) -> bool {
        let prog = self.prog;
        let f = prog.functions.get(fid);
        for (_, b) in f.live_blocks() {
            for iid in instrs(f, &b.instrs) {
                match f.instrs.get(iid) {
                    InstrData::UnOp(_) => {
                        let u_refs = refs(f, Value::Instr(iid));
                        if u_refs.is_empty() {
                            return true;
                        }
                        for r in u_refs {
                            if !f.instrs.get(r).is_value() || !self.is_ptr_to_read_closer(f, r) {
                                continue;
                            }
                            for vref in refs(f, Value::Instr(r)) {
                                if !matches!(f.instrs.get(vref), InstrData::UnOp(_)) {
                                    continue;
                                }
                                let vv = refs(f, Value::Instr(vref));
                                if vv.is_empty() {
                                    return true;
                                }
                                for v in vv {
                                    if let InstrData::Call(c) = f.instrs.get(v) {
                                        if c.call.method.is_some_and(|m| {
                                            m.name(&prog.object_arena) == CLOSE_METHOD
                                        }) {
                                            return !called;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => return self.isopen(fid, iid) || !called,
                }
            }
        }
        false
    }

    /// `v.Type().(*types.Pointer)` whose element is the named `io.ReadCloser`.
    fn is_ptr_to_read_closer(&self, f: &Function, iid: InstrId) -> bool {
        let Some(t) = f.instrs.get(iid).result_type() else {
            return false;
        };
        let types = &self.prog.type_arena;
        let TypeData::Pointer(p) = types.get(t) else {
            return false;
        };
        let elem = p.elem();
        if !matches!(types.get(elem), TypeData::Named(_)) {
            return false;
        }
        let obj = named_obj(types, elem);
        obj.name(&self.prog.object_arena) == "ReadCloser" && self.obj_pkg_path(obj) == Some("io")
    }

    /// The `FuncLoop` skip: a function with a `*net/http.Response` result is
    /// not checked at all.
    fn returns_response(&mut self, f: &Function) -> bool {
        let Some(sig) = f.signature else {
            return false;
        };
        let Some(results) = signature_results(&self.prog.type_arena, sig) else {
            return false;
        };
        let n = tuple_len(&self.prog.type_arena, Some(results));
        for i in 0..n {
            let v = tuple_at(&self.prog.type_arena, results, i);
            if let Some(t) = v.typ(&self.prog.object_arena) {
                if self.ts(t) == RES_TYP {
                    return true;
                }
            }
        }
        false
    }
}

/// `isClosureCalled`.
fn is_closure_called(f: &Function, c: InstrId) -> bool {
    refs(f, Value::Instr(c))
        .iter()
        .any(|&r| matches!(f.instrs.get(r), InstrData::Call(_) | InstrData::Defer(_)))
}

/// `isCallUsingBody` / `isArgumentMatchingBody`.
fn is_call_using_body(f: &Function, call: &CallCommon, bop: InstrId) -> bool {
    let InstrData::UnOp(op) = f.instrs.get(bop) else {
        return false;
    };
    let Value::Instr(fa) = op.x else {
        return false;
    };
    let InstrData::FieldAddr(want) = f.instrs.get(fa) else {
        return false;
    };
    let same = |v: Value| -> bool {
        let Value::Instr(i) = v else {
            return false;
        };
        match f.instrs.get(i) {
            InstrData::FieldAddr(got) => got.x == want.x && got.field == want.field,
            _ => false,
        }
    };
    call.args.iter().any(|&arg| {
        let Value::Instr(i) = arg else {
            return false;
        };
        match f.instrs.get(i) {
            InstrData::FieldAddr(_) => same(arg),
            InstrData::UnOp(u) => same(u.x),
            InstrData::ChangeInterface(ci) => match ci.x {
                Value::Instr(u) => match f.instrs.get(u) {
                    InstrData::UnOp(u) => same(u.x),
                    _ => false,
                },
                _ => false,
            },
            _ => false,
        }
    })
}

/// `f.Block().Instrs` for the instruction `iid` of `f`.
fn block_instrs_of(f: &Function, iid: InstrId) -> Option<&[InstrId]> {
    f.live_blocks()
        .find(|(_, b)| b.instrs.contains(&iid))
        .map(|(_, b)| b.instrs.as_slice())
}

/// `(receiver type name, function name)` of every declaration in the package
/// at `path` whose doc comment has a line reading `bodyclose:handled`.
fn handled_decls(pass: &Pass<'_>, path: &str) -> std::sync::Arc<HashSet<(String, String)>> {
    use std::sync::{Arc, Mutex};
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<HashSet<(String, String)>>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().unwrap().get(path) {
        return hit.clone();
    }
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut queue: Vec<&guff_analysis::Package> = vec![pass.pkg()];
    while let Some(pkg) = queue.pop() {
        if pkg.pkg_path == path {
            files = if pkg.compiled_go_files.is_empty() {
                pkg.go_files.clone()
            } else {
                pkg.compiled_go_files.clone()
            };
            break;
        }
        for imp in pkg.imports.values() {
            if seen.insert(imp.id.clone()) {
                queue.push(imp);
            }
        }
    }
    let mut out = HashSet::new();
    for file in files {
        let Ok(src) = std::fs::read(&file) else {
            continue;
        };
        if memchr::memmem::find(&src, b"bodyclose:handled").is_none() {
            continue;
        }
        let fset = guff::position::FileSet::new();
        let name = file.to_string_lossy();
        let Ok(parsed) = guff::parser::parse_file(&fset, &name, &src, guff::parser::PARSE_COMMENTS) else {
            continue;
        };
        for decl in &parsed.decls {
            let guff::ast::Decl::FuncDecl(fd) = decl else {
                continue;
            };
            let Some(doc) = fd.doc.as_ref() else {
                continue;
            };
            let marked = doc.list.iter().any(|c| {
                c.text.strip_prefix("//").unwrap_or(&c.text).trim() == "bodyclose:handled"
            });
            if !marked {
                continue;
            }
            let recv = fd
                .recv
                .as_ref()
                .and_then(|r| r.list.first())
                .and_then(|f| f.ty.as_ref())
                .map(recv_base_name)
                .unwrap_or_default();
            out.insert((recv, fd.name.name.clone()));
        }
    }
    let out = Arc::new(out);
    cache.lock().unwrap().insert(path.to_string(), out.clone());
    out
}

/// `T` of a receiver written `T`, `*T`, `T[P]` or `*T[P]`.
fn recv_base_name(e: &Expr) -> String {
    match e {
        Expr::StarExpr(s) => recv_base_name(&s.x),
        Expr::ParenExpr(p) => recv_base_name(&p.x),
        Expr::IndexExpr(i) => recv_base_name(&i.x),
        Expr::IndexListExpr(i) => recv_base_name(&i.x),
        Expr::Ident(id) => id.name.clone(),
        _ => String::new(),
    }
}
/// Whether the package being analysed lists `net/http` among its own imports.
///
/// Upstream's `run` begins with
///
/// ```go
/// r.resObj = analysisutil.LookupFromImports(pass.Pkg.Imports(), "net/http", "Response")
/// if r.resObj == nil {
///     return nil, nil // skip checking
/// }
/// ```
///
/// and `LookupFromImports` (`gostaticanalysis/analysisutil`) walks
/// `pass.Pkg.Imports()` — the package's **direct** imports, with no
/// transitivity. So a package that only reaches `*http.Response` through a
/// dependency is skipped whole, whatever its code looks like: scaleway-cli's
/// `internal/gotty` dials with `gorilla/websocket`, never names `net/http`, and
/// upstream reports nothing there. Ten call shapes agreed between the two tools
/// before this gate went in; the divergence was never the shape.
///
/// A Go package's imports are the union of its files', which is what this
/// walks. `pass.files()` includes the `_test.go` files for a test-augmented
/// package, as `pass.Pkg.Imports()` does.
fn imports_net_http(pass: &Pass<'_>) -> bool {
    pass.files().iter().any(|file| {
        file.imports.iter().any(|spec| {
            // `Imports()` holds resolved packages: the literal's decoded
            // value (`"net/\x68ttp"`, `` `net/http` ``), and nothing for an
            // invalid path.
            let Ok(path) = guff_types::resolver::validated_import_path(&spec.path.value) else {
                return false;
            };
            // `analysisutil.RemoveVendor`.
            let path = path.rsplit_once("/vendor/").map_or(path.as_str(), |(_, rest)| rest);
            path == HTTP_PKG
        })
    })
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    if !imports_net_http(pass) {
        return Ok(None);
    }

    let check_consumption = pass
        .settings::<BodycloseOptions>("bodyclose")
        .is_some_and(|o| o.check_consumption);
    let msg = if check_consumption { MSG_CLOSE_AND_CONSUME } else { MSG_CLOSE };

    let mut pending: Vec<u32> = Vec::new();
    {
        let pass_ref: &Pass<'_> = pass;
        let ir = pass_ref
            .result_of::<BuildIrResult>(buildir::analyzer())
            .ok_or_else(|| "bodyclose requires the buildir analyzer".to_string())?;
        let prog: &Program = &ir.prog;
        let mut r = Runner {
            pass: pass_ref,
            prog,
            check_consumption,
            type_strings: HashMap::new(),
            skip_file: HashMap::new(),
            descending: HashSet::new(),
            body_typ: None,
        };
        for &fid in ir.src_funcs_with_methods() {
            let f = prog.functions.get(fid);
            // Skip if the function is just referenced.
            if r.returns_response(f) {
                continue;
            }
            for (_, b) in f.live_blocks() {
                for &iid in &b.instrs {
                    if r.isopen(fid, iid) {
                        let pos = f.pos(iid);
                        if pos.is_valid() {
                            pending.push(pos.0 as u32);
                        }
                    }
                }
            }
        }
    }
    for pos in pending {
        pass.reportf(pos, msg);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "bodyclose",
        doc: "checks whether HTTP response body is closed successfully",
        url: "https://github.com/timakin/bodyclose",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![buildir::analyzer()],
        fact_types: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzer_metadata() {
        let a = analyzer();
        assert_eq!(a.name, "bodyclose");
        assert!(!a.doc.is_empty());
    }

    #[test]
    fn default_options_off() {
        assert!(!BodycloseOptions::default().check_consumption);
    }
}
