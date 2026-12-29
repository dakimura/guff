//! The formats a config file can be written in.
//!
//! golangci-lint leaves this to viper, which goes by the extension. Everything
//! after the parser works on a [`Value`], whatever the file was, so this is
//! also where a value gets the Go type its decoder would have given it:
//! encoding/json makes every number a `float64`, and go-toml has an `int64`
//! where yaml.v3 has an `int`, and types of its own for dates.

use std::path::Path;

use serde_yaml::value::{Tag, TaggedValue};
use serde_yaml::Value;

use crate::config::{ConfigError, ConfigV2};
use crate::weak;

/// The rest of viper's `SupportedExts`, which guff finds but cannot read.
// DEFERRED: these. All but HCL have only strings for values.
const UNREAD: &[&str] =
    &["properties", "props", "prop", "hcl", "tfvars", "dotenv", "env", "ini"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfigFormat {
    Yaml,
    Json,
    Toml,
}

impl ConfigFormat {
    /// `BaseLoader.setConfigFile` and `Viper.ReadInConfig`: no extension is
    /// YAML, and the case of one counts. `.golangci` is all extension.
    pub(crate) fn of(path: &Path) -> Result<Self, ConfigError> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let Some((_, ext)) = name.rsplit_once('.') else {
            return Ok(Self::Yaml);
        };
        match ext {
            "yaml" | "yml" => Ok(Self::Yaml),
            "json" => Ok(Self::Json),
            "toml" => Ok(Self::Toml),
            _ if UNREAD.contains(&ext) => Err(ConfigError::Validation(format!(
                "guff does not read .{ext} files, write {} in YAML, TOML or JSON",
                path.display()
            ))),
            _ => Err(ConfigError::Validation(format!(
                "can't read viper config: Unsupported Config Type {}",
                guff_gostd::strconv::quote(ext)
            ))),
        }
    }

    pub(crate) fn parse(self, contents: &str) -> Result<Value, ConfigError> {
        let error = |e: String| {
            ConfigError::Validation(format!("can't read viper config: While parsing config: {e}"))
        };
        match self {
            Self::Yaml => {
                let mut value = serde_yaml::from_str(contents)?;
                weak::resolve_merges(&mut value)?;
                Ok(value)
            }
            // DEFERRED: encoding/json also takes half a surrogate pair, and
            // nests up to 10,000 deep where serde_json stops at 128.
            // Through serde_json's own value: the last of two equal keys wins,
            // where serde_yaml's refuses them.
            Self::Json => {
                let value: serde_json::Value =
                    serde_json::from_str(contents).map_err(|e| error(format!("json: {e}")))?;
                Ok(serde_yaml::to_value(value)?)
            }
            Self::Toml => {
                let table: toml::Table =
                    toml::from_str(contents).map_err(|e| error(format!("toml: {e}")))?;
                Ok(from_toml(toml::Value::Table(table)))
            }
        }
    }

    /// Give the numbers of a v2 config, already through
    /// [`crate::settings::viper_settings`], the type Go has for them.
    pub(crate) fn retype_numbers(self, config: &mut Value) {
        match self {
            Self::Yaml => {}
            Self::Json => to_floats(config),
            // Only gosec tells an `int64` from an `int`: it takes the former
            // for a file mode and ignores the latter. The mode as a string
            // means the same to it.
            Self::Toml => {
                let gosec = ["linters", "settings", "gosec", "config"]
                    .iter()
                    .try_fold(config, |v, key| v.get_mut(*key));
                for value in gosec.and_then(Value::as_mapping_mut).into_iter().flat_map(|m| m.values_mut()) {
                    if let Some(n) = value.as_i64() {
                        *value = Value::String(n.to_string());
                    }
                }
            }
        }
    }

    /// `parser.Encode`.
    pub(crate) fn write(self, config: &ConfigV2) -> Result<String, ConfigError> {
        let error = |e: String| ConfigError::Migrate(format!("saving configuration file: {e}"));
        match self {
            Self::Yaml => Ok(serde_yaml::to_string(config)?),
            Self::Json => {
                let mut out =
                    serde_json::to_string_pretty(config).map_err(|e| error(e.to_string()))?;
                out.push('\n');
                Ok(out)
            }
            Self::Toml => {
                let value = to_toml(serde_yaml::to_value(config)?).map_err(error)?;
                toml::to_string_pretty(&value).map_err(|e| error(e.to_string()))
            }
        }
    }
}

fn to_floats(value: &mut Value) {
    match value {
        Value::Number(n) => {
            if let Some(f) = n.as_f64() {
                *n = f.into();
            }
        }
        Value::Sequence(seq) => seq.iter_mut().for_each(to_floats),
        Value::Mapping(map) => map.values_mut().for_each(to_floats),
        _ => {}
    }
}

fn from_toml(value: toml::Value) -> Value {
    match value {
        toml::Value::String(s) => Value::String(s),
        toml::Value::Integer(i) => i.into(),
        toml::Value::Float(f) => f.into(),
        toml::Value::Boolean(b) => b.into(),
        toml::Value::Array(items) => items.into_iter().map(from_toml).collect(),
        toml::Value::Table(table) => {
            Value::Mapping(table.into_iter().map(|(k, v)| (Value::String(k), from_toml(v))).collect())
        }
        toml::Value::Datetime(d) => {
            let (go_type, text) = go_date(&d);
            Value::Tagged(Box::new(TaggedValue { tag: Tag::new(go_type), value: text.into() }))
        }
    }
}

/// The Go types of a TOML date, the tags [`from_toml`] uses.
const DATES: &[&str] = &["time.Time", "toml.LocalDateTime", "toml.LocalDate", "toml.LocalTime"];

/// The type go-toml decodes a date to, and its `%v`.
fn go_date(d: &toml::value::Datetime) -> (&'static str, String) {
    let date = d.date.map(|d| format!("{:04}-{:02}-{:02}", d.year, d.month, d.day));
    let time = d.time.map(|t| {
        let mut out = format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second.unwrap_or(0));
        let fraction = format!("{:09}", t.nanosecond.unwrap_or(0));
        let fraction = fraction.trim_end_matches('0');
        if !fraction.is_empty() {
            out = format!("{out}.{fraction}");
        }
        out
    });
    let minutes = match d.offset {
        Some(toml::value::Offset::Z) => Some(0),
        Some(toml::value::Offset::Custom { minutes }) => Some(minutes),
        None => None,
    };
    match (date, time, minutes) {
        (Some(date), Some(time), Some(0)) => ("time.Time", format!("{date} {time} +0000 UTC")),
        (Some(date), Some(time), Some(m)) => {
            let sign = if m < 0 { '-' } else { '+' };
            let zone = format!("{sign}{:02}{:02}", m.abs() / 60, m.abs() % 60);
            ("time.Time", format!("{date} {time} {zone} {zone}"))
        }
        (Some(date), Some(time), None) => ("toml.LocalDateTime", format!("{date}T{time}")),
        (Some(date), None, _) => ("toml.LocalDate", date),
        (None, time, _) => ("toml.LocalTime", time.unwrap_or_default()),
    }
}

/// The Go type of `value` if it is a TOML date.
pub(crate) fn date_type(value: &Value) -> Option<&'static str> {
    let Value::Tagged(tagged) = value else { return None };
    DATES.iter().copied().find(|d| tagged.tag == *d)
}

/// Dates are for [`crate::config_types::check`] to refuse. Where one is let
/// through it sets nothing: no struct of the config has a field in common with
/// a date's.
pub(crate) fn drop_dates(value: &mut Value) {
    match value {
        _ if date_type(value).is_some() => *value = Value::Null,
        Value::Sequence(seq) => seq.iter_mut().for_each(drop_dates),
        Value::Mapping(map) => map.values_mut().for_each(drop_dates),
        _ => {}
    }
}

/// TOML has no null: a key without a value goes.
fn to_toml(value: Value) -> Result<toml::Value, String> {
    Ok(match value {
        Value::Null => return Err("TOML has no null".to_string()),
        Value::Bool(b) => b.into(),
        Value::Number(n) => match (n.as_i64(), n.as_f64()) {
            (Some(i), _) => i.into(),
            (None, Some(f)) if n.is_f64() => f.into(),
            _ => return Err(format!("{n} is too large for TOML")),
        },
        Value::String(s) => s.into(),
        Value::Sequence(seq) => {
            toml::Value::Array(seq.into_iter().map(to_toml).collect::<Result<_, _>>()?)
        }
        Value::Mapping(map) => {
            let mut table = toml::Table::new();
            for (key, value) in map {
                if !value.is_null() {
                    let key = weak::from_value(key).map_err(|e| e.to_string())?;
                    table.insert(key, to_toml(value)?);
                }
            }
            table.into()
        }
        Value::Tagged(tagged) => to_toml(tagged.value)?,
    })
}
