//! Gosec **G122** — a filesystem operation inside a `filepath.Walk` /
//! `WalkDir` / `fs.WalkDir` callback, on a path derived from the one the walk
//! handed in (SSA).
//!
//! Port of securego/gosec v2.30.0 `analyzers/walk_symlink_race.go`.
//!
//! Two questions, both asked of SSA values. *Which functions is this callback?*
//! follows a function, a closure, a phi, a type change and a load, so a literal
//! held by a local is the literal, while one in a cell, a field or a global is
//! nothing. *Does this argument derive from the callback's first parameter?*
//! walks backwards, through a cell's stores as well.
//!
//! The SSA program and the `SrcFuncs` list come from [`crate::gosec_ssa`],
//! which builds them once for every SSA-based gosec analyzer.

use std::collections::HashSet;

use guff::token::Token;
use guff_analysis::callcheck::static_callee;
use guff_analysis::referrers;
use guff_ssa::function::Function;
use guff_ssa::ids::FuncId;
use guff_ssa::instr::{CallCommon, InstrData};
use guff_ssa::program::Program;
use guff_ssa::value::Value;
use guff_types::arena::TypeData;
use guff_types::basic::BasicKind;
use guff_types::TypeId;

use crate::gosec_g118::{
    call_common, callee_pkg_and_name, func_recv_type, resolve_value_funcs, unpacked_arg_count,
};
use crate::gosec_g119::value_depends_on;
use crate::gosec_g123::collect_analyzer_functions;

/// gosec `MaxDepth`.
const MAX_DEPTH: u32 = 20;

const MSG: &str = "G122: Filesystem operation in filepath.Walk/WalkDir callback uses race-prone path; consider root-scoped APIs (e.g. os.Root) to prevent symlink TOCTOU traversal";

/// Collects G122 out of the SSA build [`crate::gosec_ssa`] shares between the
/// gosec analyzers, appending `(pos, pos, message)` into `pending`.
pub(crate) fn collect_g122(
    prog: &Program,
    src_funcs: &[FuncId],
    pending: &mut Vec<(u32, u32, String)>,
) {
    // `issuesByPos`: a callback reached from three walks is one finding.
    let mut seen_pos: HashSet<u32> = HashSet::new();
    // Upstream rescans a callback per walk and dedupes the result; the scan
    // depends on nothing but the callback, so once is enough.
    let mut scanned: HashSet<FuncId> = HashSet::new();
    for fid in collect_analyzer_functions(prog, src_funcs) {
        let func = prog.functions.get(fid);
        for (_, block) in func.live_blocks() {
            for &iid in &block.instrs {
                let Some(common) = call_common(func.instrs.get(iid)) else {
                    continue;
                };
                let Some(&cb_arg) =
                    walk_callback_arg_index(prog, common).and_then(|i| common.args.get(i))
                else {
                    continue;
                };
                for cb in resolve_value_funcs(prog, fid, func, cb_arg) {
                    if scanned.insert(cb) {
                        scan_callback(prog, cb, &mut seen_pos, pending);
                    }
                }
            }
        }
    }
}

/// `walkCallbackArgIndex`.
fn walk_callback_arg_index(prog: &Program, common: &CallCommon) -> Option<usize> {
    match callee_pkg_and_name(prog, common)? {
        ("path/filepath", "Walk" | "WalkDir") => Some(1),
        ("io/fs", "WalkDir") => Some(2),
        _ => None,
    }
}

/// `scanCallbackForRaceSinks`, with its caller's test that the first parameter
/// is a string. Only the callback's own blocks: a literal nested in it sees the
/// path as a free variable, which is another value.
fn scan_callback(
    prog: &Program,
    cb: FuncId,
    seen_pos: &mut HashSet<u32>,
    pending: &mut Vec<(u32, u32, String)>,
) {
    let func = prog.functions.get(cb);
    let Some((pid, param)) = func.params.iter().next() else {
        return;
    };
    if !is_string_type(prog, param.typ) {
        return;
    }
    let path = Value::Param(pid);
    for (_, block) in func.live_blocks() {
        for &iid in &block.instrs {
            let Some(common) = call_common(func.instrs.get(iid)) else {
                continue;
            };
            let derives = filesystem_sink_arg_indexes(prog, common)
                .iter()
                .filter_map(|&i| common.args.get(i))
                .any(|&arg| path_depends_on(prog, func, arg, path, 0, &mut HashSet::new()));
            if !derives {
                continue;
            }
            // `instr.Pos()`: the parenthesis of a call, the keyword of a
            // `defer` or `go`.
            let pos = func.pos(iid);
            if pos.is_valid() && seen_pos.insert(pos.0 as u32) {
                pending.push((pos.0 as u32, pos.0 as u32, MSG.to_string()));
            }
        }
    }
}

/// `filesystemSinkArgIndexes`. The callee's name is all that is asked, so a
/// method of package os counts too — `f.Chmod(0)` is `Chmod` with the receiver
/// as argument 0 — except on `os.Root`.
fn filesystem_sink_arg_indexes(prog: &Program, common: &CallCommon) -> &'static [usize] {
    let indexes: &'static [usize] = match callee_pkg_and_name(prog, common) {
        Some((
            "os",
            "Open" | "OpenFile" | "Create" | "WriteFile" | "ReadFile" | "Remove" | "RemoveAll"
            | "Mkdir" | "MkdirAll" | "Chmod" | "Chown" | "Lchown" | "Chtimes",
        )) => &[0],
        Some(("os", "Rename" | "Symlink" | "Link")) => &[0, 1],
        Some(("io/ioutil", "ReadFile" | "WriteFile")) => &[0],
        _ => return &[],
    };
    let on_root = static_callee(common)
        .and_then(|f| func_recv_type(prog, prog.functions.get(f)))
        .is_some_and(|t| is_os_root_type(prog, t));
    if on_root {
        &[]
    } else {
        indexes
    }
}

/// `isOSRootType`: `os.Root` or a pointer to it.
fn is_os_root_type(prog: &Program, t: TypeId) -> bool {
    let t = match prog.type_arena.get(t) {
        TypeData::Pointer(p) => p.elem(),
        _ => t,
    };
    let TypeData::Named(named) = prog.type_arena.get(t) else {
        return false;
    };
    let obj = named.obj();
    obj.name(&prog.object_arena) == "Root"
        && obj
            .pkg(&prog.object_arena)
            .is_some_and(|p| prog.package_arena.get(p).path() == "os")
}

/// `isStringType`.
fn is_string_type(prog: &Program, t: TypeId) -> bool {
    matches!(
        prog.type_arena.get(t.underlying(&prog.type_arena)),
        TypeData::Basic(b) if b.kind() == BasicKind::String
    )
}

/// `pathDependsOn`: [`value_depends_on`] asked again at every step of a walk
/// that also goes through a `+`, a conversion and a cell's stores. A variadic
/// tail ends it: go/ssa hands the call a slice of a fresh array, so
/// `filepath.Join(root, path)` does not derive from `path`.
fn path_depends_on(
    prog: &Program,
    func: &Function,
    value: Value,
    target: Value,
    depth: u32,
    visited: &mut HashSet<Value>,
) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    if value == target {
        return true;
    }
    if !visited.insert(value) {
        return false;
    }
    if value_depends_on(prog, func, value, target, depth) {
        return true;
    }
    let Value::Instr(iid) = value else {
        return false;
    };
    match func.instrs.get(iid) {
        InstrData::BinOp(b) => {
            path_depends_on(prog, func, b.x, target, depth + 1, visited)
                || path_depends_on(prog, func, b.y, target, depth + 1, visited)
        }
        InstrData::Convert(c) => path_depends_on(prog, func, c.x, target, depth + 1, visited),
        InstrData::UnOp(u) => {
            path_depends_on(prog, func, u.x, target, depth + 1, visited)
                || (u.op == Token::MUL
                    && stored_values(func, u.x)
                        .any(|v| path_depends_on(prog, func, v, target, depth + 1, visited)))
        }
        InstrData::Call(c) => c.call.args[..unpacked_arg_count(prog, func, &c.call)]
            .iter()
            .any(|&a| path_depends_on(prog, func, a, target, depth + 1, visited)),
        _ => false,
    }
}

/// `storedValues`: what the stores through `ptr` put there. A global has no
/// referrers in go/ssa.
fn stored_values(func: &Function, ptr: Value) -> impl Iterator<Item = Value> + '_ {
    let refs = match ptr {
        Value::Global(_) => &[],
        _ => referrers(func, ptr),
    };
    refs.iter().filter_map(move |&r| match func.instrs.get(r) {
        InstrData::Store(st) if st.addr == ptr => Some(st.val),
        _ => None,
    })
}
