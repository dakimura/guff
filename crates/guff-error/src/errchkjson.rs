//! Port of [`github.com/breml/errchkjson`](https://github.com/breml/errchkjson).
//!
//! Defaults match golangci-lint: `omit-safe` (= `!check-error-free-encoding`) is
//! **true**, so unnecessary checks on safe encodings are not reported.
//! Settings: `linters.settings.errchkjson.check-error-free-encoding` /
//! `report-no-exported`.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use guff::ast::{AssignStmt, CallExpr, Expr, Ident};
use guff::doc::comment::{is_digit, is_letter};
use guff::walk::{self, NodeRef};
use guff_analysis::code;
use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_types::alias::unalias_readonly;
use guff_types::arena::{ObjectArena, ObjectData, ObjectId, PackageArena, TypeArena, TypeData, TypeId};
use guff_types::array::{array_elem, array_len};
use guff_types::basic::{basic_info, basic_kind, BasicKind, IS_BOOLEAN, IS_COMPLEX, IS_FLOAT, IS_INTEGER, IS_STRING};
use guff_types::lookup::{lookup_field_or_method, LookupResult};
use guff_types::map::{map_elem, map_key};
use guff_types::pointer::pointer_elem;
use guff_types::predicates::identical;
use guff_types::r#struct::{struct_field, struct_num_fields, struct_tag};
use guff_types::slice::slice_elem;
use guff_types::operand::OperandMode;
use guff_types::selection::SelectionKind;
use guff_types::tuple::{tuple_at, tuple_len};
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

/// Upstream's error kinds (`unsupportedError`, `demotedError`,
/// `noexportedError` and plain `fmt.Errorf` = unsafe). encoding/json/v2's
/// `versionError` only arises from the v2 struct checks (ledger #3/#4).
#[derive(Clone, Debug)]
enum JsonErr {
    /// Encoding may fail.
    Unsafe(String),
    /// Encoding always fails (`unsupportedError`).
    Unsupported(String),
    /// An unsupported error turned into an unsafe one (`demotedError`).
    Demoted(String),
    /// `noexportedError`: a struct without exported fields.
    NoExported,
}

impl JsonErr {
    fn is_unsupported(&self) -> bool {
        matches!(self, JsonErr::Unsupported(_))
    }

    fn is_demoted(&self) -> bool {
        matches!(self, JsonErr::Demoted(_))
    }
}

impl std::fmt::Display for JsonErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JsonErr::Unsupported(s) | JsonErr::Unsafe(s) | JsonErr::Demoted(s) => write!(f, "{s}"),
            JsonErr::NoExported => write!(f, "struct does not export any field"),
        }
    }
}

type SafeResult = Result<(), JsonErr>;

fn is_unsupported(r: &SafeResult) -> bool {
    matches!(r, Err(e) if e.is_unsupported())
}

fn is_demoted(r: &SafeResult) -> bool {
    matches!(r, Err(e) if e.is_demoted())
}

/// Upstream `demoteUnsupported` (without the v2 `versionError` arm).
fn demote_unsupported(r: SafeResult) -> SafeResult {
    match r {
        Err(JsonErr::Unsupported(s)) => Err(JsonErr::Demoted(s)),
        r => r,
    }
}

/// Upstream `combineErrors` for encoding/json: the first unsupported error,
/// otherwise the first error.
fn combine_errors(errs: [SafeResult; 2]) -> SafeResult {
    let mut first = None;
    for err in errs {
        let Err(e) = err else { continue };
        if e.is_unsupported() {
            return Err(e);
        }
        if first.is_none() {
            first = Some(e);
        }
    }
    first.map_or(Ok(()), Err)
}

/// Upstream `goVersions`: a set of versions of encoding/json.
type GoVersions = u8;
/// encoding/json/v2 of Go 1.26 (GOEXPERIMENT=jsonv2), or encoding/json based
/// on it.
const GO126: GoVersions = 1;
/// encoding/json/v2 as of Go 1.27, or encoding/json based on it (the default
/// as of Go 1.27).
const GO127: GoVersions = 2;
/// encoding/json not based on encoding/json/v2.
const LEGACY_V1: GoVersions = 4;
/// Upstream `allVersions`: the versions of encoding/json/v2.
const ALL_VERSIONS: GoVersions = GO126 | GO127;
const ALL_VERSIONS_V1: GoVersions = LEGACY_V1 | ALL_VERSIONS;
/// Upstream `versionsV1`.
const VERSIONS_V1: [GoVersions; 3] = [LEGACY_V1, GO126, GO127];

/// Go `reflect.StructTag.Get`.
fn struct_tag_get(tag: &str, key: &str) -> String {
    let b = tag.as_bytes();
    let mut i = 0;
    loop {
        while i < b.len() && b[i] == b' ' {
            i += 1;
        }
        if i >= b.len() {
            return String::new();
        }
        let start = i;
        while i < b.len() && b[i] > b' ' && b[i] != b':' && b[i] != b'"' && b[i] != 0x7f {
            i += 1;
        }
        if i == start || i + 1 >= b.len() || b[i] != b':' || b[i + 1] != b'"' {
            return String::new();
        }
        let name = &tag[start..i];
        i += 1;
        let qstart = i;
        i += 1;
        while i < b.len() && b[i] != b'"' {
            if b[i] == b'\\' {
                i += 1;
            }
            i += 1;
        }
        if i >= b.len() {
            return String::new();
        }
        let qvalue = &tag[qstart..=i];
        i += 1;
        if name == key {
            return guff_gostd::strconv::unquote(qvalue).unwrap_or_default();
        }
    }
}

/// Upstream `parseJSONTag`.
fn parse_json_tag(tag: &str) -> (&str, Vec<&str>) {
    match tag.split_once(',') {
        None => (tag, Vec::new()),
        Some((name, rest)) => (name, rest.split(',').collect()),
    }
}

fn is_letter_or_digit(r: char) -> bool {
    r == '_' || is_letter(r) || r.is_numeric()
}

/// Upstream `consumeTagOptionValue`.
fn consume_tag_option_value(input: &str) -> (String, usize, bool) {
    let i = input.find(',').unwrap_or(input.len());
    let Some(r) = input.chars().next() else {
        return (String::new(), i, false);
    };
    if r == '_' || is_letter(r) {
        let n = input.len() - input.trim_start_matches(is_letter_or_digit).len();
        return (input[..n].to_string(), n, true);
    }
    if r != '\'' {
        return (String::new(), i, false);
    }
    let mut in_escape = false;
    let mut b = String::from("\"");
    let mut n = 1;
    while input.len() > n {
        let r = input[n..].chars().next().unwrap();
        let rn = r.len_utf8();
        if in_escape {
            if r == '\'' {
                b.pop();
            }
            in_escape = false;
        } else if r == '\\' {
            in_escape = true;
        } else if r == '"' {
            b.push('\\');
        } else if r == '\'' {
            b.push('"');
            n += 1;
            return match guff_gostd::strconv::unquote(&b) {
                Ok(out) => (out, n, true),
                Err(_) => (String::new(), i, false),
            };
        }
        b.push_str(&input[n..n + rn]);
        n += rn;
    }
    (String::new(), i, false)
}

/// Upstream `formatOptionWithValue`.
fn format_option_with_value(tag: &str) -> Option<String> {
    let mut rest = tag.split_once(',').map(|(_, r)| r);
    while let Some(r) = rest {
        let mut cur = r;
        if let Some(value) = r.strip_prefix("format:") {
            let (v, n, ok) = consume_tag_option_value(value);
            if ok && !v.is_empty() {
                return Some(format!("format:{}", &value[..n]));
            }
            cur = &value[n..];
        }
        rest = cur.split_once(',').map(|(_, r)| r);
    }
    None
}

/// Upstream `isValidNameV1`.
fn is_valid_name_v1(name: &str) -> bool {
    name.chars().all(|r| {
        "!#$%&()*+-./:;<=>?@[]^_{|}~ ".contains(r) || is_letter(r) || is_digit(r)
    })
}

/// Upstream `parseJSONTagV1`: the JSON object name, whether the tag gives a
/// valid one, and the options (only for the versions based on
/// encoding/json/v2).
fn parse_json_tag_v1(mut tag: &str, version: GoVersions) -> (String, bool, HashSet<String>) {
    if version == LEGACY_V1 {
        let (name, _) = parse_json_tag(tag);
        return (name.to_string(), !name.is_empty() && is_valid_name_v1(name), HashSet::new());
    }
    // As of Go 1.27, only the value of the `format` option may be quoted.
    let consume = |tag: &str, allow_quoted: bool| -> (String, usize, bool) {
        if !allow_quoted && version != GO126 && tag.starts_with('\'') {
            let n = tag.find(',').unwrap_or(tag.len());
            return (String::new(), n, false);
        }
        consume_tag_option_value(tag)
    };
    let mut name = String::new();
    let mut has_name = false;
    if !tag.is_empty() && !tag.starts_with(',') {
        let n = match tag.find([',', '\\', '\'', '"', '`']) {
            None => {
                name = tag.to_string();
                has_name = true;
                tag.len()
            }
            Some(n) if tag.as_bytes()[n] == b',' => {
                name = tag[..n].to_string();
                has_name = true;
                n
            }
            Some(_) => {
                let (v, n, ok) = consume(tag, false);
                name = v;
                has_name = ok;
                n
            }
        };
        tag = &tag[n..];
    }
    let mut options = HashSet::new();
    while !tag.is_empty() {
        tag = tag.strip_prefix(',').unwrap_or(tag);
        let (option, n, _) = consume(tag, false);
        tag = &tag[n..];
        if let Some(value) = tag.strip_prefix(':') {
            if option == "case" || option == "format" {
                tag = value;
                let (v, n, ok) = consume(value, option == "format");
                if ok && (!v.is_empty() || version == GO126 || option == "case") {
                    tag = &tag[n..];
                }
            }
        }
        options.insert(option);
    }
    (name, has_name, options)
}

/// Upstream `dominantFields`.
fn dominant_fields(fields: &[FieldV1]) -> Vec<bool> {
    let mut by_name: Vec<(&str, Vec<usize>)> = Vec::new();
    for (i, f) in fields.iter().enumerate() {
        match by_name.iter_mut().find(|(n, _)| *n == f.name) {
            Some((_, v)) => v.push(i),
            None => by_name.push((&f.name, vec![i])),
        }
    }
    let key = |i: usize| (fields[i].path.len(), !fields[i].has_name);
    let mut dominant = vec![false; fields.len()];
    for (_, mut fs) in by_name {
        fs.sort_by_key(|&i| key(i));
        if fs.len() == 1 || key(fs[0]) != key(fs[1]) {
            dominant[fs[0]] = true;
        }
    }
    dominant
}

/// Upstream `fieldV1`.
#[derive(Clone)]
struct FieldV1 {
    typ: TypeId,
    path: Vec<usize>,
    name: String,
    has_name: bool,
    via_ptr: bool,
    unexported: bool,
    embedded: bool,
    fallback: bool,
    encoded_by: GoVersions,
    tag_err: Option<JsonErr>,
}

/// Type queries of one call's check (upstream's go/types calls).
struct TypeCtx<'a> {
    types: TypeArena,
    objects: &'a ObjectArena,
    packages: &'a PackageArena,
    report_no_exported: bool,
}

/// The signature a JSON method must have (upstream builds the interfaces).
#[derive(Clone, Copy)]
enum MethodSig {
    /// `func() ([]byte, error)`
    MarshalBytes,
    /// `func([]byte) ([]byte, error)`
    AppendText,
    /// `func([]byte) error`
    UnmarshalBytes,
    /// `func(*jsontext.<name>) error`
    JsonText(&'static str),
    /// `func() bool`
    IsZero,
}

impl<'a> TypeCtx<'a> {
    fn get(&self, t: TypeId) -> &TypeData {
        self.types.get(t)
    }

    fn under(&self, t: TypeId) -> TypeId {
        t.underlying(&self.types)
    }

    fn string(&self, t: TypeId) -> String {
        type_string(&self.types, self.objects, self.packages, t, None)
    }

    /// `types.Unalias(t).(*types.Named)` — whether it is the type `name` of
    /// the package `pkg_path`.
    fn is_named_type(&self, t: TypeId, pkg_path: &str, name: &str) -> bool {
        let t = unalias_readonly(&self.types, t);
        let TypeData::Named(n) = self.get(t) else {
            return false;
        };
        let obj = n.obj();
        obj.name(self.objects) == name
            && obj
                .pkg(self.objects)
                .is_some_and(|p| self.packages.get(p).path() == pkg_path)
    }

    fn is_byte_slice(&self, t: TypeId) -> bool {
        let t = unalias_readonly(&self.types, t);
        let TypeData::Slice(_) = self.get(t) else {
            return false;
        };
        let elem = unalias_readonly(&self.types, slice_elem(&self.types, t));
        matches!(self.get(elem), TypeData::Basic(b) if b.kind() == BasicKind::Uint8)
    }

    /// Identical to the predeclared `error`: the only named type called
    /// `error` without a package.
    fn is_error(&self, t: TypeId) -> bool {
        let t = unalias_readonly(&self.types, t);
        let TypeData::Named(n) = self.get(t) else {
            return false;
        };
        let obj = n.obj();
        obj.name(self.objects) == "error" && obj.pkg(self.objects).is_none()
    }

    fn tuple_types(&self, tuple: Option<TypeId>) -> Vec<Option<TypeId>> {
        let n = tuple_len(&self.types, tuple);
        (0..n)
            .map(|i| tuple_at(&self.types, tuple.unwrap(), i).typ(self.objects))
            .collect()
    }

    /// The method set of `t` (of `*t` when `ptr`) contains `name` with the
    /// signature `sig` (go/types `Implements` against a one-method interface).
    fn has_method(&mut self, t: TypeId, ptr: bool, name: &str, sig: MethodSig) -> bool {
        if ptr {
            // The method set of `*t` is empty for pointer and interface types.
            if matches!(self.get(self.under(t)), TypeData::Pointer(_) | TypeData::Interface(_)) {
                return false;
            }
        }
        let obj = match lookup_field_or_method(&mut self.types, self.objects, self.packages, t, ptr, None, name) {
            LookupResult::Found { obj, .. } => obj,
            _ => return false,
        };
        let ObjectData::Func(f) = self.objects.get(obj) else {
            return false;
        };
        let Some(sig_t) = f.typ() else {
            return false;
        };
        let TypeData::Signature(s) = self.get(sig_t) else {
            return false;
        };
        if s.variadic() {
            return false;
        }
        let params = self.tuple_types(s.params());
        let results = self.tuple_types(s.results());
        let err_only = |c: &Self| results.len() == 1 && results[0].is_some_and(|r| c.is_error(r));
        let bytes_err = |c: &Self| {
            results.len() == 2
                && results[0].is_some_and(|r| c.is_byte_slice(r))
                && results[1].is_some_and(|r| c.is_error(r))
        };
        match sig {
            MethodSig::MarshalBytes => params.is_empty() && bytes_err(self),
            MethodSig::AppendText => {
                params.len() == 1 && params[0].is_some_and(|p| self.is_byte_slice(p)) && bytes_err(self)
            }
            MethodSig::UnmarshalBytes => {
                params.len() == 1 && params[0].is_some_and(|p| self.is_byte_slice(p)) && err_only(self)
            }
            MethodSig::IsZero => {
                params.is_empty()
                    && results.len() == 1
                    && results[0].is_some_and(|r| {
                        let r = unalias_readonly(&self.types, r);
                        matches!(self.get(r), TypeData::Basic(b) if b.kind() == BasicKind::Bool)
                    })
            }
            MethodSig::JsonText(type_name) => {
                if params.len() != 1 || !err_only(self) {
                    return false;
                }
                // `sig.Params().At(0).Type().(*types.Pointer)`: not unaliased.
                let Some(p) = params[0] else { return false };
                let TypeData::Pointer(_) = self.get(p) else {
                    return false;
                };
                let elem = pointer_elem(&self.types, p);
                self.is_named_type(elem, "encoding/json/jsontext", type_name)
            }
        }
    }

    /// Upstream `implementsMarshalerMethodSet` (of `t`, or of `*t` when `ptr`).
    fn marshaler_method_set(&mut self, t: TypeId, ptr: bool) -> bool {
        self.has_method(t, ptr, "MarshalText", MethodSig::MarshalBytes)
            || self.has_method(t, ptr, "MarshalJSON", MethodSig::MarshalBytes)
            || self.has_method(t, ptr, "AppendText", MethodSig::AppendText)
            || self.has_method(t, ptr, "MarshalJSONTo", MethodSig::JsonText("Encoder"))
    }

    /// Upstream `implementsUnmarshalerMethodSet`.
    fn unmarshaler_method_set(&mut self, t: TypeId, ptr: bool) -> bool {
        self.has_method(t, ptr, "UnmarshalText", MethodSig::UnmarshalBytes)
            || self.has_method(t, ptr, "UnmarshalJSON", MethodSig::UnmarshalBytes)
            || self.has_method(t, ptr, "UnmarshalJSONFrom", MethodSig::JsonText("Decoder"))
    }

    /// Upstream `implementsMarshaler`.
    fn implements_marshaler(&mut self, t: TypeId, ptr_methods: bool) -> bool {
        self.marshaler_method_set(t, false) || (ptr_methods && self.marshaler_method_set(t, true))
    }

    /// Upstream `implementsJSONMethods`.
    fn implements_json_methods(&mut self, t: TypeId) -> bool {
        self.marshaler_method_set(t, false)
            || self.unmarshaler_method_set(t, false)
            || self.marshaler_method_set(t, true)
            || self.unmarshaler_method_set(t, true)
    }

    /// Upstream `unexportedMethodsV2`.
    fn unexported_methods_v2(&mut self, mut t: TypeId, omitzero: bool) -> bool {
        let ut = self.under(t);
        if let TypeData::Pointer(_) = self.get(ut) {
            t = pointer_elem(&self.types, ut);
        }
        self.implements_json_methods(t)
            || (omitzero && (self.has_method(t, false, "IsZero", MethodSig::IsZero)
                || self.has_method(t, true, "IsZero", MethodSig::IsZero)))
    }

    /// Upstream `indirectType`.
    fn indirect_type(&self, t: TypeId) -> TypeId {
        let u = unalias_readonly(&self.types, t);
        match self.get(u) {
            TypeData::Pointer(_) => pointer_elem(&self.types, u),
            _ => t,
        }
    }

    /// Upstream `isStruct`.
    fn is_struct(&self, mut t: TypeId) -> bool {
        let ut = self.under(t);
        if let TypeData::Pointer(_) = self.get(ut) {
            t = pointer_elem(&self.types, ut);
        }
        matches!(self.get(self.under(t)), TypeData::Struct(_))
    }

    /// Upstream `isFallbackV1`.
    fn is_fallback_v1(&mut self, t: TypeId) -> bool {
        let t = self.indirect_type(t);
        if self.is_named_type(t, "encoding/json/jsontext", "Value") {
            return true;
        }
        let ut = self.under(t);
        let TypeData::Map(_) = self.get(ut) else {
            return false;
        };
        let key = map_key(&self.types, ut);
        let ku = self.under(key);
        let is_string = matches!(self.get(ku), TypeData::Basic(_))
            && basic_info(&self.types, ku).contains(IS_STRING);
        is_string && !self.implements_json_methods(key)
    }

    /// Upstream `formatOptionErrorV1`.
    fn format_option_error_v1(&mut self, field: ObjectId, typ: TypeId, tag: &str) -> Option<JsonErr> {
        let option = format_option_with_value(tag)?;
        let (name, options) = parse_json_tag(tag);
        if field_embedded(self.objects, field) && name.is_empty() && self.is_struct(typ) {
            return None;
        }
        if !field.exported(self.objects) && self.unexported_methods_v2(typ, options.contains(&"omitzero")) {
            return None;
        }
        Some(JsonErr::Unsafe(format!(
            "unsafe struct tag option `{option}` on field `{}` found",
            field.name(self.objects)
        )))
    }

    /// Upstream `newFieldV1`.
    fn new_field_v1(&mut self, ut: TypeId, i: usize, version: GoVersions) -> Option<FieldV1> {
        let field = struct_field(&self.types, ut, i);
        let typ = field.typ(self.objects)?;
        let raw_tag = struct_tag(&self.types, ut, i).to_string();
        let tag = struct_tag_get(&raw_tag, "json");
        let exported = field.exported(self.objects);
        let embedded_field = field_embedded(self.objects, field);
        if tag == "-" || (!exported && (!embedded_field || !self.is_struct(typ))) {
            return None;
        }
        let (mut name, has_name, options) = parse_json_tag_v1(&tag, version);
        if !has_name {
            name = field.name(self.objects).to_string();
        }
        let it = self.indirect_type(typ);
        let can_embed = matches!(self.get(self.under(it)), TypeData::Struct(_));
        let tag_err = self.format_option_error_v1(field, typ, &tag);
        let mut f = FieldV1 {
            typ,
            path: Vec::new(),
            name,
            has_name,
            via_ptr: false,
            unexported: !exported && tag_err.is_none(),
            embedded: embedded_field && !has_name && can_embed,
            fallback: false,
            encoded_by: 0,
            tag_err,
        };
        let opt = |o: &str| options.contains(o);
        if version == GO126 && (opt("inline") || opt("unknown")) {
            f.embedded = can_embed;
            f.fallback = self.is_fallback_v1(typ);
            if f.has_name || (f.embedded && opt("unknown")) || (!f.embedded && !f.fallback) {
                return None;
            }
        } else if version == GO127 && opt("embed") && !f.has_name {
            f.embedded = can_embed;
            f.fallback = self.is_fallback_v1(typ);
        }
        if version != LEGACY_V1 && !exported && !f.embedded && self.unexported_methods_v2(typ, opt("omitzero")) {
            return None;
        }
        Some(f)
    }

    /// Upstream `collectVersionFieldsV1`.
    fn collect_version_fields_v1(&mut self, t: TypeId, ut: TypeId, version: GoVersions) -> Vec<FieldV1> {
        struct Embedded {
            ut: TypeId,
            path: Vec<usize>,
            via_ptr: bool,
            unexported: bool,
            visit_children: bool,
        }
        let mut fields = Vec::new();
        let mut fallbacks = Vec::new();
        let mut queue = vec![Embedded {
            ut,
            path: Vec::new(),
            via_ptr: false,
            unexported: false,
            visit_children: true,
        }];
        let mut seen: Vec<TypeId> = vec![t];
        let mut qi = 0;
        while qi < queue.len() {
            let (qut, qpath, qvia, qunexp, qvisit) = {
                let q = &queue[qi];
                (q.ut, q.path.clone(), q.via_ptr, q.unexported, q.visit_children)
            };
            qi += 1;
            for i in 0..struct_num_fields(&self.types, qut) {
                let Some(mut f) = self.new_field_v1(qut, i, version) else {
                    continue;
                };
                f.path = qpath.clone();
                f.path.push(i);
                f.via_ptr = qvia;
                f.unexported = f.unexported || qunexp;
                if f.embedded {
                    let tf = self.indirect_type(f.typ);
                    let seen_before = self.seen_contains(&seen, tf);
                    if qvisit {
                        queue.push(Embedded {
                            ut: self.under(tf),
                            path: f.path.clone(),
                            via_ptr: f.via_ptr || tf != f.typ,
                            unexported: f.unexported,
                            visit_children: !seen_before,
                        });
                    }
                    if !seen_before {
                        seen.push(tf);
                    }
                } else if f.fallback {
                    fallbacks.push(f);
                } else {
                    fields.push(f);
                }
            }
        }
        let dominant = dominant_fields(&fields);
        for (f, d) in fields.iter_mut().zip(dominant) {
            if d {
                f.encoded_by = version;
            }
        }
        let n = fallbacks.len();
        if n == 1 || (n > 1 && fallbacks[0].path.len() != fallbacks[1].path.len()) {
            fallbacks[0].encoded_by = version;
        }
        fields.extend(fallbacks);
        fields
    }

    /// `typeutil.Map.At`: keyed by type identity.
    fn seen_contains(&mut self, seen: &[TypeId], t: TypeId) -> bool {
        seen.iter()
            .any(|&s| s == t || identical(&mut self.types, self.objects, self.packages, s, t))
    }

    /// Upstream `collectFieldsV1`.
    fn collect_fields_v1(&mut self, t: TypeId, ut: TypeId) -> Vec<FieldV1> {
        let mut fields: Vec<FieldV1> = Vec::new();
        for version in VERSIONS_V1 {
            for f in self.collect_version_fields_v1(t, ut, version) {
                match fields.binary_search_by(|g| g.path.cmp(&f.path)) {
                    Ok(i) => fields[i].encoded_by |= f.encoded_by,
                    Err(i) => fields.insert(i, f),
                }
            }
        }
        fields
    }

    /// Upstream `jsonSafeMapKey`.
    fn json_safe_map_key(&mut self, t: TypeId, v2: bool) -> SafeResult {
        let unsafe_key = |c: &Self| Err(JsonErr::Unsafe(format!("unsafe type `{}` as map key found", c.string(t))));
        if self.implements_marshaler(t, v2) || (v2 && self.is_time_duration(t)) {
            return unsafe_key(self);
        }
        let ts = || self.string(t);
        let ut = self.under(t);
        let unsupported = |s: String| Err(JsonErr::Unsupported(format!("unsupported type `{s}` as map key found")));
        match self.get(ut) {
            TypeData::Basic(_) => {
                let info = basic_info(&self.types, ut);
                if info.contains(IS_STRING) && (v2 || ts() == "encoding/json.Number") {
                    return unsafe_key(self);
                }
                if info.contains(IS_INTEGER) || info.contains(IS_STRING) {
                    return Ok(());
                }
                // encoding/json/v2 supports float map keys, but NaN and Inf
                // values fail.
                if v2 && info.contains(IS_FLOAT) {
                    return unsafe_key(self);
                }
                unsupported(ts())
            }
            TypeData::Interface(_) => unsafe_key(self),
            // encoding/json/v2 encodes arrays of bytes as base64 strings.
            TypeData::Array(_) if v2 && self.is_byte(array_elem(&self.types, ut)) => Ok(()),
            // encoding/json/v2 encodes pointer map keys like the pointed to
            // value, but fails for nil pointers.
            TypeData::Pointer(_) if v2 => unsafe_key(self),
            _ => unsupported(ts()),
        }
    }

    /// Upstream `isTimeDuration`.
    fn is_time_duration(&self, t: TypeId) -> bool {
        self.is_named_type(t, "time", "Duration")
    }

    /// Upstream `isByte`: the predeclared byte (uint8), not a named one.
    fn is_byte(&self, t: TypeId) -> bool {
        let t = unalias_readonly(&self.types, t);
        matches!(self.get(t), TypeData::Basic(b) if b.kind() == BasicKind::Uint8)
    }
}

fn field_embedded(objects: &ObjectArena, field: ObjectId) -> bool {
    matches!(objects.get(field), ObjectData::Var(v) if v.embedded())
}

/// Upstream `safeState` for encoding/json.
struct SafeState {
    /// Apply the rules of encoding/json/v2.
    v2: bool,
    /// The first pass of `jsonSafeArg` (see there).
    compat: bool,
    /// DEFERRED(Phase 10 errchkjson #3/#4, the v2 struct checks): a struct
    /// was reached under the rules of encoding/json/v2. Its verdict
    /// (`jsonSafeStructV2`: `collectFieldsV2`, `checkJSONTagV2`, the
    /// version errors) is not ported yet, so the call's verdict is unknown
    /// and `handle_json_marshal` reports nothing for it.
    v2_struct: bool,
    versions: GoVersions,
    in_progress: HashSet<(TypeId, bool)>,
    results: HashMap<(TypeId, GoVersions, bool), SafeResult>,
}

impl SafeState {
    fn new(compat: bool, v2: bool) -> Self {
        Self {
            v2,
            compat,
            v2_struct: false,
            versions: if v2 { ALL_VERSIONS } else { ALL_VERSIONS_V1 },
            in_progress: HashSet::new(),
            results: HashMap::new(),
        }
    }
}

/// Upstream `jsonSafeArg`: the error, and whether the struct has no exported
/// fields (report-no-exported).
///
/// The first pass (`compat`) skips what v0.4.1 did not report (recursive
/// types, marshaler methods with a pointer receiver, embedded structs of
/// unexported types and the fields promoted from them), so they do not hide
/// later fields. The second pass reports them only if the first one found the
/// type safe (or only demoted errors). encoding/json/v2 has a single pass.
///
/// The third value is `SafeState::v2_struct`: the verdict is unknown.
fn json_safe_arg(cx: &mut TypeCtx<'_>, t: TypeId, addr: bool, v2: bool) -> (SafeResult, bool, bool) {
    let mut st = SafeState::new(!v2, v2);
    let mut err = json_safe(cx, t, 0, addr, &mut st);
    let no_exported = matches!(err, Err(JsonErr::NoExported));
    if !v2 && (err.is_ok() || no_exported || is_demoted(&err)) {
        let full = json_safe(cx, t, 0, addr, &mut SafeState::new(false, false));
        if is_unsupported(&full) || (full.is_err() && !is_demoted(&err)) {
            err = full;
        }
    }
    (err, no_exported, st.v2_struct)
}

/// Upstream `jsonSafe`.
fn json_safe(cx: &mut TypeCtx<'_>, t: TypeId, level: usize, addr: bool, st: &mut SafeState) -> SafeResult {
    // encoding/json/v2 always calls marshaler methods with a pointer
    // receiver, the addressability only matters for encoding/json.
    let addr = addr && !st.v2;
    let progress_key = (t, addr && st.compat);
    if st.in_progress.contains(&progress_key) {
        // A recursive type: encoding fails for cyclic values.
        if st.compat {
            return Ok(());
        }
        return Err(JsonErr::Unsafe(format!("unsafe recursive type `{}` found", cx.string(t))));
    }
    let result_key = (t, st.versions, addr);
    if let Some(res) = st.results.get(&result_key) {
        return res.clone();
    }
    let is_named = matches!(cx.get(unalias_readonly(&cx.types, t)), TypeData::Named(_));
    let is_struct = matches!(cx.get(cx.under(t)), TypeData::Struct(_));
    if !(is_named || is_struct) {
        return json_safe_inner(cx, t, level, addr, st);
    }
    st.in_progress.insert(progress_key);
    let res = json_safe_inner(cx, t, level, addr, st);
    st.in_progress.remove(&progress_key);
    st.results.insert(result_key, res.clone());
    res
}

fn json_safe_inner(cx: &mut TypeCtx<'_>, t: TypeId, level: usize, addr: bool, st: &mut SafeState) -> SafeResult {
    // encoding/json/v2 calls pointer receiver methods even for values that
    // are not addressable.
    if cx.implements_marshaler(t, st.v2) {
        return Err(JsonErr::Unsafe(format!("unsafe type `{}` found", cx.string(t))));
    }
    // encoding/json calls pointer receiver methods only for addressable
    // values.
    if addr && cx.implements_marshaler(t, true) {
        if st.compat {
            return Ok(());
        }
        return Err(JsonErr::Unsafe(format!("unsafe type `{}` found", cx.string(t))));
    }
    // In encoding/json/v2, time.Duration has no default representation and
    // encoding it fails for all values.
    if st.v2 && cx.is_time_duration(t) {
        return Err(JsonErr::Unsupported(format!("unsupported type `{}` found", cx.string(t))));
    }
    let ut = cx.under(t);
    match cx.get(ut) {
        TypeData::Basic(_) => {
            let info = basic_info(&cx.types, ut);
            if info.contains(IS_BOOLEAN) || info.contains(IS_INTEGER) || info.contains(IS_STRING) {
                // encoding/json/v2 rejects strings containing invalid UTF-8.
                if info.contains(IS_STRING) && (cx.string(t) == "encoding/json.Number" || st.v2) {
                    return Err(JsonErr::Unsafe(format!("unsafe type `{}` found", cx.string(t))));
                }
                return Ok(());
            }
            if info.contains(IS_COMPLEX) {
                return Err(JsonErr::Unsupported(format!("unsupported type `{}` found", cx.string(ut))));
            }
            match basic_kind(&cx.types, ut) {
                BasicKind::UntypedNil => Ok(()),
                BasicKind::UnsafePointer => {
                    Err(JsonErr::Unsupported(format!("unsupported type `{}` found", cx.string(ut))))
                }
                // E.g. float32, float64.
                _ => Err(JsonErr::Unsafe(format!("unsafe type `{}` found", cx.string(ut)))),
            }
        }
        TypeData::Array(_) => {
            // Arrays of length 0 are encoded without considering the element.
            if array_len(&cx.types, ut) == 0 {
                return Ok(());
            }
            let elem = array_elem(&cx.types, ut);
            json_safe(cx, elem, level + 1, addr, st)
        }
        TypeData::Slice(_) => {
            let elem = slice_elem(&cx.types, ut);
            json_safe(cx, elem, level + 1, true, st)
        }
        TypeData::Struct(_) if st.v2 => {
            // DEFERRED(Phase 10 errchkjson #3/#4): upstream `jsonSafeStructV2`.
            st.v2_struct = true;
            Ok(())
        }
        TypeData::Struct(_) => json_safe_struct(cx, t, ut, level, addr, st),
        TypeData::Pointer(_) => {
            let elem = pointer_elem(&cx.types, ut);
            json_safe(cx, elem, level + 1, true, st)
        }
        TypeData::Map(_) => {
            let key = map_key(&cx.types, ut);
            let elem = map_elem(&cx.types, ut);
            let k = cx.json_safe_map_key(key, st.v2);
            let e = json_safe(cx, elem, level + 1, false, st);
            combine_errors([k, e])
        }
        TypeData::Chan(_) | TypeData::Signature(_) => {
            Err(JsonErr::Unsupported(format!("unsupported type `{}` found", cx.string(ut))))
        }
        // Interfaces and other types that are not completely safe.
        _ => Err(JsonErr::Unsafe(format!("unsafe type `{}` found", cx.string(t)))),
    }
}

/// Upstream `jsonSafeStruct`: stops at the first unsafe or unsupported field.
/// A type unsupported by only some versions of encoding/json is unsafe and
/// does not stop the check, a later field may still be unsupported for the
/// others.
fn json_safe_struct(
    cx: &mut TypeCtx<'_>,
    t: TypeId,
    ut: TypeId,
    level: usize,
    addr: bool,
    st: &mut SafeState,
) -> SafeResult {
    let mut partial: Option<JsonErr> = None;
    let mut first_unsupported: Option<JsonErr> = None;
    let mut rejected: GoVersions = 0;
    for f in cx.collect_fields_v1(t, ut) {
        if st.compat && f.unexported {
            continue;
        }
        let mut err: SafeResult = Ok(());
        let encoded_by = f.encoded_by & st.versions;
        if encoded_by != 0 {
            let outer = st.versions;
            st.versions = encoded_by;
            err = json_safe(cx, f.typ, level + 1, addr || f.via_ptr, st);
            st.versions = outer;
        }
        if is_unsupported(&err) {
            if first_unsupported.is_none() {
                first_unsupported = err.clone().err();
            }
            rejected |= encoded_by;
            if rejected == st.versions {
                return Err(first_unsupported.unwrap());
            }
            err = demote_unsupported(err);
        } else if let Some(tag_err) = &f.tag_err {
            err = Err(tag_err.clone());
        }
        match err {
            Ok(()) => {}
            Err(_) if partial.is_some() => {}
            Err(e) if e.is_demoted() => partial = Some(e),
            Err(e) => return Err(e),
        }
    }
    if let Some(p) = partial {
        return Err(p);
    }
    if st.compat && cx.report_no_exported && level == 0 {
        for i in 0..struct_num_fields(&cx.types, ut) {
            let field = struct_field(&cx.types, ut, i);
            if field.exported(cx.objects) && struct_tag_get(struct_tag(&cx.types, ut, i), "json") != "-" {
                return Ok(());
            }
        }
        return Err(JsonErr::NoExported);
    }
    Ok(())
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

/// Upstream `jsonFunc`: a JSON encoding function errchkjson checks.
#[derive(Clone, Copy)]
struct JsonFunc {
    /// Index of the argument that is encoded.
    arg_idx: usize,
    /// Index of the error among the returned values.
    err_idx: usize,
    /// The function may fail for reasons unrelated to the encoded type (an
    /// `io.Writer`), so a checked error is never reported as unnecessary.
    always_omit_safe: bool,
    /// The function is part of encoding/json/v2.
    v2: bool,
    /// The options of the passed `jsontext.Encoder` affect the encoding.
    encoder_opts: bool,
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
    let (arg_idx, err_idx, always_omit_safe, v2, encoder_opts) = match name {
        "encoding/json.Marshal" | "encoding/json.MarshalIndent" => (0, 1, false, false, false),
        "(*encoding/json.Encoder).Encode" => (0, 0, true, false, false),
        "encoding/json/v2.Marshal" => (0, 1, false, true, false),
        "encoding/json/v2.MarshalWrite" => (1, 0, true, true, false),
        "encoding/json/v2.MarshalEncode" => (1, 0, true, true, true),
        _ => return None,
    };
    Some(JsonFunc {
        arg_idx,
        err_idx,
        always_omit_safe,
        v2,
        encoder_opts,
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
/// expanded for method expressions (`(*json.Encoder).Encode(f())`), for
/// encoding/json/v2 always (`json.MarshalWrite(f())`).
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
    let arg_types = call_arg_types(pass, call, jf.v2 || jf.method_expr);
    if arg_types.len() <= jf.arg_idx {
        return;
    }
    let omit_safe = options.omit_safe || jf.always_omit_safe;
    let (err, no_exported) = if jf.v2 && arg_types.len() > jf.arg_idx + 1 {
        // Options (e.g. json.WithMarshalers) can change the encoding of any
        // type, the safety of the encoding can not be determined.
        (
            Err(JsonErr::Unsafe(
                "options passed, safety of the encoding can not be determined".to_string(),
            )),
            false,
        )
    } else {
        match arg_verdict(pass, call, fn_name, jf, &arg_types, error_target, options, pending) {
            Some(v) => v,
            None => return,
        }
    };
    report_verdict(call, fn_name, err, no_exported, error_target, omit_safe, pending);
}

/// The `else` arm of upstream `handleJSONMarshal`: the verdict for the type
/// of the encoded argument. `None` when nothing is reported for the call.
#[allow(clippy::too_many_arguments)]
fn arg_verdict(
    pass: &Pass<'_>,
    call: &CallExpr,
    fn_name: &str,
    jf: JsonFunc,
    arg_types: &[Option<TypeId>],
    error_target: ErrorTarget,
    options: ErrchkjsonOptions,
    pending: &mut Vec<(u32, String)>,
) -> Option<(SafeResult, bool)> {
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
        return None;
    };
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    let mut cx = TypeCtx {
        types: artifacts.types.clone(),
        objects: &artifacts.objects,
        packages: &artifacts.packages,
        report_no_exported: options.report_no_exported,
    };
    // `t.(*types.Pointer)`: an alias of a pointer type is not peeled.
    let mut is_ptr = false;
    if let TypeData::Pointer(_) = cx.get(typ) {
        typ = pointer_elem(&cx.types, typ);
        is_ptr = true;
    }
    let (mut err, no_exported, v2_struct) = json_safe_arg(&mut cx, typ, is_ptr, jf.v2);
    if v2_struct {
        // DEFERRED(Phase 10 errchkjson #3/#4): the v2 struct checks are not
        // ported, the verdict is unknown.
        return None;
    }
    if jf.v2 && err.is_err() && safe_constant_arg_v2(pass, call, jf, &mut cx, typ) {
        err = Ok(());
    }
    if jf.encoder_opts {
        // The options of the encoder (json.WithMarshalers passed to
        // jsontext.NewEncoder) can change the encoding of any type, a type
        // is never unsupported.
        err = demote_unsupported(err);
    }
    Some((err, no_exported))
}

/// Upstream `safeConstantArgV2`: the encoded argument is a constant that
/// encoding/json/v2 always encodes without error (a string constant with
/// valid UTF-8, any float constant), although other values of its type may
/// fail.
fn safe_constant_arg_v2(pass: &Pass<'_>, call: &CallExpr, jf: JsonFunc, cx: &mut TypeCtx<'_>, t: TypeId) -> bool {
    // A multi-value argument (`json.MarshalWrite(f())`).
    let Some(arg) = call.args.get(jf.arg_idx) else {
        return false;
    };
    let Some(val) = pass
        .types_info()
        .and_then(|info| info.types.get(&arg.id()))
        .and_then(|tv| tv.val.as_ref())
    else {
        return false;
    };
    // The encoding of types with methods (or of encoding/json.Number) does
    // not only depend on the value.
    if cx.implements_marshaler(t, true) || cx.string(t) == "encoding/json.Number" {
        return false;
    }
    let ut = cx.under(t);
    let TypeData::Basic(_) = cx.get(ut) else {
        return false;
    };
    let info = basic_info(&cx.types, ut);
    if info.contains(IS_STRING) {
        return matches!(val, guff_constant::Value::String(_))
            && std::str::from_utf8(&guff_constant::string_val(val)).is_ok();
    }
    info.contains(IS_FLOAT)
}

/// The reporting tail of upstream `handleJSONMarshal`.
fn report_verdict(
    call: &CallExpr,
    fn_name: &str,
    err: SafeResult,
    no_exported: bool,
    error_target: ErrorTarget,
    omit_safe: bool,
    pending: &mut Vec<(u32, String)>,
) {
    let pos = call.pos().0 as u32;
    if no_exported {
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
            if value_spec && !jf.v2 && !jf.always_omit_safe && error_target == ErrorTarget::VariableAssignment {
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
