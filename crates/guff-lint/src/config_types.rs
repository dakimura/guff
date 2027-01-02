//! Refusing a config value golangci-lint cannot convert.
//!
//! viper decodes the whole config into `config.Config` before anything looks at
//! it, and a value of the wrong type anywhere is fatal: `lll.line-length: abc`
//! stops every command, whether or not `lll` is enabled. guff reads settings one
//! linter at a time and only those it knows, so [`check`] goes over the config
//! once, up front, with the types of upstream's structs. Those are in
//! `golangci-config-types.txt`, which `compat/config-types/run.sh` writes by
//! reflection on the pinned golangci-lint.
//!
//! The rules and the wording are mitchellh/mapstructure v1.5.0's `decode*`
//! functions, with `WeaklyTypedInput` and golangci-lint's `DecodeHookFunc`; see
//! [`crate::weak`] for the decoder that shares them.
//!
//! // DEFERRED: yaml.v3 turns an unquoted date into a `time.Time`, which
//! // upstream refuses for a string. serde_yaml gives the same string for the
//! // quoted and the unquoted form, so guff takes both.

use std::sync::OnceLock;

use guff_gostd::strconv;
use serde_yaml::{Mapping, Value};

use crate::config_format::date_type;
use crate::weak;

enum Type {
    /// `any` takes everything.
    Any,
    Bool,
    Int,
    Uint,
    Float,
    String,
    /// `time.Duration`: an `int64`, except that a string is parsed.
    Duration,
    List(Box<Type>),
    /// Keyed by strings.
    Map(Box<Type>),
    Struct(Vec<(&'static str, Type)>),
}

const TABLE: &str = include_str!("golangci-config-types.txt");

/// The type of the whole config.
fn config_type() -> &'static Type {
    static TYPE: OnceLock<Type> = OnceLock::new();
    TYPE.get_or_init(|| {
        let mut lines = TABLE.lines().peekable();
        lines.next_if(|l| l.starts_with('#'));
        Type::Struct(parse_fields(&mut lines, 0))
    })
}

type Lines = std::iter::Peekable<std::str::Lines<'static>>;

/// The fields written with an indent of `depth`.
fn parse_fields(lines: &mut Lines, depth: usize) -> Vec<(&'static str, Type)> {
    let mut fields = Vec::new();
    while let Some(line) = lines.next_if(|l| l.len() - l.trim_start().len() == depth) {
        let (name, ty) = line.trim_start().split_once(' ').expect("a name and a type");
        fields.push((name, parse_type(ty, lines, depth)));
    }
    fields
}

fn parse_type(ty: &'static str, lines: &mut Lines, depth: usize) -> Type {
    if let Some(elem) = ty.strip_prefix("[]") {
        return Type::List(Box::new(parse_type(elem, lines, depth)));
    }
    if let Some(elem) = ty.strip_prefix("map[string]") {
        return Type::Map(Box::new(parse_type(elem, lines, depth)));
    }
    // A pointer is decoded as what it points to.
    match ty.trim_start_matches('*') {
        "any" => Type::Any,
        "bool" => Type::Bool,
        "int" => Type::Int,
        "uint" => Type::Uint,
        "float64" => Type::Float,
        "string" => Type::String,
        "duration" => Type::Duration,
        "struct" => Type::Struct(parse_fields(lines, depth + 1)),
        other => unreachable!("golangci-config-types.txt: {other}"),
    }
}

/// Check a config that went through [`crate::settings::viper_settings`]. The
/// error is upstream's: one line for each value, sorted.
pub(crate) fn check(config: &Value) -> Result<(), String> {
    let mut errors = Vec::new();
    decode("", config, config_type(), &mut errors);
    if errors.is_empty() {
        return Ok(());
    }
    errors.sort();
    let mut out = format!(
        "can't unmarshal config by viper (flags, file): {} error(s) decoding:\n",
        errors.len()
    );
    for e in &errors {
        out.push_str("\n* ");
        out.push_str(e);
    }
    Err(out)
}

fn decode(name: &str, value: &Value, ty: &Type, errors: &mut Vec<String>) {
    let number = as_number(value);
    let value = number.as_ref().unwrap_or(value);
    match (ty, value) {
        // A null leaves the field alone.
        (Type::Any, _) | (_, Value::Null) => {}
        // A date is a Go struct, and mapstructure takes one for a map.
        (Type::Struct(_) | Type::Map(_), Value::Tagged(_)) => {}
        (_, Value::Tagged(_)) if date_type(value).is_none() => {}
        (Type::Struct(fields), Value::Mapping(map)) => {
            for (field, ty) in fields {
                if let Some(value) = lookup(map, field) {
                    let path = if name.is_empty() { (*field).to_string() } else { format!("{name}.{field}") };
                    decode(&path, value, ty, errors);
                }
            }
        }
        (Type::Map(elem), Value::Mapping(map)) => {
            // yaml.v3 makes a `map[any]any` of a mapping with a key that is not
            // a string, and `reflect.Value.String` does not look inside an `any`.
            let strings = map.keys().all(Value::is_string);
            for (key, value) in map {
                let key_name = key.as_str().filter(|_| strings).unwrap_or("<interface {} Value>");
                let path = format!("{name}[{key_name}]");
                let before = errors.len();
                decode(&path, key, &Type::String, errors);
                if errors.len() == before {
                    decode(&path, value, elem, errors);
                }
            }
        }
        // `decodeMapFromSlice`: the maps are merged, up to the first bad one.
        (Type::Map(_), Value::Sequence(seq)) => {
            for (i, item) in seq.iter().enumerate() {
                let before = errors.len();
                decode(&format!("{name}[{i}]"), item, ty, errors);
                if errors.len() != before {
                    break;
                }
            }
        }
        (Type::Struct(_) | Type::Map(_), _) => {
            errors.push(format!("'{name}' expected a map, got '{}'", kind(value)));
        }
        (Type::List(elem), Value::Sequence(seq)) => {
            for (i, item) in seq.iter().enumerate() {
                decode(&format!("{name}[{i}]"), item, elem, errors);
            }
        }
        (Type::List(_), Value::Mapping(map)) if map.is_empty() => {}
        // One value is a list of one. (`StringToSliceHookFunc` splits a string
        // for `[]string`, and any string will do there.)
        (Type::List(elem), _) => decode(&format!("{name}[0]"), value, elem, errors),
        (Type::Duration, Value::String(s)) => {
            if let Err(e) = crate::duration::parse_go_duration(s) {
                errors.push(format!("error decoding '{name}': {}", wrap_duration_error(&e)));
            }
        }
        (Type::Bool | Type::Int | Type::Uint | Type::Float, Value::String(s)) if !s.is_empty() => {
            if let Err(e) = parse_scalar(s, ty) {
                errors.push(format!("cannot parse '{name}' as {e}"));
            }
        }
        (_, Value::Sequence(_) | Value::Mapping(_) | Value::Tagged(_)) => {
            let ty = match ty {
                Type::Bool => "bool",
                Type::Int => "int",
                Type::Uint => "uint",
                Type::Float => "float64",
                Type::Duration => "time.Duration",
                _ => "string",
            };
            errors.push(format!(
                "'{name}' expected type '{ty}', got unconvertible type '{}', value: '{}'",
                go_type(value),
                go_value(value)
            ));
        }
        // Any scalar converts to any other.
        _ => {}
    }
}

/// The number yaml.v3 reads where serde_yaml has a string.
fn as_number(value: &Value) -> Option<Value> {
    value.as_str().and_then(weak::yaml_v3_number).map(Value::Number)
}

/// `decodeStructFromMap`: the exact key, or one that differs in case only.
fn lookup<'a>(map: &'a Mapping, field: &str) -> Option<&'a Value> {
    map.get(field).or_else(|| {
        let lower = field.to_lowercase();
        map.iter().find(|(k, _)| k.as_str().is_some_and(|k| k.to_lowercase() == lower)).map(|(_, v)| v)
    })
}

/// `strconv`'s verdict on a string where `ty` belongs, after `cannot parse … as`.
fn parse_scalar(s: &str, ty: &Type) -> Result<(), String> {
    match ty {
        Type::Bool => match s {
            "1" | "t" | "T" | "TRUE" | "true" | "True" | "0" | "f" | "F" | "FALSE" | "false" | "False" => Ok(()),
            _ => Err(format!("bool: strconv.ParseBool: parsing {}: invalid syntax", strconv::quote(s))),
        },
        Type::Uint => strconv::parse_uint(s, 0, 64)
            .map(drop)
            .map_err(|e| format!("uint: {}", strconv::num_error("ParseUint", s, e))),
        Type::Float => strconv::parse_float(s)
            .map(drop)
            .map_err(|e| format!("float: {}", strconv::num_error("ParseFloat", s, e))),
        _ => strconv::parse_int(s, 0, 64)
            .map(drop)
            .map_err(|e| format!("int: {}", strconv::num_error("ParseInt", s, e))),
    }
}

/// go-viper/mapstructure's `wrapTimeParseDurationError`, which means to leave
/// the value out and cuts at the last space.
fn wrap_duration_error(e: &str) -> &str {
    if e.starts_with("time: unknown unit ") {
        return "time: unknown unit";
    }
    e.rfind(' ').map_or(e, |i| &e[..i])
}

/// `reflect.Kind.String` of what the file's decoder makes of `value`.
fn kind(value: &Value) -> &'static str {
    match value {
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_i64() => "int",
        Value::Number(n) if n.is_u64() => "uint64",
        Value::Number(_) => "float64",
        Value::Sequence(_) => "slice",
        Value::Mapping(_) => "map",
        _ => "string",
    }
}

/// `reflect.Type.String` of the same.
fn go_type(value: &Value) -> &'static str {
    if let Some(date) = date_type(value) {
        return date;
    }
    match value {
        Value::Sequence(_) => "[]interface {}",
        Value::Mapping(m) if m.keys().all(Value::is_string) => "map[string]interface {}",
        Value::Mapping(_) => "map[interface {}]interface {}",
        _ => kind(value),
    }
}

/// `%v` of the same. A map is printed in the order of its keys, and keys of
/// different types in that of the types' addresses: strings come first in the
/// released binary.
fn go_value(value: &Value) -> String {
    let number = as_number(value);
    match number.as_ref().unwrap_or(value) {
        Value::Null => "<nil>".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => go_number(n),
        Value::String(s) => s.clone(),
        Value::Sequence(seq) => {
            format!("[{}]", seq.iter().map(go_value).collect::<Vec<_>>().join(" "))
        }
        Value::Mapping(map) => {
            let mut entries: Vec<_> =
                map.iter().map(|(k, v)| (!k.is_string(), go_value(k), go_value(v))).collect();
            entries.sort();
            let entries: Vec<_> = entries.iter().map(|(_, k, v)| format!("{k}:{v}")).collect();
            format!("map[{}]", entries.join(" "))
        }
        Value::Tagged(t) => go_value(&t.value),
    }
}

/// `%v` of a number.
pub(crate) fn go_number(n: &serde_yaml::Number) -> String {
    match n.as_f64() {
        Some(f) if n.is_f64() => go_float(f),
        _ => n.to_string(),
    }
}

/// `%v` of a `float64`: the shortest digits, with an exponent from 1e21 up and
/// below 1e-4.
pub(crate) fn go_float(f: f64) -> String {
    if f.is_nan() {
        return "NaN".to_string();
    }
    if f.is_infinite() {
        return if f > 0.0 { "+Inf" } else { "-Inf" }.to_string();
    }
    let scientific = format!("{f:e}");
    let (digits, exp) = scientific.split_once('e').expect("LowerExp writes an exponent");
    let exp: i32 = exp.parse().expect("LowerExp writes an exponent");
    if (-4..21).contains(&exp) {
        return f.to_string();
    }
    format!("{digits}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The error lines, without the heading.
    fn errors(yaml: &str) -> Vec<String> {
        match check(&serde_yaml::from_str(yaml).expect("yaml")) {
            Ok(()) => Vec::new(),
            Err(e) => e.lines().skip(2).map(|l| l.trim_start_matches("* ").to_string()).collect(),
        }
    }

    // The table is a run of golangci-lint 2.16.0's reflection; if a key loses its
    // children to an indentation slip, everything under it goes unchecked.
    #[test]
    fn the_table_nests() {
        let Type::Struct(top) = config_type() else { panic!("not a struct") };
        let names: Vec<_> = top.iter().map(|(n, _)| *n).collect();
        assert_eq!(
            names,
            [
                "version", "run", "output", "linters", "issues", "severity", "formatters",
                "InternalCmdTest", "InternalTest"
            ]
        );
        fn count(ty: &Type) -> usize {
            match ty {
                Type::Struct(fields) => fields.iter().map(|(_, t)| 1 + count(t)).sum(),
                Type::List(t) | Type::Map(t) => count(t),
                _ => 0,
            }
        }
        assert_eq!(count(config_type()), TABLE.lines().count() - 1);
    }

    /// `compat/config-types/run.sh` has to be run again when the pin moves.
    #[test]
    fn the_table_is_of_the_pinned_golangci_lint() {
        let pins = include_str!("../../../compat/pins.json");
        let pins: serde_json::Value = serde_json::from_str(pins).expect("pins.json");
        let pinned = pins["golangci_lint"].as_str().expect("a version");
        assert_eq!(TABLE.lines().next(), Some(format!("# golangci-lint v{pinned}").as_str()));
    }

    // Every line was printed by golangci-lint 2.16.0.
    #[test]
    fn what_does_not_convert_is_reported_in_upstreams_words() {
        for (yaml, want) in [
            ("run: 5", "'run' expected a map, got 'int'"),
            ("run: 1.5", "'run' expected a map, got 'float64'"),
            ("run: 18446744073709551615", "'run' expected a map, got 'uint64'"),
            ("run: 0644", "'run' expected a map, got 'int'"),
            ("run: []", "'run' expected a map, got 'slice'"),
            (
                "run: {concurrency: {a: {b: [1, ~, x]}}}",
                "'run.concurrency' expected type 'int', got unconvertible type \
                 'map[string]interface {}', value: 'map[a:map[b:[1 <nil> x]]]'",
            ),
            (
                "run: {go: [1e30, 0.00001, 1_0]}",
                "'run.go' expected type 'string', got unconvertible type '[]interface {}', \
                 value: '[1e+30 1e-05 10]'",
            ),
            (
                "run: {timeout: []}",
                "'run.timeout' expected type 'time.Duration', got unconvertible type \
                 '[]interface {}', value: '[]'",
            ),
            ("run: {timeout: abc}", "error decoding 'run.timeout': time: invalid duration"),
            ("run: {timeout: 1h 30m}", "error decoding 'run.timeout': time: unknown unit"),
            (
                "run: {concurrency: \"99999999999999999999\"}",
                "cannot parse 'run.concurrency' as int: strconv.ParseInt: parsing \
                 \"99999999999999999999\": value out of range",
            ),
            (
                "run: {tests: \"1.5\"}",
                "cannot parse 'run.tests' as bool: strconv.ParseBool: parsing \"1.5\": invalid syntax",
            ),
            (
                "linters: {settings: {cyclop: {package-average: abc}}}",
                "cannot parse 'linters.settings.cyclop.package-average' as float: \
                 strconv.ParseFloat: parsing \"abc\": invalid syntax",
            ),
            (
                "linters: {settings: {embeddedstructfieldcheck: {empty-line: [1]}}}",
                "'linters.settings.embeddedstructfieldcheck.empty-line' expected type 'bool', got \
                 unconvertible type '[]interface {}', value: '[1]'",
            ),
            // A list where a map belongs is merged, up to the first bad one.
            (
                "linters: {settings: {depguard: {rules: [{a: {}}, 5, x]}}}",
                "'linters.settings.depguard.rules[1]' expected a map, got 'int'",
            ),
            (
                "version: [2]",
                "'version' expected type 'string', got unconvertible type '[]interface {}', value: '[2]'",
            ),
            // One value where a list belongs is its first element.
            ("severity: {rules: x}", "'severity.rules[0]' expected a map, got 'string'"),
            // Inside a list the keys are as written, and match in any case.
            (
                "severity: {rules: [{SEVERITY: []}]}",
                "'severity.rules[0].severity' expected type 'string', got unconvertible type \
                 '[]interface {}', value: '[]'",
            ),
            (
                "linters: {settings: {errcheck: {exclude-functions: [{a: 1, 2: x}]}}}",
                "'linters.settings.errcheck.exclude-functions[0]' expected type 'string', got \
                 unconvertible type 'map[interface {}]interface {}', value: 'map[a:1 2:x]'",
            ),
        ] {
            assert_eq!(errors(yaml), [want], "{yaml}");
        }
    }

    #[test]
    fn what_converts_is_let_through() {
        for yaml in [
            "run: {concurrency: \"0x7\", tests: 2, go: 1.26, timeout: 0, build-tags: 5}",
            "run: {concurrency: 1_000.5, tests: 0644, timeout: 1_0}",
            "run: {concurrency: ~, tests: \"\", go: true, build-tags: {}}",
            "run: ~\nunknown: [1]\nlinters: {settings: {unknown: 5, errcheck: ~}}",
            // `any`.
            "linters: {settings: {gosec: {config: {G101: [5]}}, custom: {x: {settings: 5}}}}",
            "linters: {settings: {revive: {rules: {name: a, arguments: x}}}}",
            // `any` below one more map.
            "linters: {settings: {gocritic: {settings: {hugeParam: {sizeThreshold: abc}}}}}",
        ] {
            assert_eq!(errors(yaml), [""; 0], "{yaml}");
        }
        assert_eq!(
            errors("linters: {settings: {gocritic: {settings: {hugeParam: 5}}}}"),
            ["'linters.settings.gocritic.settings[hugeParam]' expected a map, got 'int'"]
        );
    }
}
