//! Decoding a config value the way golangci-lint does.
//!
//! golangci-lint hands its config to viper, whose `mapstructure` decoder runs
//! with `WeaklyTypedInput`: the Go type of the field decides, and a YAML scalar
//! of another type is converted to it. `go: 1.26` is the string `1.26`,
//! `timeout: 0` a duration, `enable: errcheck` a list of one. serde goes by the
//! YAML type and refuses all of those, so [`from_value`] puts a
//! [`Deserializer`](de::Deserializer) with mapstructure's rules in between.
//!
//! The rules are those of mitchellh/mapstructure v1.5.0 (`decodeString`,
//! `decodeInt`, `decodeBool`, …), the version viper v1.12.0 uses, plus
//! golangci-lint's `StringToSliceHookFunc(",")`. A field typed
//! `serde_yaml::Value` is Go's `any` and is left alone.

use guff_gostd::strconv;
use serde::de::{self, DeserializeOwned, IntoDeserializer, Visitor};
use serde_yaml::{Error, Mapping, Number, Value};

/// `mapstructure.Decode` with `WeaklyTypedInput`.
pub(crate) fn from_value<T: DeserializeOwned>(value: Value) -> Result<T, Error> {
    T::deserialize(Weak(value))
}

/// Read one value from a raw settings block; `None` if it is absent or null. One
/// that does not convert is upstream's config error; guff says so and goes on.
pub(crate) fn get<T: DeserializeOwned>(map: &Mapping, key: &str) -> Option<T> {
    let value = map.get(key).filter(|v| !v.is_null())?;
    match from_value(value.clone()) {
        Ok(v) => Some(v),
        Err(e) => {
            eprintln!("guff: ignoring the setting {key} ({e})");
            None
        }
    }
}

/// Resolve `<<` everywhere in `value`, innermost first, as yaml.v3 does while
/// decoding: the map's own keys win, then the earlier entry of a list.
/// (`serde_yaml::Value::apply_merge` loses a `<<` inside a merged map.)
pub(crate) fn resolve_merges(value: &mut Value) -> Result<(), Error> {
    match value {
        Value::Sequence(seq) => seq.iter_mut().try_for_each(resolve_merges),
        Value::Mapping(map) => {
            map.values_mut().try_for_each(resolve_merges)?;
            let Some(merge) = map.remove("<<") else { return Ok(()) };
            let sources = match merge {
                Value::Sequence(seq) => seq,
                one => vec![one],
            };
            for source in sources {
                let Value::Mapping(source) = source else {
                    return Err(de::Error::custom(
                        "map merge requires map or sequence of maps as the value",
                    ));
                };
                for (k, v) in source {
                    map.entry(k).or_insert(v);
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// A list whose elements are `any` (`[]any`): a value that is not a list
/// becomes the only element. A string is not split, as it is for `[]string`.
pub(crate) fn any_list<'de, D: de::Deserializer<'de>>(d: D) -> Result<Vec<Value>, D::Error> {
    use serde::Deserialize as _;
    Ok(lift(Value::deserialize(d)?))
}

/// `decodeSlice` for something that is not a list.
fn lift(value: Value) -> Vec<Value> {
    match value {
        Value::Sequence(seq) => seq,
        Value::Null => Vec::new(),
        Value::Mapping(m) if m.is_empty() => Vec::new(),
        other => vec![other],
    }
}

/// What yaml.v3 may have read `s` as where serde_yaml saw no number: `0644`,
/// `1_000.5`. Upstream refuses the quoted form of one that does not convert as a
/// string, but guff cannot tell which was written.
pub(crate) fn yaml_v3_number(s: &str) -> Option<Number> {
    if !s.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '.'))
        || !matches!(serde_yaml::from_str(s), Ok(Value::String(_)))
    {
        return None;
    }
    let plain = s.replace('_', "");
    if let Ok(n) = strconv::parse_int(&plain, 0, 64) {
        return Some(n.into());
    }
    if let Ok(n) = strconv::parse_uint(&plain, 0, 64) {
        return Some(n.into());
    }
    // `^[-+]?(\.[0-9]+|[0-9]+(\.[0-9]*)?)([eE][-+]?[0-9]+)?$`
    let decimal =
        plain.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E'));
    strconv::parse_float(&plain).ok().filter(|_| decimal).map(Number::from)
}

/// `convert`, once more with the number [`yaml_v3_number`] finds in a string.
fn or_number<T>(value: &Value, convert: fn(&Value) -> Result<T, Error>) -> Result<T, Error> {
    convert(value).or_else(|e| match value.as_str().and_then(yaml_v3_number) {
        Some(n) => convert(&Value::Number(n)),
        None => Err(e),
    })
}

struct Weak(Value);

fn mismatch(value: &Value, expected: &str) -> Error {
    let got = match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Sequence(_) => "a list",
        Value::Mapping(_) => "a map",
        Value::Tagged(_) => "a tagged value",
    };
    de::Error::custom(format!("expected {expected}, got {got}"))
}

/// `decodeInt`: a float is truncated and a string read by
/// `strconv.ParseInt(s, 0, 64)`.
fn to_i64(value: &Value) -> Result<i64, Error> {
    match value {
        Value::Null => Ok(0),
        Value::Bool(b) => Ok(i64::from(*b)),
        // An unsigned number too big for `int64` wraps, like Go's conversion.
        Value::Number(n) => Ok(n
            .as_i64()
            .or_else(|| n.as_u64().map(|u| u as i64))
            .unwrap_or_else(|| n.as_f64().unwrap_or(0.0) as i64)),
        Value::String(s) if s.is_empty() => Ok(0),
        Value::String(s) => strconv::parse_int(s, 0, 64).map_err(|e| {
            de::Error::custom(format!("cannot parse as int: {}", strconv::num_error("ParseInt", s, e)))
        }),
        other => Err(mismatch(other, "an integer")),
    }
}

/// `decodeFloat`.
fn to_f64(value: &Value) -> Result<f64, Error> {
    match value {
        Value::Null => Ok(0.0),
        Value::Bool(b) => Ok(f64::from(u8::from(*b))),
        Value::Number(n) => Ok(n.as_f64().unwrap_or(0.0)),
        Value::String(s) if s.is_empty() => Ok(0.0),
        Value::String(s) => strconv::parse_float(s).map_err(|e| {
            de::Error::custom(format!("cannot parse as float: {}", strconv::num_error("ParseFloat", s, e)))
        }),
        other => Err(mismatch(other, "a number")),
    }
}

/// `decodeBool`: a string goes through `strconv.ParseBool`.
fn to_bool(value: &Value) -> Result<bool, Error> {
    match value {
        Value::Null => Ok(false),
        Value::Bool(b) => Ok(*b),
        Value::Number(n) => Ok(n.as_f64().is_some_and(|f| f != 0.0)),
        Value::String(s) => match s.as_str() {
            "1" | "t" | "T" | "TRUE" | "true" | "True" => Ok(true),
            "" | "0" | "f" | "F" | "FALSE" | "false" | "False" => Ok(false),
            _ => Err(de::Error::custom(format!(
                "cannot parse as bool: strconv.ParseBool: parsing {}: invalid syntax",
                strconv::quote(s)
            ))),
        },
        other => Err(mismatch(other, "a boolean")),
    }
}

/// `decodeString`: a boolean is `1` or `0`, and a float has the shortest digits
/// without an exponent (`strconv.FormatFloat(f, 'f', -1, 64)`), so `1.20` is
/// `1.2` and `2.0` is `2`.
fn to_string(value: Value) -> Result<String, Error> {
    match value {
        Value::Null => Ok(String::new()),
        Value::Bool(b) => Ok(if b { "1" } else { "0" }.to_string()),
        Value::Number(n) => Ok(match (n.as_i64(), n.as_u64(), n.as_f64()) {
            (Some(i), ..) => i.to_string(),
            (_, Some(u), _) => u.to_string(),
            (.., Some(f)) if f.is_nan() => "NaN".to_string(),
            (.., Some(f)) if f.is_infinite() => if f > 0.0 { "+Inf" } else { "-Inf" }.to_string(),
            // Rust's `Display` for `f64` is the shortest one without an exponent.
            (.., Some(f)) => f.to_string(),
            _ => n.to_string(),
        }),
        Value::String(s) => Ok(s),
        other => Err(mismatch(&other, "a string")),
    }
}

macro_rules! ints {
    ($($method:ident $ty:ty => $visit:ident,)*) => {$(
        /// Go's field is an `int`; what does not fit guff's is the nearest
        /// value that does, except that a negative count stays an error.
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            let n = or_number(&self.0, to_i64)?;
            match <$ty>::try_from(n) {
                Ok(n) => visitor.$visit(n),
                Err(_) if n < 0 && <$ty>::MIN == 0 => visitor.visit_i64(n),
                Err(_) if n < 0 => visitor.$visit(<$ty>::MIN),
                Err(_) => visitor.$visit(<$ty>::MAX),
            }
        }
    )*};
}

impl<'de> de::Deserializer<'de> for Weak {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.0.deserialize_any(visitor)
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_bool(or_number(&self.0, to_bool)?)
    }

    ints! {
        deserialize_i8 i8 => visit_i8,
        deserialize_i16 i16 => visit_i16,
        deserialize_i32 i32 => visit_i32,
        deserialize_i64 i64 => visit_i64,
        deserialize_u8 u8 => visit_u8,
        deserialize_u16 u16 => visit_u16,
        deserialize_u32 u32 => visit_u32,
        deserialize_u64 u64 => visit_u64,
    }

    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_f64(visitor)
    }

    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_f64(or_number(&self.0, to_f64)?)
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_string(visitor)
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_string(to_string(self.0)?)
    }

    /// Null leaves the field alone.
    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.0 {
            Value::Null => visitor.visit_none(),
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    /// A string is split at `,`, and `""` is the empty list. That is for
    /// `[]string`; a list of anything else needs [`any_list`] or its like if
    /// one string can be an element.
    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let seq = match self.0 {
            Value::String(s) if s.is_empty() => Vec::new(),
            Value::String(s) => s.split(',').map(|s| Value::String(s.to_string())).collect(),
            other => lift(other),
        };
        visitor.visit_seq(de::value::SeqDeserializer::new(seq.into_iter().map(Weak)))
    }

    /// `decodeMap`: a list of maps is merged into one.
    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let map = match self.0 {
            Value::Mapping(m) => m,
            Value::Null => Mapping::new(),
            Value::Sequence(seq) => {
                let mut out = Mapping::new();
                for item in seq {
                    match item {
                        Value::Mapping(m) => out.extend(m),
                        Value::Null => {}
                        other => return Err(mismatch(&other, "a map")),
                    }
                }
                out
            }
            other => return Err(mismatch(&other, "a map")),
        };
        let entries = map.into_iter().map(|(k, v)| (Weak(k), Weak(v)));
        visitor.visit_map(de::value::MapDeserializer::new(entries))
    }

    /// `decodeStruct`: only a map will do. A null value leaves its field at the
    /// default, as if the key were not there. A key matches its field whatever
    /// the case (`strings.EqualFold`), an exact match first; viper has already
    /// lower-cased the keys except those inside a list. A key that is not a
    /// string matches nothing.
    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        let map = match self.0 {
            Value::Mapping(m) => m,
            Value::Null => Mapping::new(),
            other => return Err(mismatch(&other, "a map")),
        };
        let mut out = Mapping::new();
        let mut folded = Vec::new();
        for (key, value) in map {
            match key.as_str() {
                _ if value.is_null() => {}
                Some(k) if !fields.contains(&k) => folded.push((k.to_lowercase(), value)),
                Some(_) => {
                    out.insert(key, value);
                }
                None => {}
            }
        }
        for (key, value) in folded {
            if let Some(field) = fields.iter().find(|f| f.to_lowercase() == key) {
                out.entry(Value::from(*field)).or_insert(value);
            }
        }
        Weak(Value::Mapping(out)).deserialize_map(visitor)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.0.deserialize_enum(name, variants, visitor)
    }

    serde::forward_to_deserialize_any! {
        i128 u128 char bytes byte_buf unit unit_struct tuple tuple_struct identifier
    }
}

impl IntoDeserializer<'_, Error> for Weak {
    type Deserializer = Self;

    fn into_deserializer(self) -> Self {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::collections::BTreeMap;

    fn weak<T: DeserializeOwned>(yaml: &str) -> Result<T, String> {
        let value: Value = serde_yaml::from_str(yaml).expect("yaml");
        from_value(value).map_err(|e| e.to_string())
    }

    fn ok<T: DeserializeOwned>(yaml: &str) -> T {
        weak(yaml).unwrap_or_else(|e| panic!("{yaml}: {e}"))
    }

    // Every row was run through golangci-lint 2.16.0 or follows from the
    // `decode*` function it names.
    #[test]
    fn scalars_convert_to_the_type_of_the_field() {
        for (yaml, want) in [
            ("1.26", "1.26"),
            ("1.20", "1.2"),
            ("2.0", "2"),
            ("1e21", "1000000000000000000000"),
            ("7", "7"),
            ("-7", "-7"),
            ("18446744073709551615", "18446744073709551615"),
            ("true", "1"),
            ("false", "0"),
            ("~", ""),
            ("x", "x"),
        ] {
            assert_eq!(ok::<String>(yaml), want, "{yaml}");
        }
        for (yaml, want) in [
            ("\"4\"", 4),
            ("\"0x7\"", 7),
            ("\"010\"", 8),
            ("\"1_000\"", 1000),
            ("\"\"", 0),
            ("2.9", 2),
            ("-2.9", -2),
            ("1_000.5", 1000),
            ("true", 1),
            ("3000000000", i32::MAX),
            ("-3000000000", i32::MIN),
        ] {
            assert_eq!(ok::<i32>(yaml), want, "{yaml}");
        }
        for (yaml, want) in [
            ("0", false),
            ("2", true),
            ("0.0", false),
            ("0.5", true),
            ("\"\"", false),
            ("\"T\"", true),
            ("\"False\"", false),
            ("0644", true),
        ] {
            assert_eq!(ok::<bool>(yaml), want, "{yaml}");
        }
        assert_eq!(ok::<f64>("\"0.5\""), 0.5);
        assert_eq!(ok::<f64>("3"), 3.0);
        assert_eq!(ok::<f64>("1_0.5"), 10.5);
        assert_eq!(ok::<usize>("\"3\""), 3);
    }

    #[test]
    fn what_mapstructure_rejects_is_an_error() {
        // `yes` and `no` are strings to yaml.v3, and `ParseBool` knows neither.
        for yaml in ["no", "maybe", "\" true\"", "[true]", "{a: 1}"] {
            assert!(weak::<bool>(yaml).is_err(), "{yaml}");
        }
        for yaml in ["x", "\"1.5\"", "\" 1\"", "[1]"] {
            assert!(weak::<i32>(yaml).is_err(), "{yaml}");
        }
        assert!(weak::<String>("[a]").is_err());
        assert!(weak::<String>("{a: b}").is_err());
        assert!(weak::<usize>("-1").is_err());
        assert!(weak::<Vec<String>>("[[a]]").is_err());
        assert!(weak::<BTreeMap<String, String>>("a").is_err());
    }

    #[test]
    fn one_value_is_a_list_and_a_string_is_split() {
        let list = |yaml: &str| ok::<Vec<String>>(yaml);
        assert_eq!(list("a"), ["a"]);
        assert_eq!(list("\"a, b\""), ["a", " b"]);
        assert_eq!(list("[\"a,b\", 1, true, ~]"), ["a,b", "1", "1", ""]);
        assert_eq!(list("7"), ["7"]);
        assert!(list("\"\"").is_empty());
        assert!(list("{}").is_empty());
        assert!(list("~").is_empty());
    }

    #[test]
    fn merges_nest() {
        let mut v: Value = serde_yaml::from_str(
            "x: &x {a: 1, b: 1}\ny: &y {<<: *x, b: 2, c: 2}\nz: &z {c: 3, d: 3}\n\
             m: {<<: [*y, *z], a: 9}\nl: [{<<: *y}]\n",
        )
        .unwrap();
        resolve_merges(&mut v).unwrap();
        let get = |v: &Value| ok::<BTreeMap<String, i32>>(&serde_yaml::to_string(v).unwrap());
        let map = |kv: &[(&str, i32)]| -> BTreeMap<String, i32> {
            kv.iter().map(|(k, v)| (k.to_string(), *v)).collect()
        };
        assert_eq!(get(&v["m"]), map(&[("a", 9), ("b", 2), ("c", 2), ("d", 3)]));
        assert_eq!(get(&v["l"][0]), map(&[("a", 1), ("b", 2), ("c", 2)]));
        assert!(resolve_merges(&mut serde_yaml::from_str("{<<: 5}").unwrap()).is_err());
    }

    #[test]
    fn structs_take_maps_and_skip_nulls() {
        #[derive(Deserialize, Debug, PartialEq)]
        struct S {
            #[serde(default)]
            name: String,
            #[serde(default = "seven")]
            n: i32,
            #[serde(default)]
            on: Option<bool>,
            #[serde(default, deserialize_with = "any_list")]
            any: Vec<Value>,
        }
        fn seven() -> i32 {
            7
        }
        let s: S = ok("{name: 5, n: ~, on: \"true\", any: \"a,b\", unknown: [1]}");
        assert_eq!((s.name.as_str(), s.n, s.on), ("5", 7, Some(true)));
        assert_eq!(s.any, [Value::from("a,b")]);
        // One map where a list of them belongs.
        assert_eq!(ok::<Vec<S>>("{name: a}").len(), 1);
        for yaml in ["[]", "[a]", "a", "5"] {
            assert!(weak::<S>(yaml).is_err(), "{yaml}");
        }
        let s: S = ok("{Name: a, N: 1, n: 2, ON: 1}");
        assert_eq!((s.name.as_str(), s.n, s.on), ("a", 2, Some(true)));
        // serde would take these for the index of a field and for a bad name.
        let s: S = ok("{0: a, true: b, n: 3}");
        assert_eq!((s.name.as_str(), s.n), ("", 3));
        let merged: BTreeMap<String, i32> = ok("[{a: 1}, {b: \"2\"}, {a: 3}]");
        assert_eq!(merged, BTreeMap::from([("a".into(), 3), ("b".into(), 2)]));
    }
}
