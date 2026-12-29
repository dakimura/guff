//! Configs in JSON and TOML: which file is read, and as what. What the values
//! become is compared with golangci-lint by the `config-format-*` cases of
//! `compat/golden` and `config-type-{json,toml}` of `compat/reject`. Every
//! expectation is what golangci-lint 2.16.0 does unless it says otherwise.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use guff_lint::{discover_config, load_config, migrate_config_file, ConfigFile};

fn yaml(linter: &str) -> String {
    format!("version: \"2\"\nlinters: {{default: none, enable: [{linter}]}}\n")
}

fn toml(linter: &str) -> String {
    format!("version = \"2\"\n[linters]\ndefault = \"none\"\nenable = [\"{linter}\"]\n")
}

fn json(linter: &str) -> String {
    format!(r#"{{"version": "2", "linters": {{"default": "none", "enable": ["{linter}"]}}}}"#)
}

fn enabled(path: &Path) -> Vec<String> {
    load_config(path).unwrap().linter_selection().enable
}

fn error(name: &str, contents: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    fs::write(&path, contents).unwrap();
    load_config(&path).expect_err(name).to_string()
}

#[test]
fn the_first_format_in_a_directory_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, contents: String| fs::write(dir.path().join(name), contents).unwrap();
    let files = [
        (".golangci.yml", yaml("lll")),
        (".golangci.yaml", yaml("dupl")),
        (".golangci.toml", toml("errcheck")),
        (".golangci.json", json("unused")),
    ];
    for (name, contents) in files {
        let linter = ["lll", "dupl", "errcheck", "unused"].into_iter().find(|l| contents.contains(l));
        write(name, contents);
        let found = discover_config(dir.path()).unwrap();
        assert!(found.ends_with(name), "{name}: {found:?}");
        assert_eq!(enabled(&found), [linter.unwrap()], "{name}");
    }
}

#[test]
fn a_directory_is_no_config() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join(".golangci.toml")).unwrap();
    fs::write(dir.path().join(".golangci.yml"), yaml("lll")).unwrap();
    assert!(discover_config(dir.path()).unwrap().ends_with(".golangci.yml"));
}

#[test]
fn the_extension_names_the_format() {
    let dir = tempfile::tempdir().unwrap();
    for (name, contents) in
        [("c", yaml("lll")), ("c.bck.yml", yaml("lll")), ("c.toml", toml("lll")), ("c.json", json("lll"))]
    {
        let path = dir.path().join(name);
        fs::write(&path, contents).unwrap();
        assert_eq!(enabled(&path), ["lll"], "{name}");
    }
    for (name, ext) in
        [("c.TOML", "TOML"), ("c.YML", "YML"), ("c.txt", "txt"), ("c.", ""), (".golangci", "golangci")]
    {
        assert_eq!(
            error(name, &yaml("lll")),
            format!("can't load config: can't read viper config: Unsupported Config Type \"{ext}\"")
        );
    }
}

/// golangci-lint reads these. guff must not run as if there were no config.
#[test]
fn a_format_guff_cannot_read_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".golangci.properties");
    fs::write(&path, "version=2\n").unwrap();
    assert_eq!(discover_config(dir.path()), Some(path.clone()));
    let err = load_config(&path).unwrap_err().to_string();
    assert!(err.contains("guff does not read .properties files"), "{err}");
    fs::write(dir.path().join(".golangci.yml"), yaml("lll")).unwrap();
    assert!(discover_config(dir.path()).unwrap().ends_with(".golangci.yml"));
}

/// The parsers have words of their own, but refuse the same files.
#[test]
fn syntax_errors_are_refused() {
    for contents in [
        "", " \n", "[1]", "\"x\"", "5", r#"{"version": "2",}"#, "// x\n{}", "{/* x */}", "{'version': '2'}",
        "{version: 2}", "{} x", "{}\n{}", r#"{"version": "2""#, "\u{feff}{}", r#"{"a": 02}"#, r#"{"a": +2}"#,
        r#"{"a": NaN}"#, r#"{"a": 1e999}"#, r#"{"a": "\x"}"#, "{\"a\": \"\t\"}",
    ] {
        error("c.json", contents);
    }
    for contents in [
        "version: \"2\"", "version =", "version = 2x", "version = \"2\nx = 1", "a = 1\na = 2", "[a]\n[a]",
        "a.b = 1\n[a]\nc = 1", "a = {b = 1}\n[a.c]", "a = 9223372036854775808", "a = \"\\q\"", "# \u{1}",
    ] {
        let err = error("c.toml", contents);
        assert!(err.starts_with("can't load config: can't read viper config: While parsing config: "), "{err}");
    }
}

#[test]
fn the_last_of_two_equal_json_keys_wins() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.json");
    fs::write(&path, r#"{"version": "1", "version": "2", "linters": {"enable": ["lll"], "enable": ["dupl"]}}"#)
        .unwrap();
    assert!(load_config(&path).unwrap().is_v2());
    assert_eq!(enabled(&path), ["dupl"]);
}

/// `<<` is a key like any other outside YAML.
#[test]
fn only_yaml_has_merge_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.json");
    fs::write(&path, r#"{"version": "2", "linters": {"<<": {"default": "none"}, "enable": ["lll"]}}"#).unwrap();
    assert!(load_config(&path).unwrap().linter_selection().resolve_names().contains(&"errcheck".into()));
}

/// Upstream does not start on either: a JSON number is a `float64`, which revive
/// refuses and go-critic panics on. guff takes the integer that was written.
#[test]
fn an_integer_in_json_is_one_to_revive_and_gocritic() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.json");
    fs::write(
        &path,
        r#"{"version": "2", "linters": {"settings": {
            "revive": {"rules": [{"name": "argument-limit", "arguments": [2]}]},
            "gocritic": {"settings": {"hugeParam": {"sizeThreshold": 7}}}}}}"#,
    )
    .unwrap();
    let config = load_config(&path).unwrap();
    let settings = guff_lint::LinterSettings::from_yaml(config.linter_settings_raw());
    let revive = format!("{:?}", settings.revive.to_guff_revive());
    assert!(revive.contains("Integer(2)"), "{revive}");
    assert_eq!(settings.gocritic.to_guff_gocritic().check_settings.huge_param_size_threshold, 7);
}

/// A `float64` prints, and goes through encoding/json, without a `.0`.
#[test]
fn a_whole_number_in_json_is_written_without_a_fraction() {
    #[derive(serde::Deserialize)]
    struct Plugin {
        max: usize,
        ratio: f64,
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.json");
    fs::write(
        &path,
        r#"{"version": "2", "linters": {"settings": {
            "govet": {"settings": {"shadow": {"strict": 1}}},
            "custom": {"x": {"type": "module", "settings": {"max": 3, "ratio": 2}}}}}}"#,
    )
    .unwrap();
    let config = load_config(&path).unwrap();
    let raw = config.linter_settings_raw();
    let settings = guff_lint::LinterSettings::from_yaml(raw);
    assert!(settings.govet.to_guff_shadow().strict);
    let plugin: Plugin = guff_plugin::decode_settings(&raw["custom"]["x"]["settings"]).unwrap();
    assert_eq!((plugin.max, plugin.ratio), (3, 2.0));
}

#[test]
fn migrate_keeps_the_format() {
    let v1_toml = "[linters]\ndisable-all = true\nenable = [\"lll\", \"gofmt\"]\n\
                   [linters-settings.lll]\nline-length = 100\n";
    let v1_json = r#"{"linters": {"disable-all": true, "enable": ["lll", "gofmt"]},
                      "linters-settings": {"lll": {"line-length": 100}}}"#;
    for (name, contents, length) in
        [(".golangci.toml", v1_toml, "line-length = 100\n"), (".golangci.json", v1_json, "\"line-length\": 100\n")]
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        fs::write(&path, contents).unwrap();
        migrate_config_file(&path, false).unwrap();
        let backup = fs::read_to_string(guff_lint::backup_path(&path)).unwrap();
        assert_eq!(backup, contents);
        let written = fs::read_to_string(&path).unwrap();
        assert!(written.contains(length), "{written}");
        let ConfigFile::V2(config) = load_config(&path).unwrap() else { panic!("{written}") };
        assert_eq!(config.linters.enable, ["lll"]);
        assert_eq!(config.formatters.enable, ["gofmt"]);
    }
}

#[test]
fn every_command_reads_toml() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("go.mod"), "module m\n\ngo 1.24\n").unwrap();
    fs::write(dir.path().join("a.go"), "package m\n").unwrap();
    let guff = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_guff"))
            .args(args)
            .current_dir(dir.path())
            .env("GUFF_CACHE", dir.path().join("cache"))
            .env_remove("PWD")
            .stdin(Stdio::null())
            .output()
            .expect("spawn guff");
        (out.status.code().unwrap(), String::from_utf8(out.stderr).unwrap())
    };
    for (config, want) in [(toml("lll"), 0), ("version = 2x\n".to_string(), 3)] {
        fs::write(dir.path().join(".golangci.toml"), config).unwrap();
        for args in [&["run"][..], &["linters"], &["formatters"], &["fmt", "--diff"], &["config", "path"]] {
            let (code, stderr) = guff(args);
            assert_eq!(code, want, "{args:?}: {stderr}");
        }
    }
}
