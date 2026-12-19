//! `struct-tag` — port of revive v1.17.1 `rule/struct_tag.go`.
//!
//! Every upstream tag checker (asn1, bson, cbor, codec, datastore, default,
//! json, mapstructure, properties, protobuf, required, spanner, toml, url,
//! validate, xml, yaml), the per-struct duplicate tag name / tag number
//! bookkeeping (`checkContext`), and the user-defined options of `Configure`
//! (`"key,opt1,opt2"` adds options, `"!key"` omits the key entirely).

use std::collections::{HashMap, HashSet};

use guff::ast::{Expr, Field};
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;
use guff_gostd::strconv;

use crate::astfmt::expr_gofmt;
use crate::config::rule_arguments;
use crate::failure::Failure;
use crate::settings::RuleArgument;
use crate::util::go_version_at_least;

/// Upstream `StructTagRule` after `Configure`.
#[derive(Default)]
struct RuleConfig {
    /// key -> user-defined options (`r.userDefined`).
    user_defined: HashMap<String, Vec<String>>,
    /// keys that must not be analyzed (`r.omittedTags`).
    omitted: HashSet<String>,
}

fn configure(pass: &Pass<'_>) -> RuleConfig {
    let mut cfg = RuleConfig::default();
    // Upstream rejects a non-string argument with a configuration error that
    // aborts the run; guff skips it instead.
    for arg in rule_arguments(pass, "struct-tag") {
        let RuleArgument::String(item) = arg else {
            continue;
        };
        let mut parts = item.split(',');
        let key_str = parts.next().unwrap_or("").trim();
        if let Some(omitted) = key_str.strip_prefix('!') {
            cfg.omitted.insert(omitted.to_string());
            continue;
        }
        let entry = cfg.user_defined.entry(key_str.to_string()).or_default();
        for opt in parts {
            entry.push(opt.trim().to_string());
        }
    }
    cfg
}

pub struct Checker {
    cfg: RuleConfig,
    is_at_least_go124: bool,
    failures: Vec<Failure>,
}

impl Checker {
    pub fn new(pass: &Pass<'_>) -> Self {
        Self {
            cfg: configure(pass),
            is_at_least_go124: go_version_at_least(pass, 1, 24),
            failures: Vec::new(),
        }
    }

    /// Upstream `lintStructTagRule.Visit`: one `checkContext` per struct type,
    /// nested struct types get their own.
    pub fn visit(&mut self, n: NodeRef<'_>) {
        let NodeRef::StructType(st) = n else {
            return;
        };
        if st.fields.list.is_empty() {
            return;
        }
        let mut ctx = CheckContext {
            cfg: &self.cfg,
            used_tag_nbr: HashMap::new(),
            used_tag_name: HashSet::new(),
            common_options: HashSet::new(),
            is_at_least_go124: self.is_at_least_go124,
        };
        for field in &st.fields.list {
            if field.tag.is_some() {
                check_tagged_field(&mut ctx, field, &mut self.failures);
            }
        }
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut c = Checker::new(pass);
    for file in pass.files() {
        walk::inspect(NodeRef::File(file), |n| {
            if let Some(n) = n {
                c.visit(n);
            }
            true
        });
    }
    c.into_failures()
}

struct CheckContext<'c> {
    cfg: &'c RuleConfig,
    /// Used tag numbers, one namespace per tag key (`useTagNbr`).
    used_tag_nbr: HashMap<&'static str, HashSet<i64>>,
    /// `usedTagName`: `key:name` entries from `checkTagNameIfNeed` and bare
    /// names from the cbor checker share this one set, as upstream.
    used_tag_name: HashSet<String>,
    /// `commonOptions`: codec options set on the `_struct` field.
    common_options: HashSet<String>,
    is_at_least_go124: bool,
}

impl CheckContext<'_> {
    /// Reports whether `number` was already used for `key`, marking it used.
    fn use_tag_nbr(&mut self, key: &'static str, number: i64) -> bool {
        !self.used_tag_nbr.entry(key).or_default().insert(number)
    }

    fn is_user_defined(&self, key: &str, opt: &str) -> bool {
        self.cfg
            .user_defined
            .get(key)
            .is_some_and(|opts| opts.iter().any(|o| o == opt))
    }
}

#[derive(Debug, Clone)]
struct Tag {
    key: String,
    name: String,
    options: Vec<String>,
}

const MSG_TYPE_MISMATCH: &str = "type mismatch between field type and default value type";

fn unknown_option(opt: &str) -> String {
    format!("unknown option {}", go_quote(opt))
}

fn duplicated_option(opt: &str) -> String {
    format!("duplicated option {}", go_quote(opt))
}

fn duplicated_tag_number(n: i64) -> String {
    format!("duplicated tag number {n}")
}

/// `%q` of a decoded tag string (see [`unquote_tag_value`] for the bytes that
/// are not UTF-8).
fn go_quote(s: &str) -> String {
    strconv::quote_bytes(&to_go_bytes(s))
}

/// `%s` of a decoded tag string. Go writes the raw bytes; a Rust message can
/// only hold UTF-8, so the stray bytes become U+FFFD here.
fn go_str(s: &str) -> String {
    String::from_utf8_lossy(&to_go_bytes(s)).into_owned()
}

/// A tag value byte that is not part of valid UTF-8 (only `\xNN` / octal
/// escapes of 0x80-0xFF can make one) is carried as `RAW_BYTE_BASE + byte`, a
/// plane-16 private-use char, so that comparisons stay byte-exact: Go keeps
/// `"\xff"` and `"ÿ"` apart and `"\xc3\xbf"` equal to `"ÿ"`.
const RAW_BYTE_BASE: u32 = 0x10_FF00;

fn to_go_bytes(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        let v = c as u32;
        if (RAW_BYTE_BASE + 0x80..=RAW_BYTE_BASE + 0xFF).contains(&v) {
            out.push((v - RAW_BYTE_BASE) as u8);
        } else {
            let mut buf = [0; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
    }
    out
}

/// `strconv.Unquote` of a double-quoted tag value, byte-exact: `\x` and octal
/// escapes yield single bytes, which `guff_gostd::strconv::unquote` widens to
/// Latin-1 chars.
fn unquote_tag_value(q: &str) -> Option<String> {
    let inner = q.strip_prefix('"')?.strip_suffix('"')?;
    let mut bytes: Vec<u8> = Vec::with_capacity(inner.len());
    let mut rest = inner;
    while !rest.is_empty() {
        let b = rest.as_bytes();
        if b[0] == b'\n' || b[0] == b'"' {
            return None;
        }
        if b[0] == b'\\' && b.len() >= 2 && (b[1] == b'x' || (b'0'..=b'7').contains(&b[1])) {
            let (c, _, next) = strconv::unquote_char(rest, b'"').ok()?;
            bytes.push(c as u32 as u8);
            rest = next;
            continue;
        }
        let (c, _, next) = strconv::unquote_char(rest, b'"').ok()?;
        let mut buf = [0; 4];
        bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        rest = next;
    }
    Some(from_go_bytes(&bytes))
}

fn from_go_bytes(mut b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len());
    loop {
        match std::str::from_utf8(b) {
            Ok(s) => {
                out.push_str(s);
                return out;
            }
            Err(e) => {
                let (ok, bad) = b.split_at(e.valid_up_to());
                out.push_str(std::str::from_utf8(ok).unwrap_or_default());
                let n = e.error_len().unwrap_or(bad.len());
                for &x in &bad[..n] {
                    out.push(char::from_u32(RAW_BYTE_BASE + u32::from(x)).unwrap_or('\u{FFFD}'));
                }
                b = &bad[n..];
            }
        }
    }
}

/// `strconv.Atoi`.
fn atoi(s: &str) -> Option<i64> {
    strconv::parse_int(s, 10, 64).ok()
}

/// `end` is the end of upstream's `Node`: the tag literal, which a raw string
/// can carry onto later lines, or the whole field.
fn push(failures: &mut Vec<Failure>, pos: i64, end: i64, message: String) {
    failures.push(Failure {
        rule: "struct-tag",
        pos: pos as u32,
        end: Some(end as u32),
        message,
        ..Failure::default()
    });
}

/// Upstream `checkTaggedField`.
fn check_tagged_field(ctx: &mut CheckContext<'_>, field: &Field, failures: &mut Vec<Failure>) {
    let Some(tag_lit) = &field.tag else {
        return;
    };
    let tag_pos = tag_lit.value_pos.0;
    let tag_end = tag_lit.end().0;
    // `structtag.Parse(strings.Trim(field.Tag.Value, "`"))`: the literal's
    // source text, so an interpreted string literal keeps its `"` and fails.
    let raw = tag_lit.value.trim_matches('`');
    let Some(tags) = parse_struct_tags(raw) else {
        push(failures, tag_pos, tag_end, "malformed tag".into());
        return;
    };

    let mut analyzed: HashSet<&str> = HashSet::new();
    for tag in &tags {
        if ctx.cfg.omitted.contains(&tag.key) {
            continue;
        }
        if let Some(msg) = check_tag_name_if_need(ctx, tag) {
            push(failures, tag_pos, tag_end, format!("{msg} in {} tag", tag.key));
        }
        if let Some(msg) = check_options_on_ignored_field(tag) {
            push(failures, tag_pos, tag_end, format!("{msg} in {} tag", tag.key));
        }
        let result = match tag.key.as_str() {
            "asn1" => check_asn1_tag(ctx, tag, field),
            "bson" => check_simple(ctx, tag, &["inline", "minsize", "omitempty"]),
            "cbor" => check_cbor_tag(ctx, tag),
            "codec" => check_codec_tag(ctx, tag, field),
            "datastore" => check_simple(ctx, tag, &["flatten", "noindex", "omitempty"]),
            "default" => check_default_tag(tag, field),
            "json" => check_json_tag(ctx, tag),
            "mapstructure" => check_simple(ctx, tag, &["omitempty", "reminder", "squash"]),
            "properties" => check_properties_tag(tag, field),
            "protobuf" => check_protobuf_tag(ctx, tag),
            "required" => check_required_tag(tag),
            "spanner" => check_simple(ctx, tag, &[]),
            "toml" => check_simple(ctx, tag, &["omitempty"]),
            "url" => check_url_tag(ctx, tag),
            "validate" => check_validate_tag(ctx, tag),
            "xml" => check_simple(
                ctx,
                tag,
                &[
                    "any", "attr", "cdata", "chardata", "comment", "innerxml", "omitempty",
                    "typeattr",
                ],
            ),
            "yaml" => check_simple(ctx, tag, &["flow", "inline", "omitempty"]),
            _ => continue, // no checker for the tag
        };
        if let Err(msg) = result {
            push(failures, tag_pos, tag_end, format!("{msg} in {} tag", tag.key));
        }
        analyzed.insert(tag.key.as_str());
    }

    if shall_warn_on_unexported_field(field, &analyzed) {
        push(
            failures,
            field.pos().0,
            // `Field.End()` is its tag's end here: the field has one.
            tag_end,
            format!("tag on not-exported field {}", field.names[0].name),
        );
    }
}

/// Upstream `shallWarnOnUnexportedField` (with `tagKeyToSpecialField`:
/// `_struct` is codec's struct-wide options field).
fn shall_warn_on_unexported_field(field: &Field, analyzed: &HashSet<&str>) -> bool {
    if field.names.len() != 1 {
        return false;
    }
    let name = &field.names[0];
    if name.is_exported() {
        return false;
    }
    !(analyzed.contains("codec") && name.name == CODEC_SPECIAL_FIELD)
}

/// Upstream `checkTagNameIfNeed`.
fn check_tag_name_if_need(ctx: &mut CheckContext<'_>, tag: &Tag) -> Option<String> {
    if tag.name.is_empty() || tag.name == "-" {
        return None;
    }
    match tag.key.as_str() {
        "bson" | "codec" | "json" | "protobuf" | "spanner" | "xml" | "yaml" => {}
        _ => return None,
    }
    // `getTagName`: protobuf names its field with a `name=` option.
    let tag_name = if tag.key == "protobuf" {
        tag.options.iter().find_map(|o| o.strip_prefix("name="))?
    } else {
        tag.name.as_str()
    };
    if tag_name.is_empty() {
        return None;
    }
    let map_key = format!("{}:{}", tag.key, tag_name);
    if !ctx.used_tag_name.insert(map_key) {
        return Some(format!("duplicated tag name {}", go_quote(tag_name)));
    }
    None
}

/// Upstream `checkOptionsOnIgnoredField`.
fn check_options_on_ignored_field(tag: &Tag) -> Option<String> {
    if tag.name != "-" {
        return None;
    }
    match tag.options.len() {
        0 => None,
        1 => {
            let opt = tag.options[0].trim();
            if opt.is_empty() {
                None // accept "-," as options
            } else {
                Some(format!("useless option {} for ignored field", go_str(opt)))
            }
        }
        _ => Some(format!(
            "useless options {} for ignored field",
            go_str(&tag.options.join(","))
        )),
    }
}

/// The checkers that only accept a fixed option list plus the user-defined
/// ones: bson, datastore, mapstructure, spanner, toml, xml, yaml.
fn check_simple(ctx: &CheckContext<'_>, tag: &Tag, known: &[&str]) -> Result<(), String> {
    for opt in &tag.options {
        if known.contains(&opt.as_str()) || ctx.is_user_defined(&tag.key, opt) {
            continue;
        }
        return Err(unknown_option(opt));
    }
    Ok(())
}

fn check_asn1_tag(ctx: &mut CheckContext<'_>, tag: &Tag, field: &Field) -> Result<(), String> {
    // `slices.Concat(tag.Options, []string{tag.Name})`
    for opt in tag.options.iter().chain(std::iter::once(&tag.name)) {
        match opt.as_str() {
            "application" | "explicit" | "generalized" | "ia5" | "omitempty" | "optional"
            | "set" | "utf8" => {}
            _ => check_compound_asn1_option(ctx, opt, field.ty.as_ref())?,
        }
    }
    Ok(())
}

fn check_compound_asn1_option(
    ctx: &mut CheckContext<'_>,
    opt: &str,
    field_type: Option<&Expr>,
) -> Result<(), String> {
    let (key, value) = opt.split_once(':').unwrap_or((opt, ""));
    match key {
        "tag" => {
            let Some(number) = atoi(value) else {
                return Err(format!("tag must be a number but is {}", go_quote(value)));
            };
            if ctx.use_tag_nbr("asn1", number) {
                return Err(duplicated_tag_number(number));
            }
        }
        "default" => {
            if !type_value_match(field_type, value) {
                return Err(MSG_TYPE_MISMATCH.into());
            }
        }
        _ => {
            if !ctx.is_user_defined("asn1", opt) {
                return Err(unknown_option(opt));
            }
        }
    }
    Ok(())
}

fn check_default_tag(tag: &Tag, field: &Field) -> Result<(), String> {
    if !type_value_match(field.ty.as_ref(), &tag.name) {
        return Err(MSG_TYPE_MISMATCH.into());
    }
    Ok(())
}

fn check_cbor_tag(ctx: &mut CheckContext<'_>, tag: &Tag) -> Result<(), String> {
    let mut has_to_array = false;
    let mut has_omit_empty_or_zero = false;
    let mut has_key_as_int = false;

    for opt in &tag.options {
        match opt.as_str() {
            "omitempty" | "omitzero" => has_omit_empty_or_zero = true,
            "toarray" => {
                if !tag.name.is_empty() {
                    return Err(r#"tag name for option "toarray" should be empty"#.into());
                }
                has_to_array = true;
            }
            "keyasint" => {
                let Some(int_key) = atoi(&tag.name) else {
                    return Err(r#"tag name for option "keyasint" should be an integer"#.into());
                };
                if ctx.use_tag_nbr("cbor", int_key) {
                    return Err(format!("duplicated integer key {int_key}"));
                }
                has_key_as_int = true;
            }
            _ => {
                if !ctx.is_user_defined("cbor", opt) {
                    return Err(unknown_option(opt));
                }
            }
        }
    }

    // Duplicated tag names: the bare name, in the set `checkTagNameIfNeed`
    // fills with `key:name` entries.
    if !tag.name.is_empty() && !ctx.used_tag_name.insert(tag.name.clone()) {
        return Err(format!("duplicated tag name {}", go_str(&tag.name)));
    }

    if !has_key_as_int && atoi(&tag.name).is_some() {
        return Err(r#"integer tag names are only allowed in presence of "keyasint" option"#.into());
    }

    if has_to_array && has_omit_empty_or_zero {
        return Err(
            r#"options "omitempty" and "omitzero" are ignored in presence of "toarray" option"#
                .into(),
        );
    }
    Ok(())
}

const CODEC_SPECIAL_FIELD: &str = "_struct";

fn check_codec_tag(ctx: &mut CheckContext<'_>, tag: &Tag, field: &Field) -> Result<(), String> {
    let must_add_to_common =
        field.names.len() == 1 && field.names[0].name == CODEC_SPECIAL_FIELD;
    for opt in &tag.options {
        if must_add_to_common {
            ctx.common_options.insert(opt.clone());
        } else if ctx.common_options.contains(opt) {
            return Err(format!(
                "redundant option {}, already set for all fields",
                go_quote(opt)
            ));
        }
        match opt.as_str() {
            "omitempty" | "toarray" | "int" | "uint" | "float" | "-" | "omitemptyarray" => {}
            _ => {
                if !ctx.is_user_defined("codec", opt) {
                    return Err(unknown_option(opt));
                }
            }
        }
    }
    Ok(())
}

fn check_json_tag(ctx: &CheckContext<'_>, tag: &Tag) -> Result<(), String> {
    for opt in &tag.options {
        match opt.as_str() {
            "omitempty" | "string" => {}
            "" => {
                // special case for JSON key "-"
                if tag.name != "-" {
                    return Err("option can not be empty".into());
                }
            }
            "omitzero" => {
                if !ctx.is_at_least_go124 {
                    return Err(r#"prior Go 1.24, option "omitzero" is unsupported"#.into());
                }
            }
            _ => {
                if !ctx.is_user_defined("json", opt) {
                    return Err(unknown_option(opt));
                }
            }
        }
    }
    Ok(())
}

fn check_properties_tag(tag: &Tag, field: &Field) -> Result<(), String> {
    let mut seen: HashSet<&str> = HashSet::new();
    for opt in &tag.options {
        let Some((key, value)) = opt.split_once('=') else {
            return Err(format!("unknown or malformed option {}", go_quote(opt)));
        };
        if !seen.insert(key) {
            return Err(duplicated_option(key));
        }
        if value.trim().is_empty() {
            return Err(format!(
                "option {} not of the form {key}=value",
                go_quote(key)
            ));
        }
        match key {
            "default" => {
                if !type_value_match(field.ty.as_ref(), value) {
                    return Err(MSG_TYPE_MISMATCH.into());
                }
            }
            "layout" => {
                let ty = field.ty.as_ref().map(expr_gofmt).unwrap_or_default();
                if ty != "time.Time" {
                    return Err(
                        "layout option is only applicable to fields of type time.Time".into(),
                    );
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn check_protobuf_tag(ctx: &mut CheckContext<'_>, tag: &Tag) -> Result<(), String> {
    match tag.name.as_str() {
        "bytes" | "fixed32" | "fixed64" | "group" | "varint" | "zigzag32" | "zigzag64" => {}
        _ => return Err(format!("invalid tag name {}", go_quote(&tag.name))),
    }

    let mut seen: HashSet<&str> = HashSet::new();
    let mut has_name = false;
    for opt in &tag.options {
        let opt = opt.split_once('=').map_or(opt.as_str(), |(k, _)| k);
        if let Some(number) = atoi(opt) {
            if ctx.use_tag_nbr("protobuf", number) {
                return Err(duplicated_tag_number(number));
            }
            continue; // option is an integer
        }
        match opt {
            "json" | "opt" | "proto3" | "rep" | "req" => {}
            "name" => has_name = true,
            _ => {
                if ctx.is_user_defined("protobuf", opt) {
                    continue;
                }
                return Err(unknown_option(opt));
            }
        }
        if !seen.insert(opt) {
            return Err(duplicated_option(opt));
        }
    }

    if !has_name {
        return Err(r#"mandatory option "name" not found"#.into());
    }
    Ok(())
}

fn check_required_tag(tag: &Tag) -> Result<(), String> {
    match tag.name.as_str() {
        "true" | "false" => Ok(()),
        _ => Err(r#"required should be "true" or "false""#.into()),
    }
}

fn check_url_tag(ctx: &CheckContext<'_>, tag: &Tag) -> Result<(), String> {
    let mut delimiter: Option<&str> = None;
    for opt in &tag.options {
        match opt.as_str() {
            "int" | "omitempty" | "numbered" | "brackets" | "unix" | "unixmilli" | "unixnano" => {}
            "comma" | "semicolon" | "space" => match delimiter {
                None => delimiter = Some(opt),
                Some(prev) => {
                    return Err(format!(
                        "can not set both {} and {} as delimiters",
                        go_quote(opt),
                        go_quote(prev)
                    ));
                }
            },
            _ => {
                if !ctx.is_user_defined("url", opt) {
                    return Err(unknown_option(opt));
                }
            }
        }
    }
    Ok(())
}

fn check_validate_tag(ctx: &CheckContext<'_>, tag: &Tag) -> Result<(), String> {
    let mut previous: &str = "";
    let mut seen_keys = false;
    for opt in std::iter::once(&tag.name).chain(tag.options.iter()) {
        match opt.as_str() {
            "keys" => {
                if previous != "dive" {
                    return Err(r#"option "keys" must follow a "dive" option"#.into());
                }
                seen_keys = true;
            }
            "endkeys" => {
                if !seen_keys {
                    return Err(r#"option "endkeys" without a previous "keys" option"#.into());
                }
                seen_keys = false;
            }
            _ => check_validate_options_alternatives(ctx, opt.split('|'))?,
        }
        previous = opt;
    }
    Ok(())
}

fn check_validate_options_alternatives<'a>(
    ctx: &CheckContext<'_>,
    alternatives: impl Iterator<Item = &'a str>,
) -> Result<(), String> {
    for alternative in alternatives {
        let alternative = alternative.trim();
        if let Some((lhs, _)) = alternative.split_once('=') {
            if VALIDATE_LHS.contains(&lhs) || ctx.is_user_defined("validate", lhs) {
                continue;
            }
            return Err(unknown_option(lhs));
        }
        // `areValidateOpts`: the first piece that is not a single option.
        let bad = alternative
            .split('|')
            .find(|o| !VALIDATE_SINGLE_OPTIONS.contains(o));
        match bad {
            None => continue,
            Some(bad) if ctx.is_user_defined("validate", bad) => continue,
            Some(bad) => return Err(unknown_option(bad)),
        }
    }
    Ok(())
}

/// Upstream `typeValueMatch`: only a bare `bool` / `float64` / `int`
/// identifier is checked.
fn type_value_match(t: Option<&Expr>, val: &str) -> bool {
    let Some(Expr::Ident(id)) = t else {
        return true;
    };
    match id.name.as_str() {
        "bool" => val == "true" || val == "false",
        "float64" => strconv::parse_float(val).is_ok(),
        "int" => strconv::parse_int(val, 10, 64).is_ok(),
        _ => true,
    }
}

/// `structtag.Parse` (fatih/structtag v1.2.0). `None` is either a parse error
/// or upstream's `nil, nil` for a non-empty tag of only spaces — both read as
/// "malformed tag".
fn parse_struct_tags(raw: &str) -> Option<Vec<Tag>> {
    let mut tags = Vec::new();
    let has_tag = !raw.is_empty();
    let mut tag = raw;
    while !tag.is_empty() {
        tag = tag.trim_start_matches(' ');
        if tag.is_empty() {
            break;
        }
        let b = tag.as_bytes();
        let mut i = 0;
        while i < b.len() && b[i] > b' ' && b[i] != b':' && b[i] != b'"' && b[i] != 0x7f {
            i += 1;
        }
        if i == 0 || i + 1 >= b.len() || b[i] != b':' || b[i + 1] != b'"' {
            return None;
        }
        let key = &tag[..i];
        tag = &tag[i + 1..];

        let b = tag.as_bytes();
        let mut i = 1;
        while i < b.len() && b[i] != b'"' {
            if b[i] == b'\\' {
                i += 1;
            }
            i += 1;
        }
        if i >= b.len() {
            return None;
        }
        let qvalue = &tag[..i + 1];
        tag = &tag[i + 1..];
        let value = unquote_tag_value(qvalue)?;

        let mut parts = value.split(',');
        let name = parts.next().unwrap_or("").to_string();
        let options = parts.map(str::to_string).collect();
        tags.push(Tag {
            key: key.to_string(),
            name,
            options,
        });
    }
    if has_tag && tags.is_empty() {
        return None;
    }
    Some(tags)
}

const VALIDATE_SINGLE_OPTIONS: &[&str] = &[
    "alpha", "alphanum", "alphanumunicode", "alphaunicode", "ascii", "base32", "base64",
    "base64rawurl", "base64url", "bcp47_language_tag", "bic", "boolean", "btc_addr",
    "btc_addr_bech32", "cidr", "cidrv4", "cidrv6", "contains", "containsany", "containsrune",
    "credit_card", "cron", "cve", "datauri", "datetime", "dir", "dirpath", "dive",
    "dns_rfc1035_label", "e164", "ein", "email", "endsnotwith", "endswith", "eq",
    "eq_ignore_case", "eqcsfield", "eqfield", "eth_addr", "eth_addr_checksum", "excluded_if",
    "excluded_unless", "excluded_with", "excluded_with_all", "excluded_without",
    "excluded_without_all", "excludes", "excludesall", "excludesrune", "fieldcontains",
    "fieldexcludes", "file", "filepath", "fqdn", "gt", "gtcsfield", "gte", "gtecsfield",
    "gtefield", "gtfield", "hexadecimal", "hexcolor", "hostname", "hostname_port",
    "hostname_rfc1123", "hsl", "hsla", "html", "html_encoded", "http_url", "image", "ip",
    "ip4_addr", "ip6_addr", "ip_addr", "ipv4", "ipv6", "isbn", "isbn10", "isbn13", "isdefault",
    "iso3166_1_alpha2", "iso3166_1_alpha2_eu", "iso3166_1_alpha3", "iso3166_1_alpha3_eu",
    "iso3166_1_alpha_numeric", "iso3166_1_alpha_numeric_eu", "iso3166_2", "iso4217",
    "iso4217_numeric", "issn", "json", "jwt", "latitude", "len", "longitude", "lowercase", "lt",
    "ltcsfield", "lte", "ltecsfield", "ltefield", "ltfield", "luhn_checksum", "mac", "max",
    "md4", "md5", "min", "mongodb", "mongodb_connection_string", "multibyte", "ne",
    "ne_ignore_case", "necsfield", "nefield", "number", "numeric", "omitempty", "omitnil",
    "omitzero", "oneof", "oneofci", "port", "postcode_iso3166_alpha2",
    "postcode_iso3166_alpha2_field", "printascii", "required", "required_if", "required_unless",
    "required_with", "required_with_all", "required_without", "required_without_all", "rgb",
    "rgba", "ripemd128", "ripemd160", "semver", "sha256", "sha384", "sha512", "skip_unless",
    "spicedb", "ssn", "startsnotwith", "startswith", "tcp4_addr", "tcp6_addr", "tcp_addr",
    "tiger128", "tiger160", "tiger192", "timezone", "udp4_addr", "udp6_addr", "udp_addr",
    "ulid", "unique", "unix_addr", "uppercase", "uri", "url", "url_encoded", "urn_rfc2141",
    "uuid", "uuid3", "uuid3_rfc4122", "uuid4", "uuid4_rfc4122", "uuid5", "uuid5_rfc4122",
    "uuid_rfc4122", "validateFn",
];

/// `validateLHS`: options used as `<option>=<RHS>`.
const VALIDATE_LHS: &[&str] = &[
    "contains", "containsany", "containsfield", "containsrune", "datetime", "endsnotwith",
    "endswith", "eq", "eq_ignore_case", "eqcsfield", "eqfield", "excluded_if", "excluded_unless",
    "excluded_with", "excluded_with_all", "excluded_without", "excluded_without_all", "excludes",
    "excludesall", "excludesfield", "excludesrune", "fieldcontains", "fieldexcludes", "gt",
    "gtcsfield", "gte", "gtecsfield", "gtefield", "gtfield", "len", "lt", "ltcsfield", "lte",
    "ltecsfield", "ltefield", "ltfield", "max", "min", "ne", "ne_ignore_case", "necsfield",
    "nefield", "oneof", "oneofci", "required_if", "required_unless", "required_with",
    "required_with_all", "required_without", "required_without_all", "skip_unless", "spicedb",
    "startsnotwith", "startswith", "unique", "validateFn",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_json_tag() {
        let tags = parse_struct_tags(r#"json:"name,omitempty" yaml:"name""#).unwrap();
        assert_eq!(tags.len(), 2);
        assert_eq!(tags[0].key, "json");
        assert_eq!(tags[0].name, "name");
        assert_eq!(tags[0].options, vec!["omitempty"]);
    }

    #[test]
    fn parse_like_fatih_structtag() {
        // only spaces: upstream returns `nil, nil` -> "malformed tag"
        assert!(parse_struct_tags("   ").is_none());
        assert_eq!(parse_struct_tags("").unwrap().len(), 0);
        // interpreted literal source keeps its quotes -> key syntax error
        assert!(parse_struct_tags(r#""json:\"a\"""#).is_none());
        // invalid escape fails strconv.Unquote
        assert!(parse_struct_tags(r#"json:"a\q""#).is_none());
        assert!(parse_struct_tags(r#"json:"a""#).is_some());
        assert!(parse_struct_tags(r#"json "a""#).is_none());
        assert!(parse_struct_tags(r#"json:a"#).is_none());
    }

    #[test]
    fn hex_and_octal_escapes_are_bytes() {
        let name = |raw: &str| parse_struct_tags(raw).unwrap()[0].name.clone();
        assert_eq!(go_quote(&name(r#"json:"\xff""#)), r#""\xff""#);
        assert_eq!(go_quote(&name(r#"json:"\377""#)), r#""\xff""#);
        assert_ne!(name(r#"json:"\xff""#), name("json:\"\u{ff}\""));
        assert_eq!(name(r#"json:"\xc3\xbf""#), name("json:\"\u{ff}\""));
        assert_eq!(name(r#"json:"\u00ff""#), "\u{ff}");
        assert_eq!(name(r#"json:"a\tb""#), "a\tb");
    }
}
