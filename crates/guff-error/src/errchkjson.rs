//! Port of [`github.com/breml/errchkjson`](https://github.com/breml/errchkjson).
//!
//! Defaults match golangci-lint: `omit-safe` (= `!check-error-free-encoding`) is
//! **true**, so unnecessary checks on safe encodings are not reported.
//! Settings: `linters.settings.errchkjson.check-error-free-encoding` /
//! `report-no-exported`.

use std::collections::HashSet;
use std::sync::OnceLock;

use guff::ast::{AssignStmt, CallExpr, Expr, Ident};
use guff::walk::{self, NodeRef};
use guff_analysis::code;
use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_types::alias::unalias_readonly;
use guff_types::arena::{ObjectData, TypeArena, TypeData, TypeId};
use guff_types::array::array_elem;
use guff_types::basic::{basic_info, basic_kind, BasicKind, IS_BOOLEAN, IS_COMPLEX, IS_INTEGER, IS_STRING};
use guff_types::lookup::{lookup_field_or_method, LookupResult};
use guff_types::map::{map_elem, map_key};
use guff_types::pointer::pointer_elem;
use guff_types::r#struct::{struct_field, struct_num_fields, struct_tag};
use guff_types::slice::slice_elem;
use guff_types::operand::OperandMode;
use guff_types::selection::SelectionKind;
use guff_types::typestring::type_string;

use crate::util::{type_of, unparen};

/// Pass-time options from `linters.settings.errchkjson`.
///
/// golangci maps `check-error-free-encoding` → `omit-safe: !check-error-free-encoding`.
#[derive(Debug, Clone, Copy)]
pub struct ErrchkjsonOptions {
    /// When true, skip "checked but safe" reports (golangci default).
    pub omit_safe: bool,
    /// When true, report structs with no exported JSON fields.
    pub report_no_exported: bool,
}

impl Default for ErrchkjsonOptions {
    fn default() -> Self {
        Self {
            omit_safe: true,
            report_no_exported: false,
        }
    }
}

#[derive(Copy, Clone, Eq, PartialEq)]
enum ErrorTarget {
    /// The error is assigned to `_` or the call is a statement.
    BlankIdentifier,
    /// The error is assigned to a variable.
    VariableAssignment,
    /// The error is used in any other way (an argument, a comparison, an
    /// element of a composite literal).
    ErrorUsed,
}

enum JsonErr {
    Unsupported(String),
    NoExported,
    Unsafe(String),
}

impl std::fmt::Display for JsonErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JsonErr::Unsupported(s) | JsonErr::Unsafe(s) => write!(f, "{s}"),
            JsonErr::NoExported => write!(f, "struct does not export any field"),
        }
    }
}

fn json_tag_name(tag: &str) -> Option<&str> {
    // reflect.StructTag.Get("json") — tags are raw like `json:"name,omitempty" xml:"..."`.
    for part in tag.split_whitespace() {
        let Some((key, val)) = part.split_once(':') else {
            continue;
        };
        if key != "json" {
            continue;
        }
        let val = val.trim_matches('"');
        return Some(val.split(',').next().unwrap_or(val));
    }
    None
}

fn has_marshaler_method(pass: &Pass<'_>, typ: TypeId, name: &str) -> bool {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let mut types = artifacts.types.clone();
    match lookup_field_or_method(
        &mut types,
        &artifacts.objects,
        &artifacts.packages,
        typ,
        true,
        None,
        name,
    ) {
        LookupResult::Found { obj, .. } => matches!(artifacts.objects.get(obj), ObjectData::Func(_)),
        _ => false,
    }
}

fn implements_text_or_json_marshaler(pass: &Pass<'_>, typ: TypeId) -> bool {
    has_marshaler_method(pass, typ, "MarshalJSON")
        || has_marshaler_method(pass, typ, "MarshalText")
}

fn type_name_string(pass: &Pass<'_>, typ: TypeId) -> String {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return "<unknown>".into();
    };
    type_string(
        &artifacts.types,
        &artifacts.objects,
        &artifacts.packages,
        typ,
        None,
    )
}

fn json_safe_map_key(pass: &Pass<'_>, typ: TypeId) -> Result<(), JsonErr> {
    if implements_text_or_json_marshaler(pass, typ) {
        return Err(JsonErr::Unsafe(format!(
            "unsafe type `{}` as map key found",
            type_name_string(pass, typ)
        )));
    }
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return Err(JsonErr::Unsafe("unsafe type as map key found".into()));
    };
    let ut = typ.underlying(&artifacts.types);
    match artifacts.types.get(ut) {
        TypeData::Basic(_) => {
            let info = basic_info(&artifacts.types, ut);
            if info.contains(IS_STRING)
                && type_name_string(pass, typ) == "encoding/json.Number"
            {
                return Err(JsonErr::Unsafe(format!(
                    "unsafe type `{}` as map key found",
                    type_name_string(pass, typ)
                )));
            }
            if info.contains(IS_INTEGER) || info.contains(IS_STRING) {
                return Ok(());
            }
            Err(JsonErr::Unsupported(format!(
                "unsupported type `{}` as map key found",
                type_name_string(pass, typ)
            )))
        }
        TypeData::Interface(_) => Err(JsonErr::Unsafe(format!(
            "unsafe type `{}` as map key found",
            type_name_string(pass, typ)
        ))),
        _ => Err(JsonErr::Unsupported(format!(
            "unsupported type `{}` as map key found",
            type_name_string(pass, typ)
        ))),
    }
}

fn json_safe(
    pass: &Pass<'_>,
    typ: TypeId,
    level: usize,
    seen: &mut HashSet<TypeId>,
    report_no_exported: bool,
) -> Result<(), JsonErr> {
    if !seen.insert(typ) {
        return Ok(());
    }
    if implements_text_or_json_marshaler(pass, typ) {
        return Err(JsonErr::Unsafe(format!(
            "unsafe type `{}` found",
            type_name_string(pass, typ)
        )));
    }
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return Err(JsonErr::Unsafe("unsafe type found".into()));
    };
    let ut = typ.underlying(&artifacts.types);
    match artifacts.types.get(ut) {
        TypeData::Basic(_) => {
            let info = basic_info(&artifacts.types, ut);
            if info.contains(IS_BOOLEAN) || info.contains(IS_INTEGER) || info.contains(IS_STRING) {
                if info.contains(IS_STRING)
                    && type_name_string(pass, typ) == "encoding/json.Number"
                {
                    return Err(JsonErr::Unsafe(format!(
                        "unsafe type `{}` found",
                        type_name_string(pass, typ)
                    )));
                }
                return Ok(());
            }
            if info.contains(IS_COMPLEX) {
                return Err(JsonErr::Unsupported(format!(
                    "unsupported type `{}` found",
                    basic_kind(&artifacts.types, ut).name_like()
                )));
            }
            match basic_kind(&artifacts.types, ut) {
                BasicKind::UntypedNil => Ok(()),
                BasicKind::UnsafePointer => Err(JsonErr::Unsupported(format!(
                    "unsupported type `{}` found",
                    type_name_string(pass, ut)
                ))),
                _ => Err(JsonErr::Unsafe(format!(
                    "unsafe type `{}` found",
                    type_name_string(pass, ut)
                ))),
            }
        }
        TypeData::Array(_) => json_safe(
            pass,
            array_elem(&artifacts.types, ut),
            level + 1,
            seen,
            report_no_exported,
        ),
        TypeData::Slice(_) => json_safe(
            pass,
            slice_elem(&artifacts.types, ut),
            level + 1,
            seen,
            report_no_exported,
        ),
        TypeData::Struct(_) => {
            let n = struct_num_fields(&artifacts.types, ut);
            let mut exported = 0usize;
            for i in 0..n {
                let field = struct_field(&artifacts.types, ut, i);
                if !field.exported(&artifacts.objects) {
                    continue;
                }
                let tag = struct_tag(&artifacts.types, ut, i);
                if json_tag_name(tag) == Some("-") {
                    continue;
                }
                let Some(ft) = field.typ(&artifacts.objects) else {
                    continue;
                };
                json_safe(pass, ft, level + 1, seen, report_no_exported)?;
                exported += 1;
            }
            if report_no_exported && level == 0 && exported == 0 {
                return Err(JsonErr::NoExported);
            }
            Ok(())
        }
        TypeData::Pointer(_) => json_safe(
            pass,
            pointer_elem(&artifacts.types, ut),
            level + 1,
            seen,
            report_no_exported,
        ),
        TypeData::Map(_) => {
            json_safe_map_key(pass, map_key(&artifacts.types, ut))?;
            json_safe(
                pass,
                map_elem(&artifacts.types, ut),
                level + 1,
                seen,
                report_no_exported,
            )
        }
        TypeData::Chan(_) | TypeData::Signature(_) => Err(JsonErr::Unsupported(format!(
            "unsupported type `{}` found",
            type_name_string(pass, ut)
        ))),
        _ => Err(JsonErr::Unsafe(format!(
            "unsafe type `{}` found",
            type_name_string(pass, typ)
        ))),
    }
}

trait BasicKindName {
    fn name_like(self) -> &'static str;
}

impl BasicKindName for BasicKind {
    fn name_like(self) -> &'static str {
        match self {
            BasicKind::Complex64 => "complex64",
            BasicKind::Complex128 => "complex128",
            BasicKind::UnsafePointer => "unsafe.Pointer",
            _ => "basic",
        }
    }
}

/// Upstream `evaluateMarshalErrorTarget`: only a bare `_` (no parentheses)
/// discards the error.
fn evaluate_error_target(n: &Expr) -> ErrorTarget {
    match n {
        Expr::Ident(id) => ident_error_target(id),
        _ => ErrorTarget::VariableAssignment,
    }
}

fn ident_error_target(id: &Ident) -> ErrorTarget {
    if id.name == "_" {
        ErrorTarget::BlankIdentifier
    } else {
        ErrorTarget::VariableAssignment
    }
}

fn peel_pointer(types: &TypeArena, typ: TypeId) -> TypeId {
    let typ = unalias_readonly(types, typ);
    match types.get(typ) {
        TypeData::Pointer(_) => pointer_elem(types, typ),
        _ => typ,
    }
}

/// Upstream `jsonFunc`: a JSON encoding function errchkjson checks.
///
/// Only the encoding/json (v1) functions are listed; encoding/json/v2 is
/// Phase 10 ledger errchkjson #4.
#[derive(Clone, Copy)]
struct JsonFunc {
    /// Index of the argument that is encoded.
    arg_idx: usize,
    /// Index of the error among the returned values.
    err_idx: usize,
    /// The function may fail for reasons unrelated to the encoded type (an
    /// `io.Writer`), so a checked error is never reported as unnecessary.
    always_omit_safe: bool,
    /// Called as a method expression: the receiver is the first argument.
    method_expr: bool,
}

/// Upstream `jsonFuncs`, keyed by `types.Func.FullName()`.
///
/// This must not use `code::call_name`: that spells the Encoder method
/// `encoding/json.Encode`, a name Go never produces, and every
/// `(*encoding/json.Encoder).Encode` went unreported while the `Marshal`
/// arms, being package functions, looked perfectly healthy.
fn json_func(name: &str) -> Option<JsonFunc> {
    let (arg_idx, err_idx, always_omit_safe) = match name {
        "encoding/json.Marshal" | "encoding/json.MarshalIndent" => (0, 1, false),
        "(*encoding/json.Encoder).Encode" => (0, 0, true),
        _ => return None,
    };
    Some(JsonFunc {
        arg_idx,
        err_idx,
        always_omit_safe,
        method_expr: false,
    })
}

/// Upstream `jsonFuncCall`: `expr` is a call of one of the JSON encoding
/// functions. Parentheses and type conversions around the call
/// (`error(enc.Encode(v))`) are peeled off.
fn json_func_call<'a>(pass: &Pass<'_>, expr: &'a Expr) -> Option<(&'a CallExpr, String, JsonFunc)> {
    let Expr::CallExpr(call) = unparen(expr) else {
        return None;
    };
    json_func_call_from(pass, call)
}

fn json_func_call_from<'a>(
    pass: &Pass<'_>,
    mut call: &'a CallExpr,
) -> Option<(&'a CallExpr, String, JsonFunc)> {
    let info = pass.types_info()?;
    while call.args.len() == 1
        && info
            .types
            .get(&call.fun.id())
            .is_some_and(|tv| tv.mode == OperandMode::TypeExpr)
    {
        let Expr::CallExpr(inner) = unparen(&call.args[0]) else {
            return None;
        };
        call = inner;
    }
    let name = code::callee_full_name(pass, call)?;
    let mut jf = json_func(&name)?;
    if let Expr::SelectorExpr(sel) = unparen(&call.fun) {
        if info
            .selections
            .get(&sel.id)
            .is_some_and(|s| s.kind() == SelectionKind::MethodExpr)
        {
            jf.arg_idx += 1;
            jf.method_expr = true;
        }
    }
    Some((call, name, jf))
}

/// Upstream `callArgTypes`. For encoding/json a multi-value argument is only
/// expanded for method expressions (`(*json.Encoder).Encode(f())`).
fn call_arg_types(pass: &Pass<'_>, call: &CallExpr, expand_tuple: bool) -> Vec<Option<TypeId>> {
    if expand_tuple && call.args.len() == 1 {
        if let (Some(artifacts), Some(t)) = (pass.pkg().type_artifacts.as_ref(), type_of(pass, &call.args[0])) {
            if let TypeData::Tuple(tuple) = artifacts.types.get(t) {
                return (0..tuple.len())
                    .map(|i| tuple.at(i).typ(&artifacts.objects))
                    .collect();
            }
        }
    }
    call.args.iter().map(|a| type_of(pass, a)).collect()
}

fn handle_json_marshal(
    pass: &Pass<'_>,
    call: &CallExpr,
    fn_name: &str,
    jf: JsonFunc,
    error_target: ErrorTarget,
    options: ErrchkjsonOptions,
    pending: &mut Vec<(u32, String)>,
) {
    let arg_types = call_arg_types(pass, call, jf.method_expr);
    if arg_types.len() <= jf.arg_idx {
        return;
    }
    let omit_safe = options.omit_safe || jf.always_omit_safe;
    let pos = call.pos().0 as u32;
    let Some(mut typ) = arg_types[jf.arg_idx] else {
        if error_target == ErrorTarget::BlankIdentifier {
            pending.push((
                pos,
                format!(
                    "Type of argument to `{fn_name}` could not be evaluated and error return value is not checked"
                ),
            ));
        }
        return;
    };
    if let Some(artifacts) = pass.pkg().type_artifacts.as_ref() {
        typ = peel_pointer(&artifacts.types, typ);
    }

    let mut seen = HashSet::new();
    let err = json_safe(pass, typ, 0, &mut seen, options.report_no_exported);
    // Upstream `jsonSafeArg` returns the no-exported verdict next to the
    // error, and the error stays set: an unchecked call is then also
    // reported as "is not checked: struct does not export any field".
    if matches!(err, Err(JsonErr::NoExported)) {
        pending.push((
            pos,
            format!("Error argument passed to `{fn_name}` does not contain any exported field"),
        ));
    }
    match &err {
        Err(JsonErr::Unsupported(msg)) => {
            pending.push((pos, format!("`{fn_name}` for {msg}")));
            return;
        }
        Err(e) => {
            // Only care about unsafe types if they are assigned to the blank identifier.
            if error_target == ErrorTarget::BlankIdentifier {
                pending.push((
                    pos,
                    format!("Error return value of `{fn_name}` is not checked: {e}"),
                ));
            }
        }
        Ok(()) => {}
    }
    if err.is_ok() && error_target == ErrorTarget::VariableAssignment && !omit_safe {
        pending.push((
            pos,
            format!("Error return value of `{fn_name}` is checked but passed argument is safe"),
        ));
    }
    if err.is_ok() && error_target == ErrorTarget::BlankIdentifier && omit_safe {
        pending.push((
            pos,
            format!("Error return value of `{fn_name}` is not checked"),
        ));
    }
}

/// Upstream's `inspect` family (errchkjson v0.5.0).
struct Inspector<'p, 'q> {
    pass: &'p Pass<'q>,
    options: ErrchkjsonOptions,
    pending: Vec<(u32, String)>,
}

impl<'p, 'q> Inspector<'p, 'q> {
    /// Upstream `inspect`: the `ast.Inspect` callback. Returns false when the
    /// children of `n` must not be visited.
    fn node(&mut self, n: NodeRef<'_>) -> bool {
        match n {
            NodeRef::ReturnStmt(ret) => {
                // A returned error is the caller's: the call itself is not
                // checked, but function literals and nested calls are.
                for result in &ret.results {
                    if let Some((call, _, _)) = json_func_call(self.pass, result) {
                        self.inspect_call(call);
                        continue;
                    }
                    self.inspect_exprs(std::slice::from_ref(result));
                }
                false
            }
            NodeRef::ExprStmt(st) => !self.inspect_json_call_expr(&st.x, ErrorTarget::BlankIdentifier),
            NodeRef::DeferStmt(st) => !self.inspect_json_call(&st.call, ErrorTarget::BlankIdentifier),
            NodeRef::GoStmt(st) => !self.inspect_json_call(&st.call, ErrorTarget::BlankIdentifier),
            // A JSON call in any other position than a statement or an
            // assignment (a function argument, a comparison, a switch tag, an
            // element of a composite literal) uses the returned error.
            NodeRef::CallExpr(call) => !self.inspect_json_call(call, ErrorTarget::ErrorUsed),
            NodeRef::AssignStmt(AssignStmt { lhs, rhs, .. }) => self.inspect_assignment(
                lhs.len(),
                |i| evaluate_error_target(&lhs[i]),
                lhs,
                rhs,
                false,
            ),
            NodeRef::ValueSpec(spec) => self.inspect_assignment(
                spec.names.len(),
                |i| ident_error_target(&spec.names[i]),
                &[],
                &spec.values,
                true,
            ),
            _ => true,
        }
    }

    /// Upstream `inspectAssignment`. `lhs` is only walked for nested calls;
    /// a var declaration's names (plain identifiers) hold none.
    fn inspect_assignment(
        &mut self,
        lhs_len: usize,
        target: impl Fn(usize) -> ErrorTarget,
        lhs: &[Expr],
        rhs: &[Expr],
        value_spec: bool,
    ) -> bool {
        if rhs.len() == 1 {
            let Some((call, name, jf)) = json_func_call(self.pass, &rhs[0]) else {
                return true;
            };
            if lhs_len <= jf.err_idx {
                return true;
            }
            let mut error_target = target(jf.err_idx);
            // For backwards compatibility, var declarations of
            // encoding/json.Marshal and encoding/json.MarshalIndent are not
            // reported when the error is checked but the argument is safe.
            if value_spec && !jf.always_omit_safe && error_target == ErrorTarget::VariableAssignment {
                error_target = ErrorTarget::ErrorUsed;
            }
            self.handle(call, &name, jf, error_target);
            self.inspect_call(call);
            self.inspect_exprs(lhs);
            return false;
        }
        if lhs_len != rhs.len() {
            return true;
        }
        // Multi-value assignment (`n, err := 0, enc.Encode(v)`): only
        // functions returning just the error fit.
        for (i, expr) in rhs.iter().enumerate() {
            if let Some((call, name, jf)) = json_func_call(self.pass, expr) {
                if jf.err_idx == 0 {
                    self.handle(call, &name, jf, target(i));
                    self.inspect_call(call);
                    continue;
                }
            }
            self.inspect_exprs(std::slice::from_ref(expr));
        }
        self.inspect_exprs(lhs);
        false
    }

    fn handle(&mut self, call: &CallExpr, name: &str, jf: JsonFunc, target: ErrorTarget) {
        handle_json_marshal(self.pass, call, name, jf, target, self.options, &mut self.pending);
    }

    /// Upstream `inspectJSONCall` for an expression (an `ExprStmt`).
    fn inspect_json_call_expr(&mut self, expr: &Expr, target: ErrorTarget) -> bool {
        let Some((call, name, jf)) = json_func_call(self.pass, expr) else {
            return false;
        };
        self.handle(call, &name, jf, target);
        self.inspect_call(call);
        true
    }

    /// Upstream `inspectJSONCall`: false, without inspecting anything, when
    /// `call` is not a JSON encoding call.
    fn inspect_json_call(&mut self, call: &CallExpr, target: ErrorTarget) -> bool {
        let Some((call, name, jf)) = json_func_call_from(self.pass, call) else {
            return false;
        };
        self.handle(call, &name, jf, target);
        self.inspect_call(call);
        true
    }

    /// Upstream `inspectCall`: the callee (with a method's receiver) and the
    /// arguments, but not the call itself.
    fn inspect_call(&mut self, call: &CallExpr) {
        self.inspect_exprs(std::slice::from_ref(&*call.fun));
        self.inspect_exprs(&call.args);
    }

    /// Upstream `inspectExprs`: function literals are inspected like any
    /// other code.
    fn inspect_exprs(&mut self, exprs: &[Expr]) {
        for e in exprs {
            // ast.Inspect: false prunes only the current node's children.
            walk::inspect(walk::expr_ref(e), |n| match n {
                Some(n) => self.node(n),
                None => true,
            });
        }
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "errchkjson requires inspect analyzer".to_string())?;

    let options = pass
        .settings::<ErrchkjsonOptions>("errchkjson")
        .copied()
        .unwrap_or_default();

    let pending = {
        let pass: &Pass<'_> = pass;
        let mut ins = Inspector {
            pass,
            options,
            pending: Vec::new(),
        };
        for file in pass.files() {
            // Upstream uses ast.Inspect: returning false skips children of the
            // current node only. walk::preorder would abort the whole file.
            walk::inspect(NodeRef::File(file), |n| match n {
                Some(n) => ins.node(n),
                None => true,
            });
        }
        ins.pending
    };
    for (pos, message) in pending {
        pass.reportf(pos, message);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "errchkjson",
        doc: "Checks types passed to json encoding functions for unsupported types and unchecked errors",
        url: "https://github.com/breml/errchkjson",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}
