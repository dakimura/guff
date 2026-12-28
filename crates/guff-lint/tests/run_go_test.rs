//! `run.go`, configured or detected from the go.mod, against the Go
//! golangci-lint is built with (`goutil.CheckGoVersion`).
//!
//! Every expectation is what golangci-lint 2.16.0 does with the same tree and
//! `GOTOOLCHAIN=local`. The configured forms are in `compat/reject` too; its
//! cases share one go.mod, so the detected ones are only here.

use std::fs;
use std::process::{Command, Stdio};

const LINTERS: &[&str] = &["linters"];
const COMMANDS: &[&[&str]] = &[
    &["run"],
    LINTERS,
    &["formatters"],
    &["fmt", "--diff"],
    &["config"],
    &["config", "path"],
    &["linters", "--no-config"],
];

fn guff(go_mod: Option<&str>, config: &str, args: &[&str], env: &[(&str, &str)]) -> (i32, String) {
    let dir = tempfile::tempdir().unwrap();
    let m = dir.path().join("m");
    fs::create_dir(&m).unwrap();
    if let Some(text) = go_mod {
        fs::write(m.join("go.mod"), text).unwrap();
    }
    fs::write(m.join("a.go"), "package m\n").unwrap();
    fs::write(m.join(".golangci.yml"), format!("version: \"2\"\n{config}")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_guff"))
        .args(args)
        .current_dir(&m)
        .env("GUFF_CACHE", dir.path().join("cache"))
        .env("GOTOOLCHAIN", "local")
        .env_remove("PWD")
        .env_remove("GOFLAGS")
        .env_remove("GOWORK")
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .output()
        .expect("spawn guff");
    (out.status.code().unwrap(), String::from_utf8(out.stderr).unwrap())
}

#[track_caller]
fn refused_as_too_new(version: &str, (code, stderr): (i32, String)) {
    let targeted = format!("is lower than the targeted Go version ({version})");
    assert_eq!(code, 3, "{stderr}");
    assert!(stderr.contains("can't load config: the Go language version (go1."), "{stderr}");
    assert!(stderr.contains(&targeted), "{stderr}");
}

#[test]
fn every_command_refuses_a_module_newer_than_the_build() {
    for args in COMMANDS {
        refused_as_too_new("1.999", guff(Some("module m\n\ngo 1.999\n"), "", args, &[]));
    }
}

#[test]
fn every_command_refuses_a_malformed_run_go() {
    for args in COMMANDS.iter().filter(|args| !args.contains(&"--no-config")) {
        for formatter in ["", "formatters:\n  enable: [gofumpt]\n"] {
            let config = format!("run:\n  go: abc\n{formatter}");
            let (code, stderr) = guff(Some("module m\n\ngo 1.21\n"), &config, args, &[]);
            assert_eq!(code, 3, "{args:?}: {stderr}");
            assert!(stderr.contains("can't load config: malformed version: abc"), "{stderr}");
        }
    }
}

#[test]
fn the_detected_version_is_the_one_checked() {
    let check = |go_mod: &str, config: &str| guff(Some(go_mod), config, LINTERS, &[]);
    refused_as_too_new("1.999.0", check("module m\ngo 1.21\ntoolchain go1.999.0\n", ""));
    refused_as_too_new("1.999", check("module m\ngo 1.21\ntoolchain go1.999rc1\n", ""));
    refused_as_too_new("1.999rc1", check("module m\ngo 1.999rc1\n", ""));
    // Ahead of what `Config.Validate` and the base path refuse.
    for config in [
        "run:\n  relative-path-mode: nosuch\n",
        "linters:\n  exclusions:\n    presets: [nosuch]\n",
        "linters:\n  enable: [nosuch]\n",
    ] {
        refused_as_too_new("1.999", check("module m\ngo 1.999\n", config));
    }
    for (go_mod, config) in [
        // `run.go` replaces the go.mod's version.
        ("module m\ngo 1.999\n", "run:\n  go: \"1.21\"\n"),
        // `toolchain` wins over `go`.
        ("module m\ngo 1.999\ntoolchain go1.21.0\n", ""),
        ("module m\ngo 1.21\nrequire (\n\tgo v1.999.0\n)\n", ""),
    ] {
        let (code, stderr) = check(go_mod, config);
        assert_eq!(code, 0, "{go_mod:?} {config:?}: {stderr}");
    }
    // `modfile.Parse` fails, so it is the version of the `go` installed here.
    for go_mod in ["module m\ngo 1.999\nfoo bar\n", "module m\ngo 1.21\ngo 1.999\n"] {
        let (_, stderr) = check(go_mod, "");
        assert!(!stderr.contains("1.999"), "{go_mod:?}: {stderr}");
    }
}

/// `GOFLAGS` makes guff ask `go env` for the go.mod.
#[test]
fn a_version_found_through_go_env_is_checked() {
    let env = [("GOFLAGS", "-mod=mod")];
    let go_mod = Some("module m\ngo 1.999\n");
    refused_as_too_new("1.999", guff(go_mod, "", LINTERS, &env));
    let config = "linters:\n  exclusions:\n    presets: [nosuch]\n";
    refused_as_too_new("1.999", guff(go_mod, config, LINTERS, &env));
}

/// Without a `go` to ask, the version is upstream's default, `1.22`.
#[test]
#[cfg(unix)]
fn a_newer_module_passes_without_go() {
    let env = [("PATH", "/nonexistent")];
    let (code, stderr) = guff(Some("module m\ngo 1.999\n"), "", LINTERS, &env);
    assert_eq!(code, 0, "{stderr}");
}
