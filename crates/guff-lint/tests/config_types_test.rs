//! A config value of the wrong type stops every command, as it does in
//! golangci-lint. The wording is tested in `config_types.rs` and, against the
//! real golangci-lint, by `compat/reject`; here is what depends on the command
//! and its flags. Every expectation is what golangci-lint 2.16.0 does.

use std::fs;
use std::process::{Command, Stdio};

fn guff(config: &str, args: &[&str]) -> (i32, String) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("go.mod"), "module m\n\ngo 1.24\n").unwrap();
    fs::write(dir.path().join("a.go"), "package m\n").unwrap();
    fs::write(dir.path().join(".golangci.yml"), format!("version: \"2\"\n{config}")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_guff"))
        .args(args)
        .current_dir(dir.path())
        .env("GUFF_CACHE", dir.path().join("cache"))
        .env_remove("PWD")
        .stdin(Stdio::null())
        .output()
        .expect("spawn guff");
    (out.status.code().unwrap(), String::from_utf8(out.stderr).unwrap())
}

/// The value under a key with a flag is taken as a whole, dotted keys and all.
#[test]
fn a_map_under_a_key_with_a_flag_is_one_value() {
    let (code, stderr) = guff("issues: {max-same-issues: {a.b: 5}}\n", &["run"]);
    assert_eq!(code, 3, "{stderr}");
    let want = "1 error(s) decoding:\n\n* 'issues.max-same-issues' expected type 'int', got \
                unconvertible type 'map[string]interface {}', value: 'map[a.b:5]'\n";
    assert!(stderr.contains(want), "{stderr}");
}

#[test]
fn a_version_that_is_no_scalar_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.yml");
    fs::write(&path, "version: [2]\n").unwrap();
    let err = guff_lint::load_config(&path).unwrap_err().to_string();
    assert!(err.contains("* 'version' expected type 'string'"), "{err}");
}

/// `migrate` does not decode a v2 file before saying that it is one.
#[test]
fn migrate_turns_a_v2_file_away_for_its_version() {
    let (code, stderr) = guff("linters: {settings: {lll: {line-length: abc}}}\n", &["migrate"]);
    assert_eq!(code, 3, "{stderr}");
    assert!(stderr.contains("already v2"), "{stderr}");
}

const COMMANDS: &[&[&str]] =
    &[&["run"], &["linters"], &["formatters"], &["fmt", "--diff"], &["config", "path"]];

#[test]
fn every_command_refuses_a_setting_of_a_linter_that_is_off() {
    let config = "linters: {default: none, settings: {lll: {line-length: abc}, dupl: {threshold: x}}}\n";
    for args in COMMANDS {
        let (code, stderr) = guff(config, args);
        assert_eq!(code, 3, "{args:?}: {stderr}");
        assert!(
            stderr.contains(
                "can't load config: can't unmarshal config by viper (flags, file): 2 error(s) decoding:\n\n\
                 * cannot parse 'linters.settings.dupl.threshold' as int: strconv.ParseInt: parsing \"x\": invalid syntax\n\
                 * cannot parse 'linters.settings.lll.line-length' as int: strconv.ParseInt: parsing \"abc\": invalid syntax\n"
            ),
            "{args:?}: {stderr}"
        );
    }
}

#[test]
fn a_given_flag_replaces_the_value() {
    for (config, args) in [
        ("run: {tests: perhaps}\n", &["run", "--tests=false"][..]),
        ("run: {timeout: abc}\n", &["run", "--timeout=5m"]),
        ("output: {formats: {text: {path: [1]}}}\n", &["run", "--output.text.path=stdout"]),
        ("linters: {default: [a]}\n", &["linters", "--default=none"]),
        ("formatters: {enable: [[a]]}\n", &["formatters", "-E", "gofmt"]),
        ("formatters: {enable: [[a]]}\n", &["fmt", "--diff", "-E", "gofmt"]),
    ] {
        let (code, stderr) = guff(config, args);
        assert_eq!(code, 0, "{args:?}: {stderr}");
        let (code, stderr) = guff(config, &args[..1]);
        assert_eq!(code, 3, "{args:?}: {stderr}");
    }
}

/// viper looks a key with a flag up whether or not the file has a value there.
#[test]
fn an_empty_map_is_an_error_only_where_the_command_has_a_flag() {
    for (config, refused) in [
        ("run: {concurrency: {}}\n", &["run"][..]),
        ("output: {formats: {tab: {colors: {}}}}\n", &["run"]),
        ("linters: {default: {}}\n", &["run", "linters"]),
        ("run: {build-tags: {}, go: {}}\n", &[]),
        ("formatters: {enable: {}}\n", &[]),
    ] {
        for args in COMMANDS {
            let (code, stderr) = guff(config, args);
            let want = if refused.contains(&args[0]) { 3 } else { 0 };
            assert_eq!(code, want, "{config} {args:?}: {stderr}");
        }
    }
}
