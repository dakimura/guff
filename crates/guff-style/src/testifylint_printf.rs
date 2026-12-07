//! testifylint's `internal/checkers/printf` (v1.6.4): the fork of an old
//! `go vet` printf checker that the `formatter` checker runs on the format
//! string of every `*f` assertion when `check-format-string` is on.
//!
//! This is not the printf `go vet` runs today (`guff-govet/src/printf.rs`
//! ports x/tools v0.50's `fmtstr` parser): the fork keeps the old
//! `parsePrintfVerb` state machine, its messages differ ("is missing closing
//! ]", "has invalid argument index"), and `matchArgType` is commented out
//! upstream, so no "wrong type" diagnostic exists here. The type predicates
//! (`isFormatter`, `isFunctionValue`, `recursiveStringer`) are the same
//! upstream functions guff-govet ports; they are repeated here rather than
//! shared because the fork is frozen at its own copy while guff-govet follows
//! x/tools.
//!
//! Upstream swaps `pass.Report` for a closure that keeps the *last* message
//! and re-reports it at the assertion. Every path here reports at most once
//! and then stops, so [`check_printf`] returns that one message.

use guff::ast::{CallExpr, Decl, Expr, UnaryExpr};
use guff::token::Token;
use guff_analysis::Pass;
use guff_types::alias::unalias_readonly;
use guff_types::arena::{ObjectData, ObjectId, TypeArena, TypeData};
use guff_types::basic::BasicKind;
use guff_types::lookup::lookup_field_or_method;
use guff_types::named::named_obj;
use guff_types::signature::{signature_params, signature_recv, signature_results};
use guff_types::tuple::{tuple_at, tuple_len};
use guff_types::TypeId;

/// `strconv.Unquote(analysisutil.NodeString(pass.Fset, msg))`, byte-exact.
///
/// `NodeString` of anything but a string literal (an identifier, a
/// parenthesized literal, a concatenation) does not unquote, and upstream then
/// skips the message checks altogether. `\x` and octal escapes are single
/// bytes, as in Go; a raw string drops its carriage returns.
pub(crate) fn unquote_msg(expr: &Expr) -> Option<Vec<u8>> {
    let Expr::BasicLit(lit) = expr else {
        return None;
    };
    if lit.kind != Some(Token::STRING) {
        return None;
    }
    let v = lit.value.as_str();
    if let Some(inner) = v.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
        if v.len() < 2 {
            return None;
        }
        return Some(inner.bytes().filter(|&b| b != b'\r').collect());
    }
    let inner = v.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = Vec::with_capacity(inner.len());
    let mut rest = inner;
    while !rest.is_empty() {
        let b = rest.as_bytes();
        if b[0] == b'\n' || b[0] == b'"' {
            return None;
        }
        let byte_escape =
            b[0] == b'\\' && b.len() >= 2 && (b[1] == b'x' || (b'0'..=b'7').contains(&b[1]));
        let (c, _, next) = guff_gostd::strconv::unquote_char(rest, b'"').ok()?;
        if byte_escape {
            out.push(c as u32 as u8);
        } else {
            let mut buf = [0; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
        rest = next;
    }
    Some(out)
}

fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// `CheckPrintf`. `fn_name` is `CallMeta.String()` (`assert.Equalf`,
/// `s.Require().Equalf`); `format_idx` indexes `call.Args` (the raw ones,
/// `t` included). Returns the message upstream would report, if any.
pub(crate) fn check_printf(
    pass: &Pass<'_>,
    call: &CallExpr,
    fn_name: &str,
    format: &[u8],
    format_idx: usize,
) -> Option<String> {
    let mut cx = Cx {
        pass,
        call,
        scratch: None,
    };
    let first_arg = format_idx + 1;
    if !format.contains(&b'%') {
        if call.args.len() > first_arg {
            return Some(format!(
                "{fn_name} call has arguments but no formatting directives"
            ));
        }
        return None;
    }
    let mut arg_num = first_arg;
    let mut max_arg_num = first_arg;
    let mut any_index = false;
    let mut i = 0;
    while i < format.len() {
        let mut w = 1;
        if format[i] != b'%' {
            i += w;
            continue;
        }
        let state = match parse_printf_verb(&cx, fn_name, &format[i..], first_arg, arg_num) {
            Ok(s) => s,
            Err(msg) => return msg,
        };
        w = state.format.len();
        if let Err(msg) = ok_printf_arg(&mut cx, &state) {
            // One error per format is enough.
            return msg;
        }
        if state.has_index {
            any_index = true;
        }
        if state.verb == Some('w') {
            return Some(format!(
                "{} does not support error-wrapping directive %w",
                state.name
            ));
        }
        if let Some(&last) = state.arg_nums.last() {
            // Continue with the next sequential argument.
            arg_num = last + 1;
        }
        for &n in &state.arg_nums {
            if n >= max_arg_num {
                max_arg_num = n + 1;
            }
        }
        i += w;
    }
    // Dotdotdot is hard.
    if call.ellipsis.is_valid() && max_arg_num + 1 >= call.args.len() {
        return None;
    }
    // If any formats are indexed, extra arguments are ignored.
    if any_index {
        return None;
    }
    // There should be no leftover arguments.
    if max_arg_num != call.args.len() {
        let expect = max_arg_num as i64 - first_arg as i64;
        let num_args = call.args.len() as i64 - first_arg as i64;
        return Some(format!(
            "{fn_name} call needs {} but has {}",
            count(expect, "arg"),
            count(num_args, "arg")
        ));
    }
    None
}

struct Cx<'p, 'a> {
    pass: &'p Pass<'a>,
    call: &'p CallExpr,
    /// A scratch copy of the type arena: `LookupFieldOrMethod` takes it
    /// mutably. Cloned on first use only.
    scratch: Option<TypeArena>,
}

/// `formatState`.
struct FormatState<'f> {
    /// `None` until the verb is parsed; a byte that is not valid UTF-8 decodes
    /// to U+FFFD, as `utf8.DecodeRuneInString` does.
    verb: Option<char>,
    format: &'f [u8],
    name: String,
    flags: Vec<u8>,
    arg_nums: Vec<usize>,
    first_arg: usize,
    arg_num: usize,
    has_index: bool,
    index_pending: bool,
    nbytes: usize,
}

/// A parse that stopped: `Some(message)` if it reported, `None` if it did not.
type Stop = Option<String>;

impl FormatState<'_> {
    fn parse_flags(&mut self) {
        while self.nbytes < self.format.len() {
            match self.format[self.nbytes] {
                c @ (b'#' | b'0' | b'+' | b'-' | b' ') => {
                    self.flags.push(c);
                    self.nbytes += 1;
                }
                _ => return,
            }
        }
    }

    fn scan_num(&mut self) {
        while self.nbytes < self.format.len() {
            let c = self.format[self.nbytes];
            if !c.is_ascii_digit() {
                return;
            }
            self.nbytes += 1;
        }
    }

    fn parse_index(&mut self, call: &CallExpr) -> Result<(), Stop> {
        if self.nbytes == self.format.len() || self.format[self.nbytes] != b'[' {
            return Ok(());
        }
        // Argument index present.
        self.nbytes += 1; // skip '['
        let start = self.nbytes;
        self.scan_num();
        let mut ok = true;
        if self.nbytes == self.format.len()
            || self.nbytes == start
            || self.format[self.nbytes] != b']'
        {
            ok = false; // syntax error is either missing "]" or invalid index.
            match self.format[start..].iter().position(|&c| c == b']') {
                None => {
                    return Err(Some(format!(
                        "{} format {} is missing closing ]",
                        self.name,
                        lossy(self.format)
                    )));
                }
                Some(n) => self.nbytes = start + n,
            }
        }
        let digits = &self.format[start..self.nbytes];
        // `strconv.ParseInt(s, 10, 32)`: an optional sign, then digits.
        let parsed = std::str::from_utf8(digits)
            .ok()
            .and_then(|s| s.parse::<i32>().ok());
        let max = call.args.len() as i64 - self.first_arg as i64;
        match parsed {
            Some(arg32) if ok && arg32 > 0 && i64::from(arg32) <= max => {
                self.nbytes += 1; // skip ']'
                let arg = arg32 as usize + self.first_arg - 1;
                self.arg_num = arg;
                self.has_index = true;
                self.index_pending = true;
                Ok(())
            }
            _ => Err(Some(format!(
                "{} format has invalid argument index [{}]",
                self.name,
                lossy(digits)
            ))),
        }
    }

    fn parse_num(&mut self) {
        if self.nbytes < self.format.len() && self.format[self.nbytes] == b'*' {
            if self.index_pending {
                // Absorb it.
                self.index_pending = false;
            }
            self.nbytes += 1;
            self.arg_nums.push(self.arg_num);
            self.arg_num += 1;
        } else {
            self.scan_num();
        }
    }

    fn parse_precision(&mut self, call: &CallExpr) -> Result<(), Stop> {
        // If there's a period, there may be a precision.
        if self.nbytes < self.format.len() && self.format[self.nbytes] == b'.' {
            self.flags.push(b'.'); // Treat precision as a flag.
            self.nbytes += 1;
            self.parse_index(call)?;
            self.parse_num();
        }
        Ok(())
    }
}

/// `utf8.DecodeRuneInString`.
fn decode_rune(b: &[u8]) -> (char, usize) {
    let n = match b[0] {
        0x00..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf7 => 4,
        _ => return (char::REPLACEMENT_CHARACTER, 1),
    };
    match b.get(..n).and_then(|s| std::str::from_utf8(s).ok()) {
        Some(s) => (s.chars().next().unwrap_or(char::REPLACEMENT_CHARACTER), n),
        None => (char::REPLACEMENT_CHARACTER, 1),
    }
}

/// `parsePrintfVerb`.
fn parse_printf_verb<'f>(
    cx: &Cx<'_, '_>,
    name: &str,
    format: &'f [u8],
    first_arg: usize,
    arg_num: usize,
) -> Result<FormatState<'f>, Stop> {
    let mut state = FormatState {
        verb: None,
        format,
        name: name.to_string(),
        flags: Vec::with_capacity(5),
        arg_nums: Vec::with_capacity(1),
        first_arg,
        arg_num,
        has_index: false,
        index_pending: false,
        nbytes: 1, // There's guaranteed to be a percent sign.
    };
    // There may be flags.
    state.parse_flags();
    // There may be an index.
    state.parse_index(cx.call)?;
    // There may be a width.
    state.parse_num();
    // There may be a precision.
    state.parse_precision(cx.call)?;
    // Now a verb, possibly prefixed by an index (which we may already have).
    if !state.index_pending {
        state.parse_index(cx.call)?;
    }
    if state.nbytes == state.format.len() {
        return Err(Some(format!(
            "{name} format {} is missing verb at end of string",
            lossy(state.format)
        )));
    }
    let (verb, w) = decode_rune(&state.format[state.nbytes..]);
    state.verb = Some(verb);
    state.nbytes += w;
    if verb != '%' {
        state.arg_nums.push(state.arg_num);
    }
    state.format = &state.format[..state.nbytes];
    Ok(state)
}

// `printfArgType`; only `argError` is consulted now that upstream has
// commented `matchArgType` out, and `argString` for the recursion check.
const ARG_BOOL: u32 = 1 << 0;
const ARG_INT: u32 = 1 << 1;
const ARG_RUNE: u32 = 1 << 2;
const ARG_STRING: u32 = 1 << 3;
const ARG_FLOAT: u32 = 1 << 4;
const ARG_COMPLEX: u32 = 1 << 5;
const ARG_POINTER: u32 = 1 << 6;
const ARG_ERROR: u32 = 1 << 7;
const ANY_TYPE: u32 = u32::MAX;

const NO_FLAG: &str = "";
const NUM_FLAG: &str = " -+.0";
const SHARP_NUM_FLAG: &str = " -+.0#";
const ALL_FLAGS: &str = " -+.0#";

/// `printVerbs`.
const PRINT_VERBS: &[(char, &str, u32)] = &[
    ('%', NO_FLAG, 0),
    ('b', SHARP_NUM_FLAG, ARG_INT | ARG_FLOAT | ARG_COMPLEX | ARG_POINTER),
    ('c', "-", ARG_RUNE | ARG_INT),
    ('d', NUM_FLAG, ARG_INT | ARG_POINTER),
    ('e', SHARP_NUM_FLAG, ARG_FLOAT | ARG_COMPLEX),
    ('E', SHARP_NUM_FLAG, ARG_FLOAT | ARG_COMPLEX),
    ('f', SHARP_NUM_FLAG, ARG_FLOAT | ARG_COMPLEX),
    ('F', SHARP_NUM_FLAG, ARG_FLOAT | ARG_COMPLEX),
    ('g', SHARP_NUM_FLAG, ARG_FLOAT | ARG_COMPLEX),
    ('G', SHARP_NUM_FLAG, ARG_FLOAT | ARG_COMPLEX),
    ('o', SHARP_NUM_FLAG, ARG_INT | ARG_POINTER),
    ('O', SHARP_NUM_FLAG, ARG_INT | ARG_POINTER),
    ('p', "-#", ARG_POINTER),
    ('q', " -+.0#", ARG_RUNE | ARG_INT | ARG_STRING),
    ('s', " -+.0", ARG_STRING),
    ('t', "-", ARG_BOOL),
    ('T', "-", ANY_TYPE),
    ('U', "-#", ARG_RUNE | ARG_INT),
    ('v', ALL_FLAGS, ANY_TYPE),
    ('w', ALL_FLAGS, ARG_ERROR),
    ('x', SHARP_NUM_FLAG, ARG_RUNE | ARG_INT | ARG_STRING | ARG_POINTER | ARG_FLOAT | ARG_COMPLEX),
    ('X', SHARP_NUM_FLAG, ARG_RUNE | ARG_INT | ARG_STRING | ARG_POINTER | ARG_FLOAT | ARG_COMPLEX),
];

/// `okPrintfArg`. `Ok(())` to go on with the next directive.
fn ok_printf_arg(cx: &mut Cx<'_, '_>, state: &FormatState<'_>) -> Result<(), Stop> {
    let verb = state.verb.unwrap_or(char::REPLACEMENT_CHARACTER);
    // Linear scan; on a miss `v` keeps the last entry, as the Go loop
    // variable does.
    let found = PRINT_VERBS.iter().find(|v| v.0 == verb);
    let v = found.copied().unwrap_or(PRINT_VERBS[PRINT_VERBS.len() - 1]);

    // Could current arg implement fmt.Formatter?
    // Skip check for the %w verb, which requires an error.
    let mut formatter = false;
    if v.2 != ARG_ERROR && state.arg_num < cx.call.args.len() {
        if let Some(t) = type_of(cx.pass, &cx.call.args[state.arg_num]) {
            formatter = is_formatter(cx, t);
        }
    }

    if !formatter {
        if found.is_none() {
            return Err(Some(format!(
                "{} format {} has unknown verb {verb}",
                state.name,
                lossy(state.format)
            )));
        }
        for &flag in &state.flags {
            if flag == b'0' {
                continue;
            }
            if !v.1.as_bytes().contains(&flag) {
                return Err(Some(format!(
                    "{} format {} has unrecognized flag {}",
                    state.name,
                    lossy(state.format),
                    flag as char
                )));
            }
        }
    }
    // Verb is good. If len(state.argNums)>trueArgs, we have something like
    // %.*s and all but the final arg must be an integer.
    let true_args = usize::from(verb != '%');
    let nargs = state.arg_nums.len();
    for i in 0..nargs.saturating_sub(true_args) {
        // The `ok` result is named and left false: a `return` here stops the
        // whole format.
        arg_can_be_checked(cx, i, state)?;
    }

    if verb == '%' || formatter {
        return Ok(());
    }
    arg_can_be_checked(cx, nargs - 1, state)?;
    let arg = &cx.call.args[state.arg_nums[nargs - 1]];
    if is_function_value(cx.pass, arg) && verb != 'p' && verb != 'T' {
        return Err(Some(format!(
            "{} format {} arg {} is a func value, not called",
            state.name,
            lossy(state.format),
            node_string(cx.pass, arg)
        )));
    }
    if v.2 & ARG_STRING != 0 && v.0 != 'T' && !state.flags.contains(&b'#') {
        if let Some(method) = recursive_stringer(cx, arg) {
            return Err(Some(format!(
                "{} format {} with arg {} causes recursive {method} method call",
                state.name,
                lossy(state.format),
                node_string(cx.pass, arg)
            )));
        }
    }
    Ok(())
}

/// `argCanBeChecked`. `Err(None)` when it cannot tell (a `...` call).
fn arg_can_be_checked(
    cx: &Cx<'_, '_>,
    format_arg: usize,
    state: &FormatState<'_>,
) -> Result<(), Stop> {
    let arg_num = state.arg_nums[format_arg];
    let nargs = cx.call.args.len();
    if arg_num == 0 {
        return Err(None);
    }
    if arg_num + 1 < nargs {
        return Ok(()); // Always OK.
    }
    if cx.call.ellipsis.is_valid() {
        return Err(None); // We just can't tell; there could be many more arguments.
    }
    if arg_num < nargs {
        return Ok(());
    }
    // There are bad indexes in the format or there are fewer arguments than
    // the format needs.
    let arg = arg_num as i64 - state.first_arg as i64 + 1;
    Err(Some(format!(
        "{} format {} reads arg #{arg}, but call has {}",
        state.name,
        lossy(state.format),
        count(nargs as i64 - state.first_arg as i64, "arg")
    )))
}

fn count(n: i64, what: &str) -> String {
    if n == 1 {
        format!("1 {what}")
    } else {
        format!("{n} {what}s")
    }
}

fn node_string(pass: &Pass<'_>, e: &Expr) -> String {
    guff_analysis::code::node_text(pass, e).unwrap_or_default()
}

fn type_of(pass: &Pass<'_>, e: &Expr) -> Option<TypeId> {
    Some(pass.types_info()?.types.get(&e.id())?.typ)
}

fn scratch<'c>(cx: &'c mut Cx<'_, '_>) -> Option<&'c mut TypeArena> {
    let art = cx.pass.pkg().type_artifacts.as_ref()?;
    Some(cx.scratch.get_or_insert_with(|| art.types.clone()))
}

/// `types.LookupFieldOrMethod(typ, false, pkg, name)` narrowed to a method.
fn lookup_method(cx: &mut Cx<'_, '_>, typ: TypeId, name: &str) -> Option<(ObjectId, TypeId)> {
    let art = cx.pass.pkg().type_artifacts.as_ref()?;
    let types = scratch(cx)?;
    let (obj, _, _) =
        lookup_field_or_method(types, &art.objects, &art.packages, typ, false, None, name)
            .found()?;
    let ObjectData::Func(f) = art.objects.get(obj) else {
        return None;
    };
    Some((obj, f.typ()?))
}

fn tuple_type(pass: &Pass<'_>, tuple: Option<TypeId>, i: usize) -> Option<TypeId> {
    let art = pass.pkg().type_artifacts.as_ref()?;
    match art.objects.get(tuple_at(&art.types, tuple?, i)) {
        ObjectData::Var(v) => Some(v.typ()),
        _ => None,
    }
}

fn is_basic(pass: &Pass<'_>, t: TypeId, kind: BasicKind) -> bool {
    let Some(art) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let t = unalias_readonly(&art.types, t);
    matches!(art.types.get(t), TypeData::Basic(b) if b.kind() == kind)
}

/// `isNamedType(t, "fmt", "State")`.
fn is_fmt_state(pass: &Pass<'_>, t: TypeId) -> bool {
    let Some(art) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let t = unalias_readonly(&art.types, t);
    if !matches!(art.types.get(t), TypeData::Named(_)) {
        return false;
    }
    let obj = named_obj(&art.types, t);
    obj.name(&art.objects) == "State"
        && obj
            .pkg(&art.objects)
            .is_some_and(|p| art.packages.get(p).path() == "fmt")
}

/// `isFormatter`.
fn is_formatter(cx: &mut Cx<'_, '_>, typ: TypeId) -> bool {
    let Some(art) = cx.pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let is_type_param = matches!(
        art.types.get(unalias_readonly(&art.types, typ)),
        TypeData::TypeParam(_)
    );
    if matches!(art.types.get(typ.underlying(&art.types)), TypeData::Interface(_))
        && !is_type_param
    {
        return true;
    }
    let Some((_, sig)) = lookup_method(cx, typ, "Format") else {
        return false;
    };
    let pass = cx.pass;
    let (params, results) = (
        signature_params(&art.types, sig),
        signature_results(&art.types, sig),
    );
    tuple_len(&art.types, params) == 2
        && tuple_len(&art.types, results) == 0
        && tuple_type(pass, params, 0).is_some_and(|t| is_fmt_state(pass, t))
        && tuple_type(pass, params, 1).is_some_and(|t| is_basic(pass, t, BasicKind::Int32))
}

/// `isFunctionValue`: the type itself, not its underlying.
fn is_function_value(pass: &Pass<'_>, e: &Expr) -> bool {
    let (Some(art), Some(t)) = (pass.pkg().type_artifacts.as_ref(), type_of(pass, e)) else {
        return false;
    };
    matches!(art.types.get(t), TypeData::Signature(_))
}

/// `isStringer`: `func() string`, the result exactly the predeclared `string`.
fn is_stringer_sig(pass: &Pass<'_>, sig: TypeId) -> bool {
    let Some(art) = pass.pkg().type_artifacts.as_ref() else {
        return false;
    };
    let (params, results) = (
        signature_params(&art.types, sig),
        signature_results(&art.types, sig),
    );
    tuple_len(&art.types, params) == 0
        && tuple_len(&art.types, results) == 1
        && tuple_type(pass, results, 0).is_some_and(|t| {
            matches!(art.types.get(t), TypeData::Basic(b) if b.kind() == BasicKind::String)
        })
}

/// `recursiveStringer`: is `e` the receiver (or `&receiver`) of the `String`
/// / `Error` method whose body it is in? Returns the method's full name.
fn recursive_stringer(cx: &mut Cx<'_, '_>, e: &Expr) -> Option<String> {
    let pass = cx.pass;
    let art = pass.pkg().type_artifacts.as_ref()?;
    let info = pass.types_info()?;
    let typ = type_of(pass, e)?;

    // It's unlikely to be a recursive stringer if it has a Format method.
    if is_formatter(cx, typ) {
        return None;
    }

    let pos = e.pos().0;
    let mut method = None;
    for name in ["String", "Error"] {
        let Some((obj, sig)) = lookup_method(cx, typ, name) else {
            continue;
        };
        if obj.pkg(&art.objects) != Some(art.type_pkg) {
            continue;
        }
        let Some(declared) = declared_method(cx, obj) else {
            continue;
        };
        if let Some(decl) = method_decl(pass, declared).filter(|d| d.0 <= pos && pos < d.1) {
            method = Some((obj, sig, decl.2));
            break;
        }
    }
    let (obj, sig, recv) = method?;
    if !is_stringer_sig(pass, sig) {
        return None;
    }
    // Is it the receiver r, or &r?
    let e = match e {
        Expr::UnaryExpr(UnaryExpr {
            op: Token::AND, x, ..
        }) => &**x,
        _ => e,
    };
    let Expr::Ident(id) = e else {
        return None;
    };
    if recv.is_none() || info.uses.get(&id.id).copied() != recv {
        return None;
    }
    Some(guff_analysis::code::type_func_name(
        &art.types,
        &art.objects,
        &art.packages,
        obj,
    ))
}

/// The method as the source declares it (`Func.Origin()`); a method looked
/// up on an instance over the receiver's own type parameters is a copy guff
/// does not link back, so that goes through the generic type's method of the
/// same name.
fn declared_method(cx: &mut Cx<'_, '_>, obj: ObjectId) -> Option<ObjectId> {
    let art = cx.pass.pkg().type_artifacts.as_ref()?;
    let origin = guff_types::object::func::func_origin(&art.objects, obj);
    if origin != obj {
        return Some(origin);
    }
    let types = scratch(cx)?;
    let ObjectData::Func(f) = art.objects.get(obj) else {
        return None;
    };
    let ObjectData::Var(recv) = art.objects.get(signature_recv(types, f.typ()?)?) else {
        return None;
    };
    let mut t = unalias_readonly(types, recv.typ());
    if let TypeData::Pointer(p) = types.get(t) {
        t = unalias_readonly(types, p.elem());
    }
    if !matches!(types.get(t), TypeData::Named(_)) {
        return Some(obj);
    }
    let generic = guff_types::named::named_origin(types, t);
    let name = f.name();
    (0..guff_types::named::named_num_methods(types, generic))
        .map(|i| guff_types::named::named_method(types, generic, i))
        .find(|&m| m.name(&art.objects) == name)
        .or(Some(obj))
}

/// The extent of method `obj`'s `Scope()` and its declared receiver.
fn method_decl(pass: &Pass<'_>, obj: ObjectId) -> Option<(i64, i64, Option<ObjectId>)> {
    let info = pass.types_info()?;
    for file in pass.files() {
        for decl in &file.decls {
            let Decl::FuncDecl(fd) = decl else {
                continue;
            };
            if info.defs.get(&fd.name.id).and_then(|o| *o) != Some(obj) {
                continue;
            }
            let recv = fd
                .recv
                .as_ref()
                .and_then(|r| r.list.first())
                .and_then(|f| f.names.first())
                .and_then(|n| info.defs.get(&n.id).and_then(|o| *o));
            // A function's scope runs from its type to the end of its body.
            let end = fd.body.as_ref().map_or_else(|| fd.ty.end(), |b| b.end());
            return Some((fd.ty.pos().0, end.0, recv));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff::ast::BasicLit;

    fn lit(value: &str) -> Expr {
        Expr::BasicLit(BasicLit {
            kind: Some(Token::STRING),
            value: value.to_string(),
            ..Default::default()
        })
    }

    #[test]
    fn unquote_msg_is_byte_exact() {
        // `\xff` is one byte, not U+00FF (two bytes in UTF-8).
        assert_eq!(unquote_msg(&lit(r#""a\xffb""#)), Some(vec![b'a', 0xff, b'b']));
        assert_eq!(unquote_msg(&lit(r#""\101""#)), Some(vec![b'A']));
        assert_eq!(unquote_msg(&lit(r#""é\t""#)), Some("é\t".as_bytes().to_vec()));
        assert_eq!(unquote_msg(&lit("`a\r\nb`")), Some(b"a\nb".to_vec()));
        assert_eq!(unquote_msg(&lit(r#""""#)), Some(Vec::new()));
        assert_eq!(unquote_msg(&lit("``")), Some(Vec::new()));
    }

    #[test]
    fn unquote_msg_rejects_what_node_string_does_not_unquote() {
        // A parenthesized literal prints as `("")`, which does not unquote.
        let paren = Expr::ParenExpr(guff::ast::ParenExpr {
            lparen: Default::default(),
            x: Box::new(lit(r#""""#)),
            rparen: Default::default(),
            id: 0,
        });
        assert_eq!(unquote_msg(&paren), None);
        assert_eq!(unquote_msg(&lit(r#""\q""#)), None);
    }

    #[test]
    fn decode_rune_matches_go() {
        assert_eq!(decode_rune(b"d"), ('d', 1));
        assert_eq!(decode_rune("é".as_bytes()), ('é', 2));
        assert_eq!(decode_rune(&[0xff, b'd']), (char::REPLACEMENT_CHARACTER, 1));
        assert_eq!(decode_rune(&[0xc3]), (char::REPLACEMENT_CHARACTER, 1));
    }
}
