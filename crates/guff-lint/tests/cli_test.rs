//! R5: `guff version`, `guff linters`, `--timeout`, `-j/--concurrency`.

use std::process::Command;

use guff_lint::{
    guff_version, parse_go_duration, version_banner,
    LinterDefault, LinterSelection, DEFAULT_TIMEOUT, GOLANGCI_LINT_COMPAT,
};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_guff")
}

/// Paths in guff's output use the platform separator; the expectations in
/// this file are written with `/`. Compare slashed on every platform.
fn slash(s: &str) -> String {
    // In logrus-quoted output a path separator is an escaped backslash
    // pair, while a lone backslash starts an escape (\\n, \\\"); in plain
    // output a separator is a lone backslash. Handle both.
    let s = s.replace("\\\\", "/");
    if s.contains("msg=\"") {
        s
    } else {
        s.replace('\\', "/")
    }
}

#[test]
fn version_banner_contains_crate_version() {
    let banner = version_banner();
    assert!(banner.contains(guff_version()));
    assert!(banner.contains(GOLANGCI_LINT_COMPAT));
    assert!(banner.starts_with("guff has version "));
    assert!(banner.contains("golangci-lint compat"));
}

#[test]
fn cli_version_prints_banner() {
    let out = Command::new(bin())
        .args(["version"])
        .output()
        .expect("spawn guff version");
    assert!(out.status.success(), "stderr={}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("guff has version"),
        "unexpected stdout: {stdout}"
    );
    assert!(stdout.contains(guff_version()));
    assert!(stdout.contains(GOLANGCI_LINT_COMPAT));
}

#[test]
fn cli_version_short() {
    let out = Command::new(bin())
        .args(["version", "--short"])
        .output()
        .expect("spawn");
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert_eq!(stdout, guff_version());
}

#[test]
fn cli_linters_lists_enabled_and_disabled() {
    let out = Command::new(bin())
        .args(["linters", "--no-config"])
        .output()
        .expect("spawn guff linters");
    assert!(out.status.success(), "stderr={}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Enabled by your configuration linters:"));
    assert!(stdout.contains("Disabled by your configuration linters:"));
    assert!(stdout.contains("errcheck"));
    assert!(stdout.contains("staticcheck"));
    assert!(stdout.contains("nolintlint"));
}

#[test]
fn cli_linters_respects_preset_none_and_enable() {
    let out = Command::new(bin())
        .args([
            "linters",
            "--no-config",
            "--preset",
            "none",
            "--enable",
            "errcheck",
        ])
        .output()
        .expect("spawn");
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    // Enabled section should mention errcheck before Disabled section.
    let enabled_pos = stdout.find("Enabled by your configuration linters:").unwrap();
    let disabled_pos = stdout.find("Disabled by your configuration linters:").unwrap();
    let enabled_block = &stdout[enabled_pos..disabled_pos];
    let disabled_block = &stdout[disabled_pos..];
    assert!(enabled_block.contains("errcheck"));
    assert!(!enabled_block.contains("staticcheck"));
    assert!(disabled_block.contains("staticcheck"));
}

#[test]
fn there_is_no_timeout_by_default() {
    assert!(parse_go_duration(DEFAULT_TIMEOUT).unwrap().is_zero());
}

/// `run.timeout` and `run.issues-exit-code`: the values a config can hold and
/// the flags that replace them. Exit codes measured with golangci-lint 2.16.0.
#[test]
fn run_section_timeout_and_exit_code() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::write(dir.join("go.mod"), "module x\n\ngo 1.24\n").unwrap();
    std::fs::write(
        dir.join("a.go"),
        "package x\n\nimport \"os\"\n\nfunc F() {\n\tos.Remove(\"a\")\n}\n",
    )
    .unwrap();
    let cases: &[(&str, &[&str], i32)] = &[
        // Zero and less is no timeout, and a number is in nanoseconds.
        ("timeout: 0", &[], 1),
        ("timeout: -1s", &[], 1),
        ("timeout: \"-0\"", &[], 1),
        ("timeout: .5h", &[], 1),
        ("timeout: 1e15", &[], 1),
        ("timeout: ~", &[], 1),
        ("timeout: false", &[], 1),
        ("timeout: 1ns", &[], 4),
        ("timeout: 5", &[], 4),
        ("timeout: true", &[], 4),
        ("timeout: \"5\"", &[], 3),
        ("timeout: \"\"", &[], 3),
        ("timeout: [1m]", &[], 3),
        // The flag replaces the value before anything reads it.
        ("timeout: 1ns", &["--timeout=0"], 1),
        ("timeout: \"5\"", &["--timeout=1h"], 1),
        ("timeout: [1m]", &["--timeout=1h"], 1),
        ("tests: true", &["--timeout=-1s"], 1),
        ("tests: true", &["--timeout=5"], 3),
        ("tests: true", &["--timeout= 5m"], 3),
        ("issues-exit-code: 0", &[], 0),
        ("issues-exit-code: 7", &[], 7),
        ("issues-exit-code: \"0x7\"", &[], 7),
        ("issues-exit-code: 300", &[], 44),
        ("issues-exit-code: ~", &[], 1),
        ("issues-exit-code: 7", &["--issues-exit-code=2"], 2),
        ("issues-exit-code: 7", &["--issues-exit-code=1"], 1),
    ];
    for (run, flags, want) in cases {
        std::fs::write(
            dir.join(".golangci.yml"),
            format!("version: \"2\"\nlinters:\n  default: none\n  enable: [errcheck]\nrun:\n  {run}\n"),
        )
        .unwrap();
        let out = Command::new(bin())
            .args(["run", "--no-cache"])
            .args(*flags)
            .current_dir(dir)
            .output()
            .expect("spawn");
        assert_eq!(
            out.status.code(),
            Some(*want),
            "{run} {flags:?} stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        if *want == 4 {
            assert!(String::from_utf8_lossy(&out.stderr).contains("Timeout exceeded"));
        }
    }
}

#[test]
fn cli_rejects_invalid_timeout() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/testdata/run/unchecked_error");
    let out = Command::new(bin())
        .args([
            "run",
            "--no-config",
            "--enable",
            "errcheck",
            "--timeout",
            "notaduration",
            ".",
        ])
        .current_dir(&dir)
        .output()
        .expect("spawn");
    assert_eq!(out.status.code(), Some(3));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("timeout") || stderr.contains("invalid"),
        "stderr={stderr}"
    );
}

#[test]
fn cli_accepts_timeout_and_concurrency_flags() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/testdata/run/unchecked_error");
    let out = Command::new(bin())
        .args([
            "run",
            "--no-config",
            "--enable",
            "errcheck",
            "--timeout",
            "1m",
            "-j",
            "1",
            "--issues-exit-code",
            "0",
            ".",
        ])
        .current_dir(&dir)
        .output()
        .expect("spawn");
    assert!(
        out.status.success(),
        "status={:?}\nstdout={}\nstderr={}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.stdout.is_empty());
}

#[test]
fn cli_cache_status_and_clean() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cache_dir = tmp.path().join("guff-cache");
    std::fs::create_dir_all(&cache_dir).unwrap();
    std::fs::write(cache_dir.join("README"), b"x").unwrap();

    let status = Command::new(bin())
        .args(["cache", "status"])
        .env("GUFF_CACHE", &cache_dir)
        .output()
        .expect("spawn cache status");
    assert!(
        status.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&status.stderr)
    );
    let stdout = String::from_utf8_lossy(&status.stdout);
    assert!(stdout.contains("Dir:"));
    assert!(stdout.contains(cache_dir.to_str().unwrap()));
    assert!(stdout.contains("Size:"));
    assert!(stdout.contains("GOCACHE:"));

    let clean = Command::new(bin())
        .args(["cache", "clean"])
        .env("GUFF_CACHE", &cache_dir)
        .output()
        .expect("spawn cache clean");
    assert!(
        clean.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&clean.stderr)
    );
    assert!(!cache_dir.exists());
}

/// `guff run` on the errcheck fixture with only `env` as the cache settings.
fn run_with_cache_env(env: &[(&str, &str)], extra: &[&str]) -> std::process::Output {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/testdata/run/unchecked_error");
    let mut cmd = Command::new(bin());
    cmd.args(["run", "--no-config", "--enable", "errcheck", "--issues-exit-code", "0"])
        .args(extra)
        .arg(".")
        .current_dir(&dir)
        .env_remove("GUFF_CACHE")
        .env_remove("GOLANGCI_LINT_CACHE");
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().expect("spawn")
}

/// `internal/go/cache.initDefaultCache`: `run` without a usable cache
/// directory stops rather than linting uncached — through `log.Fatalf`, so
/// with exit 1, not `exitcodes.Failure`.
#[test]
fn cli_run_requires_a_cache_dir() {
    let out = run_with_cache_env(&[("GOLANGCI_LINT_CACHE", "rel/dir")], &[]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(
            "build cache is required, but could not be located: GOLANGCI_LINT_CACHE is not an absolute path"
        ),
        "stderr={stderr}"
    );

    let out = run_with_cache_env(&[("GOLANGCI_LINT_CACHE", "off")], &[]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("build cache is disabled by GOLANGCI_LINT_CACHE=off, but required as of Go 1.12"),
        "stderr={stderr}"
    );

    // guff's own switches still run without a directory.
    for (env, extra) in [
        (&[("GUFF_CACHE", "off")][..], &[][..]),
        (&[("GOLANGCI_LINT_CACHE", "off")][..], &["--no-cache"][..]),
    ] {
        let out = run_with_cache_env(env, extra);
        assert!(
            out.status.success(),
            "env={env:?} stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!out.stdout.is_empty());
    }
}

/// `cache status` prints `Dir: off` for an explicit `=off`, and fails on a
/// relative path.
#[test]
fn cli_cache_status_off_and_relative() {
    for key in ["GUFF_CACHE", "GOLANGCI_LINT_CACHE"] {
        let out = Command::new(bin())
            .args(["cache", "status"])
            .env_remove("GUFF_CACHE")
            .env_remove("GOLANGCI_LINT_CACHE")
            .env(key, "off")
            .output()
            .expect("spawn");
        assert!(out.status.success(), "stderr={}", String::from_utf8_lossy(&out.stderr));
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.starts_with("Dir: off\n"), "stdout={stdout}");
        assert!(!stdout.contains("\nSize:"), "stdout={stdout}");
    }

    let out = Command::new(bin())
        .args(["cache", "status"])
        .env_remove("GUFF_CACHE")
        .env("GOLANGCI_LINT_CACHE", "rel/dir")
        .output()
        .expect("spawn");
    assert_eq!(out.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&out.stderr).contains("GOLANGCI_LINT_CACHE is not an absolute path"));
}

#[test]
fn cli_fmt_rewrites_file() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("main.go");
    std::fs::write(&path, "package main\nfunc main(  ) {\nx:=1\n}\n").unwrap();

    let out = Command::new(bin())
        .args(["fmt", "--no-config", "-E", "gofmt"])
        .arg(&path)
        .output()
        .expect("spawn guff fmt");
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got = std::fs::read_to_string(&path).unwrap();
    assert!(got.contains("func main() {"), "got:\n{got}");
    assert!(got.contains("x := 1"), "got:\n{got}");
}

#[test]
fn cli_fmt_diff_exits_one() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("main.go");
    let original = "package main\nfunc main(  ) {}\n";
    std::fs::write(&path, original).unwrap();

    let out = Command::new(bin())
        .args(["fmt", "--no-config", "-E", "gofmt", "-d"])
        .arg(&path)
        .output()
        .expect("spawn guff fmt -d");
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("func main()"), "diff:\n{stdout}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
}

#[test]
fn cli_fmt_reads_gofmt_simplify_from_config() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = tmp.path().join(".golangci.yml");
    std::fs::write(
        &cfg,
        r#"
version: "2"
formatters:
  enable:
    - gofmt
  settings:
    gofmt:
      simplify: true
"#,
    )
    .unwrap();
    let path = tmp.path().join("p.go");
    std::fs::write(
        &path,
        "package p\n\nfunc f(s []int) []int {\n\treturn s[1:len(s)]\n}\n",
    )
    .unwrap();

    let out = Command::new(bin())
        .args(["fmt", "-c"])
        .arg(&cfg)
        .arg(&path)
        .output()
        .expect("spawn guff fmt -c");
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got = std::fs::read_to_string(&path).unwrap();
    assert!(got.contains("s[1:]"), "expected -s rewrite, got:\n{got}");
}

#[test]
fn cli_fmt_gofumpt_extra_rules_from_config() {
    if Command::new("gofumpt")
        .arg("-version")
        .output()
        .map(|o| !o.status.success())
        .unwrap_or(true)
    {
        eprintln!("skip: gofumpt not on PATH");
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = tmp.path().join(".golangci.yml");
    std::fs::write(
        &cfg,
        r#"
version: "2"
formatters:
  enable:
    - gofumpt
  settings:
    gofumpt:
      extra-rules: true
"#,
    )
    .unwrap();
    let path = tmp.path().join("p.go");
    std::fs::write(
        &path,
        "package p\n\nfunc f() (x int) {\n\tx = 1\n\treturn\n}\n",
    )
    .unwrap();

    let out = Command::new(bin())
        .args(["fmt", "-c"])
        .arg(&cfg)
        .arg(&path)
        .output()
        .expect("spawn guff fmt gofumpt");
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got = std::fs::read_to_string(&path).unwrap();
    assert!(
        got.contains("return x"),
        "expected clothed return from -extra, got:\n{got}"
    );
}

/// golangci-lint 2.15.0 `goformatters/gofumpt.New` warns about the deprecated
/// `extra-rules` each time it builds the formatter. Measured on 2.15.0:
/// `run` builds it twice (`lintersdb` for the gofumpt linter, then
/// `NewMetaFormatter` in the runner), `fmt` once, and nothing builds it with
/// the user's settings unless gofumpt is in `formatters.enable` (or `fmt -E`).
/// The linter-builder warnings precede the deprecated-linter message and an
/// `unknown linters` error; the meta-formatter one follows the former.
#[test]
fn cli_gofumpt_extra_rules_deprecation_warning() {
    const WARN: &str = "level=warning msg=\"[formatter] gofumpt: `extra-rules` is deprecated, \
please use `extra.group-params` and `extra.clothe-returns` instead.\"";
    const EXHAUSTIVE: &str = "level=warning msg=\"[linter] exhaustive: the option \
'explicit-exhaustive-switch' has been replaced by 'explicit-exhaustive'.\"";
    let tmp = tempfile::TempDir::new().unwrap();
    let cache_dir = tmp.path().join("guff-cache");
    let module = tmp.path().join("m");
    std::fs::create_dir_all(&module).unwrap();
    std::fs::write(module.join("go.mod"), "module example.com/m\n\ngo 1.22\n").unwrap();
    let src = "package m\n\nfunc F(a int, b int) int { return a + b }\n";
    std::fs::write(module.join("a.go"), src).unwrap();
    let cfg = module.join(".golangci.yml");
    let gofumpt = |enable: bool, settings: &str| {
        format!(
            "version: \"2\"\nformatters:\n{}  settings:\n    gofumpt:\n{settings}",
            if enable { "  enable: [gofumpt]\n" } else { "" }
        )
    };
    let stderr_of = |args: &[&str]| {
        let out = Command::new(bin())
            .args(args)
            .current_dir(&module)
            .env("GUFF_CACHE", &cache_dir)
            .output()
            .expect("spawn guff");
        std::fs::write(module.join("a.go"), src).unwrap();
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    let count = |stderr: &str| stderr.lines().filter(|l| *l == WARN).count();

    let cases: &[(&str, String, &[&str], usize)] = &[
        ("run, enabled", gofumpt(true, "      extra-rules: true\n"), &["run", "./..."], 2),
        ("fmt, enabled", gofumpt(true, "      extra-rules: true\n"), &["fmt", "-d"], 1),
        ("fmt -E gofmt replaces enable", gofumpt(true, "      extra-rules: true\n"), &["fmt", "-d", "-E", "gofmt"], 0),
        ("run, not enabled", gofumpt(false, "      extra-rules: true\n"), &["run", "./..."], 0),
        ("fmt, not enabled", gofumpt(false, "      extra-rules: true\n"), &["fmt", "-d"], 0),
        ("fmt -E gofumpt", gofumpt(false, "      extra-rules: true\n"), &["fmt", "-d", "-E", "gofumpt"], 1),
        ("run, false", gofumpt(true, "      extra-rules: false\n"), &["run", "./..."], 0),
        (
            "run, new keys only",
            gofumpt(true, "      extra:\n        group-params: true\n        clothe-returns: true\n"),
            &["run", "./..."],
            0,
        ),
    ];
    for (name, yaml, args, want) in cases {
        std::fs::write(&cfg, yaml).unwrap();
        let stderr = stderr_of(args);
        assert_eq!(count(&stderr), *want, "{name}\nstderr:\n{stderr}");
    }

    // An unknown linter stops the run after the linter builder: one warning.
    std::fs::write(
        &cfg,
        "version: \"2\"\nlinters:\n  enable: [nosuchlinter]\n".to_string()
            + &gofumpt(true, "      extra-rules: true\n")["version: \"2\"\n".len()..],
    )
    .unwrap();
    let stderr = stderr_of(&["run", "./..."]);
    assert_eq!(count(&stderr), 1, "unknown linter\nstderr:\n{stderr}");
    assert!(stderr.contains("unknown linters: 'nosuchlinter'"), "{stderr}");

    // Order: exhaustive (built before gofumpt), gofumpt, the deprecated
    // linter, gofumpt again.
    std::fs::write(
        &cfg,
        "version: \"2\"\nlinters:\n  enable: [wsl, exhaustive]\n  settings:\n    exhaustive:\n      \
         explicit-exhaustive-switch: true\n"
            .to_string()
            + &gofumpt(true, "      extra-rules: true\n")["version: \"2\"\n".len()..],
    )
    .unwrap();
    let stderr = stderr_of(&["run", "./..."]);
    let pos = |needle: &str, from: usize| {
        stderr[from..]
            .find(needle)
            .map(|i| i + from)
            .unwrap_or_else(|| panic!("{needle:?} missing after byte {from}:\n{stderr}"))
    };
    let e = pos(EXHAUSTIVE, 0);
    let g1 = pos(WARN, e);
    let d = pos("The linter 'wsl' is deprecated", g1);
    let _g2 = pos(WARN, d);
    assert_eq!(count(&stderr), 2, "order case\nstderr:\n{stderr}");
}

#[test]
fn cli_fmt_goimports_local_prefixes_from_config() {
    if Command::new("goimports")
        .arg("-h")
        .output()
        .map(|o| !(o.status.success() || !o.stderr.is_empty()))
        .unwrap_or(true)
    {
        eprintln!("skip: goimports not on PATH");
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = tmp.path().join(".golangci.yml");
    std::fs::write(
        &cfg,
        r#"
version: "2"
formatters:
  enable:
    - goimports
  settings:
    goimports:
      local-prefixes:
        - github.com/org/project
"#,
    )
    .unwrap();
    let path = tmp.path().join("p.go");
    std::fs::write(
        &path,
        "package p\n\nimport (\n\t\"github.com/org/project/pkg\"\n\t\"github.com/foo/bar\"\n\t\"fmt\"\n)\n\nfunc f() {\n\tfmt.Println()\n\t_ = bar.X\n\t_ = pkg.Y\n}\n",
    )
    .unwrap();

    let out = Command::new(bin())
        .args(["fmt", "-c"])
        .arg(&cfg)
        .arg(&path)
        .output()
        .expect("spawn guff fmt goimports");
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got = std::fs::read_to_string(&path).unwrap();
    let fmt_pos = got.find("\"fmt\"").expect("fmt");
    let bar_pos = got.find("\"github.com/foo/bar\"").expect("bar");
    let pkg_pos = got.find("\"github.com/org/project/pkg\"").expect("pkg");
    assert!(
        fmt_pos < bar_pos && bar_pos < pkg_pos,
        "expected stdlib < third-party < local, got:\n{got}"
    );
}

/// `[default]` is decoded over `[standard, default]` and two `default`s match
/// every import equally well, for which gci deletes them all. guff reports what
/// golangci-lint 2.16.0 does and shows it with `--diff`, but does not write it.
#[test]
fn gci_does_not_delete_the_imports_when_two_sections_tie() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = tmp.path().join("c.yml");
    std::fs::write(
        &cfg,
        "version: \"2\"\nlinters: { default: none }\nformatters:\n  enable: [gci]\n  \
         settings: { gci: { sections: [default] } }\n",
    )
    .unwrap();
    std::fs::write(tmp.path().join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
    let src = "package p\n\nimport (\n\t\"fmt\"\n\t\"os\"\n)\n\nvar _ = fmt.Sprint(os.Args)\n";
    let path = tmp.path().join("p.go");
    std::fs::write(&path, src).unwrap();
    let guff = |args: &[&str]| {
        let out = Command::new(bin())
            .current_dir(tmp.path())
            .args(args)
            .args(["-c", "c.yml"])
            .output()
            .expect("spawn guff");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), src, "{args:?}");
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };

    let (code, out, _) = guff(&["run", "--no-cache"]);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("p.go:3:1: File is not properly formatted (gci)"), "{out}");

    let (code, out, _) = guff(&["fmt", "--diff"]);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("+import ()"), "{out}");

    // Not written, so not fixed either.
    let (code, out, err) = guff(&["run", "--no-cache", "--fix"]);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("p.go:3:1: File is not properly formatted (gci)"), "{out}");
    assert!(err.contains("the file is left as it is"), "{err}");

    let (code, _, err) = guff(&["fmt"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(err.contains("the file is left as it is"), "{err}");
}

/// A section that is not one ends the run before any file is formatted.
#[test]
fn gci_refuses_an_unknown_section() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(
        tmp.path().join("c.yml"),
        "version: \"2\"\nlinters: { default: none }\nformatters:\n  enable: [gci]\n  \
         settings: { gci: { sections: [foo] } }\n",
    )
    .unwrap();
    std::fs::write(tmp.path().join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
    std::fs::write(tmp.path().join("p.go"), "package p\n").unwrap();
    for args in [&["run", "--no-cache"][..], &["fmt"]] {
        let out = Command::new(bin())
            .current_dir(tmp.path())
            .args(args)
            .args(["-c", "c.yml"])
            .output()
            .expect("spawn guff");
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(3), "{args:?}: {err}");
        assert!(err.contains("gci: creating formatter: invalid params: foo"), "{args:?}: {err}");
    }
}

#[test]
fn cli_fmt_gci_sections_from_config() {
    if Command::new("gci")
        .args(["print", "--help"])
        .output()
        .map(|o| !o.status.success())
        .unwrap_or(true)
    {
        eprintln!("skip: gci not on PATH");
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = tmp.path().join(".golangci.yml");
    std::fs::write(
        &cfg,
        r#"
version: "2"
formatters:
  enable:
    - gci
  settings:
    gci:
      custom-order: true
      sections:
        - standard
        - default
        - prefix(github.com/org/project)
"#,
    )
    .unwrap();
    let path = tmp.path().join("p.go");
    std::fs::write(
        &path,
        "package p\n\nimport (\n\t\"github.com/org/project/pkg\"\n\t\"github.com/foo/bar\"\n\t\"fmt\"\n)\n\nfunc f() {\n\tfmt.Println()\n\t_ = bar.X\n\t_ = pkg.Y\n}\n",
    )
    .unwrap();

    let out = Command::new(bin())
        .args(["fmt", "-c"])
        .arg(&cfg)
        .arg(&path)
        .output()
        .expect("spawn guff fmt gci");
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got = std::fs::read_to_string(&path).unwrap();
    let fmt_pos = got.find("\"fmt\"").expect("fmt");
    let bar_pos = got.find("\"github.com/foo/bar\"").expect("bar");
    let pkg_pos = got.find("\"github.com/org/project/pkg\"").expect("pkg");
    assert!(
        fmt_pos < bar_pos && bar_pos < pkg_pos,
        "expected standard < default < prefix, got:\n{got}"
    );
}

#[test]
fn cli_fmt_golines_max_len_from_config() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = tmp.path().join(".golangci.yml");
    std::fs::write(
        &cfg,
        r#"
version: "2"
formatters:
  enable:
    - golines
  settings:
    golines:
      max-len: 60
      reformat-tags: false
"#,
    )
    .unwrap();
    let path = tmp.path().join("p.go");
    std::fs::write(
        &path,
        "package p\n\nfunc f() {\n\tfoo(aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa, bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb)\n}\n",
    )
    .unwrap();

    let out = Command::new(bin())
        .args(["fmt", "-c"])
        .arg(&cfg)
        .arg(&path)
        .output()
        .expect("spawn guff fmt golines");
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got = std::fs::read_to_string(&path).unwrap();
    assert!(
        got.contains("foo(\n\t\taaaa"),
        "expected golines wrap from max-len: 60, got:\n{got}"
    );
}

#[test]
fn cli_fmt_diff_output_is_plain_without_tty() {
    // Piped stdout (non-TTY) must not contain ANSI escapes even without --no-color.
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("main.go");
    std::fs::write(&path, "package main\nfunc main(  ) {}\n").unwrap();

    let out = Command::new(bin())
        .args(["fmt", "--no-config", "-E", "gofmt", "-d"])
        .arg(&path)
        .output()
        .expect("spawn guff fmt -d");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(!stdout.contains('\x1b'), "unexpected ANSI in:\n{stdout}");
    assert!(stdout.contains("func main()"), "diff:\n{stdout}");
}

#[test]
fn cli_fmt_swaggo_needs_no_other_program() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("main.go");
    std::fs::write(&path, "package main\n\n// @title  x\n// @version 1\nfunc main() {}\n").unwrap();

    let out = Command::new(bin())
        .args(["fmt", "--no-config", "-E", "swaggo"])
        .arg(&path)
        .env("PATH", tmp.path())
        .output()
        .expect("spawn guff fmt -E swaggo");
    assert!(
        out.status.success(),
        "swaggo enable should not error; stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "package main\n\n// @title\t\tx\n// @version\t1\nfunc main() {}\n"
    );
}

#[test]
fn cli_fmt_generated_disable_from_config() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = tmp.path().join(".golangci.yml");
    std::fs::write(
        &cfg,
        r#"
version: "2"
formatters:
  enable:
    - gofmt
  exclusions:
    generated: disable
"#,
    )
    .unwrap();
    let path = tmp.path().join("gen.go");
    std::fs::write(
        &path,
        "// Code generated by tool. DO NOT EDIT.\npackage p\nfunc f(  ) {}\n",
    )
    .unwrap();

    let out = Command::new(bin())
        .args(["fmt", "-c"])
        .arg(&cfg)
        .arg(&path)
        .output()
        .expect("spawn guff fmt generated:disable");
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got = std::fs::read_to_string(&path).unwrap();
    assert!(
        got.contains("func f() {}"),
        "expected formatting of generated file when disable, got:\n{got}"
    );
}

#[test]
fn cli_fmt_generated_strict_formats_lax_only_marker() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cfg = tmp.path().join(".golangci.yml");
    std::fs::write(
        &cfg,
        r#"
version: "2"
formatters:
  enable:
    - gofmt
  exclusions:
    generated: strict
"#,
    )
    .unwrap();
    let path = tmp.path().join("gen.go");
    // Lax-only marker — must still be formatted under strict.
    std::fs::write(&path, "// DO NOT EDIT\npackage p\nfunc f(  ) {}\n").unwrap();

    let out = Command::new(bin())
        .args(["fmt", "-c"])
        .arg(&cfg)
        .arg(&path)
        .output()
        .expect("spawn guff fmt generated:strict");
    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got = std::fs::read_to_string(&path).unwrap();
    assert!(
        got.contains("func f() {}"),
        "expected format under strict for non-convention marker, got:\n{got}"
    );
}


/// A config that selects nothing must not quietly run the standard preset.
///
/// `linters.default: none` with no `enable`, and `default: standard` with every
/// standard linter under `disable`, both used to fall through to
/// `STANDARD_LINTER_NAMES` — so "disable everything" ran everything.
/// golangci-lint answers `Running error: no linters enabled` and exits 3.
#[test]
fn cli_run_with_nothing_selected_exits_three() {
    for cfg_body in [
        "version: \"2\"\nlinters:\n  default: none\n",
        "version: \"2\"\nlinters:\n  default: standard\n  disable: [errcheck, govet, ineffassign, staticcheck, unused]\n",
    ] {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("go.mod"), "module example.com\n\ngo 1.24\n").unwrap();
        std::fs::write(
            tmp.path().join("a.go"),
            "package a\n\nfunc unusedFn() int { return 1 }\n",
        )
        .unwrap();
        let cfg = tmp.path().join(".golangci.yml");
        std::fs::write(&cfg, cfg_body).unwrap();

        let out = Command::new(bin())
            .args(["run", "-c"])
            .arg(&cfg)
            .arg("./...")
            .current_dir(tmp.path())
            .output()
            .expect("spawn guff run");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            out.status.code(),
            Some(guff_lint::EXIT_NO_LINTERS),
            "config:\n{cfg_body}\nstdout:\n{stdout}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            stdout.trim().is_empty(),
            "nothing was enabled, so nothing should be reported:\n{stdout}"
        );
    }
}

/// …but a format-only config is legal, and `linters.default: none` is exactly
/// how you write one. Enabled formatters keep the run alive.
#[test]
fn cli_run_with_only_formatters_enabled_still_formats() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("go.mod"), "module example.com\n\ngo 1.24\n").unwrap();
    std::fs::write(tmp.path().join("a.go"), "package a\n\nfunc f(  ) {}\n").unwrap();
    let cfg = tmp.path().join(".golangci.yml");
    std::fs::write(
        &cfg,
        "version: \"2\"\nlinters:\n  default: none\nformatters:\n  enable:\n    - gofmt\n",
    )
    .unwrap();

    let out = Command::new(bin())
        .args(["run", "-c"])
        .arg(&cfg)
        .arg("./...")
        .current_dir(tmp.path())
        .output()
        .expect("spawn guff run");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        out.status.code(),
        Some(1),
        "stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("gofmt"), "stdout:\n{stdout}");
}

/// `-E` / `-D` are golangci-lint's shorthands for `--enable` / `--disable`, and
/// `guff fmt` already had `-E`. Without them on `run`, pasting a
/// `golangci-lint run -E gosec` command line at guff fails to parse.
#[test]
fn cli_run_accepts_short_enable_and_disable() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("go.mod"), "module example.com\n\ngo 1.24\n").unwrap();
    std::fs::write(
        tmp.path().join("a.go"),
        "package a\n\nfunc unusedFn() int { return 1 }\n",
    )
    .unwrap();

    // `--default none -E errcheck` runs errcheck alone: nothing to report.
    let out = Command::new(bin())
        .args(["run", "--no-config", "--default", "none", "-E", "errcheck", "./..."])
        .current_dir(tmp.path())
        .output()
        .expect("spawn guff run -E");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    // `-D unused` takes the one standard linter this file trips back out.
    let out = Command::new(bin())
        .args(["run", "--no-config", "-D", "unused", "./..."])
        .current_dir(tmp.path())
        .output()
        .expect("spawn guff run -D");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// `exhaustruct_v5` (golangci-lint 2.13.0) is a linter name, and a deprecated
/// linter still runs but says so — `printDeprecatedLinterMessages`, in the
/// same words. Before 2.14.0 guff refused `exhaustruct_v5` as unknown (exit 3)
/// and enabled `exhaustruct` / `wsl` / `gomodguard` without a word.
#[test]
fn cli_run_accepts_exhaustruct_v5_and_warns_on_deprecated_linters() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("go.mod"), "module example.com\n\ngo 1.24\n").unwrap();
    std::fs::write(tmp.path().join("a.go"), "package a\n").unwrap();

    let out = Command::new(bin())
        .args([
            "run", "--no-config", "-E", "exhaustruct_v5", "-E", "exhaustruct", "-E", "wsl",
            "./...",
        ])
        .current_dir(tmp.path())
        .output()
        .expect("spawn guff run -E exhaustruct_v5");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stderr={stderr}");
    assert!(
        stderr.contains(
            "The linter 'exhaustruct' is deprecated (since v2.13.0) due to: \
             new major version. Replaced by exhaustruct_v5."
        ),
        "{stderr}"
    );
    assert!(
        stderr.contains(
            "The linter 'wsl' is deprecated (since v2.2.0) due to: \
             new major version. Replaced by wsl_v5."
        ),
        "{stderr}"
    );
    assert!(!stderr.contains("'exhaustruct_v5' is deprecated"), "{stderr}");
}

/// A linter name guff cannot resolve must stop the run, not warn and continue.
///
/// Regression test for the 2026-08-17 field report (issue G). guff used to
/// print `linter "x" is not available yet` and lint on with whatever was left,
/// so a typo — or a linter someone assumed was wired — turned into "silently
/// not checked": exit 0, no findings, indistinguishable from a clean tree.
/// golangci-lint validates the enable set first and exits 3
/// (`unknown linters: 'x', run 'golangci-lint help linters' …`).
///
/// The finding-set tiers cannot express this: a tool that skips a linter and a
/// tool that has nothing to report both print nothing.
#[test]
fn cli_run_rejects_unknown_linter_name() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("go.mod"), "module example.com\n\ngo 1.24\n").unwrap();
    std::fs::write(tmp.path().join("a.go"), "package a\n").unwrap();

    let out = Command::new(bin())
        .args(["run", "--no-config", "-E", "nosuchlinter", "./..."])
        .current_dir(tmp.path())
        .output()
        .expect("spawn guff run -E nosuchlinter");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(guff_lint::EXIT_CONFIG_ERROR),
        "guff must refuse to start, like golangci-lint\nstdout={}\nstderr={stderr}",
        String::from_utf8_lossy(&out.stdout),
    );
    assert!(
        stderr.contains("unknown linters: 'nosuchlinter'"),
        "the message must name the offending linter; got:\n{stderr}"
    );
    assert!(
        stderr.contains("guff linters"),
        "the message must point at guff's own listing command; got:\n{stderr}"
    );
}

/// A module plugin the binary was not built with must stop the run, even when
/// the linter is never enabled.
///
/// `linters.settings.custom` declares module plugins, and golangci-lint's
/// `build linters` constructs every one of them before it validates a single
/// linter name — so a config that declares `requiredfield` and never enables it
/// still ends the process:
///
/// ```text
/// build linters: plugin(requiredfield): plugin "requiredfield" not found
/// ```
///
/// guff accepted it and linted on with everything else. That is the same shape
/// as `cli_run_rejects_unknown_linter_name` above and it survived that fix: a
/// name under `settings.custom` is *declared*, so nothing ever called it
/// unknown. Found on pulumi's config while adding it to the corpus
/// (2026-08-29); `compat/reject/cases/custom-module-plugin-missing` is the same
/// rule measured against the real golangci-lint.
///
/// Note the linter is deliberately absent from `enable` — with it there, an
/// unknown-name check would mask the rule this asserts.
#[test]
fn cli_run_rejects_declared_but_unbuilt_module_plugin() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("go.mod"), "module example.com\n\ngo 1.24\n").unwrap();
    std::fs::write(tmp.path().join("a.go"), "package a\n").unwrap();
    std::fs::write(
        tmp.path().join(".golangci.yml"),
        r#"version: "2"
linters:
  default: none
  enable: [errcheck]
  settings:
    custom:
      requiredfield:
        type: module
"#,
    )
    .unwrap();

    let out = Command::new(bin())
        .args(["run", "./..."])
        .current_dir(tmp.path())
        .output()
        .expect("spawn guff run with a missing module plugin");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_ne!(
        out.status.code(),
        Some(0),
        "guff must refuse to start, like golangci-lint\nstdout={}\nstderr={stderr}",
        String::from_utf8_lossy(&out.stdout),
    );
    assert!(
        stderr.contains(r#"build linters: plugin(requiredfield): plugin "requiredfield" not found"#),
        "the reason must be upstream's, not \"unknown linters\" — they tell the user \
         to do different things; got:\n{stderr}"
    );
}

/// `guff linters` must refuse the same config, for the same reason.
///
/// It is the command a user reaches for to find out what a config actually
/// runs, and on pulumi's config it answered by listing the two plugins nobody
/// has as *enabled*.
#[test]
fn cli_linters_rejects_declared_but_unbuilt_module_plugin() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(
        tmp.path().join(".golangci.yml"),
        r#"version: "2"
linters:
  default: none
  enable: [errcheck, requiredfield]
  settings:
    custom:
      requiredfield:
        type: module
"#,
    )
    .unwrap();

    let out = Command::new(bin())
        .args(["linters"])
        .current_dir(tmp.path())
        .output()
        .expect("spawn guff linters with a missing module plugin");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_ne!(out.status.code(), Some(0), "stdout={stdout}\nstderr={stderr}");
    assert!(
        !stdout.contains("requiredfield"),
        "a plugin nobody has must not be listed as enabled; got:\n{stdout}"
    );
    assert!(
        stderr.contains("plugin \"requiredfield\" not found"),
        "got:\n{stderr}"
    );
}

/// Same, from a config file rather than `-E` — `linters.enable` is where a
/// stale name actually shows up in the wild.
#[test]
fn cli_run_rejects_unknown_linter_from_config() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("go.mod"), "module example.com\n\ngo 1.24\n").unwrap();
    std::fs::write(tmp.path().join("a.go"), "package a\n").unwrap();
    std::fs::write(
        tmp.path().join(".golangci.yml"),
        "version: \"2\"\nlinters:\n  default: none\n  enable:\n    - errcheck\n    - nosuchlinter\n",
    )
    .unwrap();

    let out = Command::new(bin())
        .args(["run", "./..."])
        .current_dir(tmp.path())
        .output()
        .expect("spawn guff run");
    assert_eq!(
        out.status.code(),
        Some(guff_lint::EXIT_CONFIG_ERROR),
        "stdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}

/// Failing closed is only safe if guff resolves every name golangci-lint
/// accepts. `compat/isolate/linters.txt` is the in-repo roster of those names
/// (it carries one isolate target per golangci-lint v2 linter), so anything
/// listed there must resolve to at least one analyzer — otherwise the check
/// above would lock users out of a linter upstream runs happily.
#[test]
fn every_isolate_linter_name_resolves() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../compat/isolate/linters.txt");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));

    let mut missing = Vec::new();
    let mut seen = 0;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let name = line.split_whitespace().next().expect("non-empty line");
        seen += 1;
        if guff_lint::is_meta_linter(name) {
            // nolintlint owns no analyzer of its own; the run wires it up from
            // the `//nolint` comments the issue filter already parses.
            continue;
        }
        if guff_fmt::is_formatter(name) {
            // `golines` / `swaggo` have isolate targets but are formatters:
            // `guff fmt` / `formatters.enable` own them, and upstream refuses
            // them under `linters.enable` too (compat/reject/cases/
            // formatter-under-linters).
            continue;
        }
        if guff_lint::analyzers_for_linter(name).is_none() {
            missing.push(name.to_string());
        }
    }

    assert!(seen >= 110, "isolate roster looks truncated: {seen} names");
    assert!(
        missing.is_empty(),
        "these linter names are in compat/isolate/linters.txt but resolve to \
         nothing, so `guff run` now refuses configs golangci-lint accepts: {missing:?}"
    );
}

/// A nilnil `checked-types` name the analyzer's flag rejects fails
/// golangci-lint's metalinter in the linter's pre-run, before any package is
/// analysed: exit 3, no issue of any linter, and these two lines (logrus
/// `%q`-quotes the message, so the inner quotes are escaped). Measured
/// against golangci-lint 2.15.0.
#[test]
fn cli_run_fails_on_unknown_nilnil_checked_type() {
    const WANT_STDERR: &str = "level=warning msg=\"[runner] Can't run linter goanalysis_metalinter: \
failed to pre-run nilnil: failed to configure analyzers: failed to configure analyzer nilnil: \
failed to set analyzer setting \\\"checked-types\\\" with value [\\\"ptr\\\" \\\"bogus\\\"]: \
unknown checked type name \\\"bogus\\\" (see help)\"\n\
level=error msg=\"Running error: can't run linter goanalysis_metalinter\\nfailed to pre-run nilnil: \
failed to configure analyzers: failed to configure analyzer nilnil: failed to set analyzer setting \
\\\"checked-types\\\" with value [\\\"ptr\\\" \\\"bogus\\\"]: unknown checked type name \
\\\"bogus\\\" (see help)\"\n";
    // A finding of nilnil and of govet, neither of which may be printed. The
    // second source does not type-check: nilnil never runs on it, and the
    // pre-run fails all the same. The scalar is split on `,` before the flag
    // sees it, so both values render as the same list.
    let cases = [
        (
            "package m\n\nimport \"fmt\"\n\nfunc F() (*int, error) {\n\tfmt.Printf(\"%d\\n\", \"x\")\n\
             \treturn nil, nil\n}\n",
            "[ptr, bogus]",
        ),
        (
            "package m\n\nfunc F() (*int, error) {\n\tvar x int = \"s\"\n\t_ = x\n\treturn nil, nil\n}\n",
            "\"ptr,bogus\"",
        ),
    ];
    for (src, value) in cases {
        let tmp = tempfile::TempDir::new().unwrap();
        let module = tmp.path().join("m");
        std::fs::create_dir_all(&module).unwrap();
        std::fs::write(module.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
        std::fs::write(module.join("a.go"), src).unwrap();
        let cfg = module.join(".golangci.yml");
        std::fs::write(
            &cfg,
            format!(
                "version: \"2\"\nlinters:\n  default: none\n  enable: [nilnil, govet]\n  \
                 settings:\n    nilnil:\n      checked-types: {value}\n"
            ),
        )
        .unwrap();
        let out = Command::new(bin())
            .args(["run", "-c"])
            .arg(&cfg)
            .arg("./...")
            .current_dir(&module)
            .env("GUFF_CACHE", tmp.path().join("guff-cache"))
            .output()
            .expect("spawn guff run");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(guff_lint::EXIT_RUN_FAILURE),
            "{value}\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert!(stdout.is_empty(), "{value}: a failed run prints no issue:\n{stdout}");
        assert_eq!(stderr, WANT_STDERR, "{value}");
    }
}

/// An exhaustive `check` value v0.18.0's `syntaxElementsFlag.Set` rejects
/// fails golangci-lint 2.16.0's metalinter in the linter's pre-run: exit 3, no
/// issue of any linter (nilnil's finding is not printed), and the pre-run of
/// `exhaustive` wins over a failing `nilnil` one — `MetaLinter.Run` pre-runs
/// the linters in name order, whatever order `enable` lists them in. A
/// linter that is not enabled is not pre-run.
#[test]
fn cli_run_fails_on_unknown_exhaustive_check_element() {
    const ERR: &str = "failed to pre-run exhaustive: failed to configure analyzers: failed to \
configure analyzer exhaustive: failed to set analyzer setting \\\"check\\\" with value \
[\\\"mapliteral\\\" \\\"bogus\\\"]: unknown element \\\"bogus\\\"";
    let map_warning = "level=warning msg=\"[linter] exhaustive: the value 'map' has been replaced by 'mapliteral'.\"\n";
    let want_stderr = format!(
        "{map_warning}level=warning msg=\"[runner] Can't run linter goanalysis_metalinter: {ERR}\"\n\
         level=error msg=\"Running error: can't run linter goanalysis_metalinter\\n{ERR}\"\n"
    );
    let src = "package m\n\ntype D int\n\nconst (\n\tA D = iota\n\tB\n)\n\n\
               func f(d D) int {\n\tswitch d {\n\tcase A:\n\t\treturn 1\n\t}\n\treturn 0\n}\n\n\
               func g() (*int, error) { return nil, nil }\n";
    let run = |enable: &str, settings: &str| {
        let tmp = tempfile::TempDir::new().unwrap();
        let module = tmp.path().join("m");
        std::fs::create_dir_all(&module).unwrap();
        std::fs::write(module.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
        std::fs::write(module.join("a.go"), src).unwrap();
        let cfg = module.join(".golangci.yml");
        std::fs::write(
            &cfg,
            format!(
                "version: \"2\"\nlinters:\n  default: none\n  enable: [{enable}]\n  \
                 settings:\n{settings}"
            ),
        )
        .unwrap();
        let out = Command::new(bin())
            .args(["run", "-c"])
            .arg(&cfg)
            .arg("./...")
            .current_dir(&module)
            .env("GUFF_CACHE", tmp.path().join("guff-cache"))
            .output()
            .expect("spawn guff run");
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let bad = "    nilnil:\n      checked-types: [bogus]\n    exhaustive:\n      check: [map, bogus]\n";
    for enable in ["exhaustive, nilnil", "nilnil, exhaustive"] {
        let (code, stdout, stderr) = run(enable, bad);
        assert_eq!(code, Some(guff_lint::EXIT_RUN_FAILURE), "{enable}\n{stdout}\n{stderr}");
        assert!(stdout.is_empty(), "{enable}: a failed run prints no issue:\n{stdout}");
        assert_eq!(stderr, want_stderr, "{enable}");
    }
    // exhaustive not enabled: its settings are not looked at.
    let (code, stdout, stderr) = run("nilnil", "    exhaustive:\n      check: [bogus]\n");
    assert_eq!(code, Some(1), "{stdout}\n{stderr}");
    assert!(stdout.contains("(nilnil)"), "{stdout}");
    assert!(stderr.is_empty(), "{stderr}");

    // A missing root (`./nodir`) is logged as `[linters_context]
    // typechecking error` from `runAnalyzers`, which a failed pre-run never
    // reaches: only the two pre-run lines are printed (measured, 2.16.0).
    let tmp = tempfile::TempDir::new().unwrap();
    let module = tmp.path().join("m");
    std::fs::create_dir_all(module.join("p")).unwrap();
    std::fs::write(module.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
    std::fs::write(
        module.join("p/p.go"),
        "package p\n\nfunc F() error { return nil }\n\nfunc G() { F() }\n",
    )
    .unwrap();
    let cfg = module.join(".golangci.yml");
    std::fs::write(
        &cfg,
        "version: \"2\"\nlinters:\n  default: none\n  enable: [exhaustive, errcheck]\n  \
         settings:\n    exhaustive:\n      check: [bogus]\n",
    )
    .unwrap();
    let out = Command::new(bin())
        .args(["run", "-c"])
        .arg(&cfg)
        .args(["./p", "./nodir"])
        .current_dir(&module)
        .env("GUFF_CACHE", tmp.path().join("guff-cache"))
        .output()
        .expect("spawn guff run");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(guff_lint::EXIT_RUN_FAILURE), "{stdout}\n{stderr}");
    assert!(stdout.is_empty(), "{stdout}");
    let err = "failed to pre-run exhaustive: failed to configure analyzers: failed to configure \
analyzer exhaustive: failed to set analyzer setting \\\"check\\\" with value [\\\"bogus\\\"]: \
unknown element \\\"bogus\\\"";
    assert_eq!(
        stderr,
        format!(
            "level=warning msg=\"[runner] Can't run linter goanalysis_metalinter: {err}\"\n\
             level=error msg=\"Running error: can't run linter goanalysis_metalinter\\n{err}\"\n"
        )
    );
}

/// protogetter compiles `skip-files` with gobwas/glob at the top of `Run`, and
/// a pattern that does not compile is returned as the analyzer's error, which
/// fails the whole `goanalysis_metalinter` (exit 3, no issue printed). Any
/// well-typed package triggers it: the patterns are compiled before a file is
/// looked at. Measured with golangci-lint v2.16.0 (gobwas/glob v1.0.0, whose
/// errors carry a byte offset) for each pattern below. The unclosed `{` and
/// the trailing `\` were accepted by v0.2.3 (2.15.0 ran clean); a scalar
/// value is split on ',' first, so `skip_*.go,{x` fails on `{x`.
#[test]
fn cli_run_fails_on_protogetter_invalid_skip_files_glob() {
    let cases = [
        ("[\"[abc\"]", "glob: syntax error at 4: unexpected end of input"),
        ("[\"ok_*.go\", \"[]\"]", "glob: syntax error at 2: could not parse range"),
        ("\"[z-a]\"", "glob: syntax error at 5: range hi character is less than lo"),
        ("[\"{a,b\"]", "glob: syntax error at 4: unclosed `{`"),
        ("[\"a\\\\\"]", "glob: syntax error at 2: trailing backslash"),
        ("[\"é{\"]", "glob: syntax error at 3: unclosed `{`"),
        ("\"skip_*.go,{x\"", "glob: syntax error at 2: unclosed `{`"),
    ];
    for (value, err) in cases {
        let tmp = tempfile::TempDir::new().unwrap();
        let module = tmp.path().join("m");
        std::fs::create_dir_all(&module).unwrap();
        std::fs::write(module.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
        std::fs::write(
            module.join("a.go"),
            "package m\n\nimport \"fmt\"\n\nfunc F() {\n\tfmt.Printf(\"%d\\n\", \"x\")\n}\n",
        )
        .unwrap();
        let cfg = module.join(".golangci.yml");
        std::fs::write(
            &cfg,
            format!(
                "version: \"2\"\nlinters:\n  default: none\n  enable: [protogetter, govet]\n  \
                 settings:\n    protogetter:\n      skip-files: {value}\n"
            ),
        )
        .unwrap();
        let out = Command::new(bin())
            .args(["run", "-c"])
            .arg(&cfg)
            .arg("./...")
            .current_dir(&module)
            .env("GUFF_CACHE", tmp.path().join("guff-cache"))
            .output()
            .expect("spawn guff run");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(guff_lint::EXIT_RUN_FAILURE),
            "{value}\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert!(stdout.is_empty(), "{value}: a failed run prints no issue:\n{stdout}");
        let want = format!(
            "level=warning msg=\"[runner] Can't run linter goanalysis_metalinter: \
             protogetter: invalid glob pattern: {err}\"\n\
             level=error msg=\"Running error: can't run linter goanalysis_metalinter\\n\
             protogetter: invalid glob pattern: {err}\"\n"
        );
        assert_eq!(stderr, want, "{value}");
    }
}

/// wrapcheck v2.13.0 compiles `ignore-package-globs` with gobwas/glob v1.0.0
/// before its first pass (`compileGlobs`), stops at the first pattern that
/// does not compile, and every pass returns that error, which fails the run
/// (exit 3, no issue). The pattern is quoted with `%q`, and logrus escapes the
/// message once more. Measured with golangci-lint v2.16.0 for each value
/// below; 2.15.0 (gobwas/glob v0.2.3) accepted `{a,b` and `a\`.
#[test]
fn cli_run_fails_on_wrapcheck_globs_that_do_not_compile() {
    let cases = [
        (r#"["{a,b"]"#, r#"unable to compile glob "{a,b": glob: syntax error at 4: unclosed `{`"#),
        (r#"["a\\"]"#, r#"unable to compile glob "a\\": glob: syntax error at 2: trailing backslash"#),
        (
            r#"["[z-a]"]"#,
            r#"unable to compile glob "[z-a]": glob: syntax error at 5: range hi character is less than lo"#,
        ),
        (r#"["ok", "{a"]"#, r#"unable to compile glob "{a": glob: syntax error at 2: unclosed `{`"#),
        (
            r#"["[a", "{a"]"#,
            r#"unable to compile glob "[a": glob: syntax error at 2: unexpected end of input"#,
        ),
    ];
    for (value, err) in cases {
        let tmp = tempfile::TempDir::new().unwrap();
        let module = tmp.path().join("m");
        std::fs::create_dir_all(module.join("ext")).unwrap();
        std::fs::write(module.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
        std::fs::write(
            module.join("ext/e.go"),
            "package ext\n\nimport \"errors\"\n\nfunc F() error { return errors.New(\"x\") }\n",
        )
        .unwrap();
        std::fs::write(
            module.join("a.go"),
            "package m\n\nimport \"example.com/m/ext\"\n\nfunc A() error { return ext.F() }\n",
        )
        .unwrap();
        let cfg = module.join(".golangci.yml");
        std::fs::write(
            &cfg,
            format!(
                "version: \"2\"\nlinters:\n  default: none\n  enable: [wrapcheck]\n  \
                 settings:\n    wrapcheck:\n      ignore-package-globs: {value}\n"
            ),
        )
        .unwrap();
        for _ in 0..2 {
            let out = Command::new(bin())
                .args(["run", "-c"])
                .arg(&cfg)
                .arg("./...")
                .current_dir(&module)
                .env("GUFF_CACHE", tmp.path().join("guff-cache"))
                .output()
                .expect("spawn guff run");
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert_eq!(
                out.status.code(),
                Some(guff_lint::EXIT_RUN_FAILURE),
                "{value}\nstdout:\n{stdout}\nstderr:\n{stderr}"
            );
            assert!(stdout.is_empty(), "{value}: a failed run prints no issue:\n{stdout}");
            let msg = format!("wrapcheck: {err}").replace('\\', "\\\\").replace('"', "\\\"");
            let want = format!(
                "level=warning msg=\"[runner] Can't run linter goanalysis_metalinter: {msg}\"\n\
                 level=error msg=\"Running error: can't run linter goanalysis_metalinter\\n{msg}\"\n"
            );
            assert_eq!(stderr, want, "{value}");
        }
    }
}

/// depguard v2.3.0 (golangci-lint 2.16.0) compiles its rules in the linter's
/// context setter: an empty allow/deny entry, an unknown `list-mode` or a rule
/// with neither list is logged as `[linters_context] create analyzer: …`, and
/// the analyzer's `Run` then fails on the same error, which fails the run
/// (exit 3, no issue). Rules compile in name order; each failing rule's errors
/// are joined by newlines behind `<name>: `. 2.15.0 panicked on the empty entry
/// and ran clean on the others. Measured with golangci-lint v2.16.0 for each
/// config below, and run twice on one cache.
#[test]
fn cli_run_fails_on_depguard_rules_that_do_not_compile() {
    let cases = [
        (
            "        main:\n          allow: [\"\", \"os\"]\n",
            "main: allow contains an empty package",
        ),
        (
            "        zed:\n          list-mode: bogus\n          allow: [\"\", \"os\"]\n          \
             deny:\n            - pkg: \"\"\n              desc: d\n        \
             alpha:\n          list-mode: lax\n        mid:\n          allow: [os]\n",
            "alpha: must have an Allow and/or Deny package list\\n\
             zed: bogus is not a known list mode\\nallow contains an empty package\\n\
             deny contains an empty package",
        ),
        // Rule names are lowercased (and sorted as such) by viper; a rule
        // that is null or `{}` is dropped rather than rejected.
        (
            "        Zed:\n          list-mode: bogus\n          allow: [os]\n        \
             alpha: {}\n        beta:\n",
            "zed: bogus is not a known list mode",
        ),
        // `files` entries are `glob.Compile(exp, '/')` (gobwas/glob v1.0.0):
        // each failure is `<exp> could not be compiled: <err>`, the `!` off
        // and `$all` expanded, after the list-mode error and before the
        // allow/deny ones.
        (
            "        main:\n          files: [\"$all\", \"!{a,b\", \"[z-a]\", \"a\\\\\"]\n          \
             allow: [os]\n",
            "main: {a,b could not be compiled: glob: syntax error at 4: unclosed `{`\\n\
             [z-a] could not be compiled: glob: syntax error at 5: range hi character is less than lo\\n\
             a\\\\ could not be compiled: glob: syntax error at 2: trailing backslash",
        ),
        (
            "        zed:\n          list-mode: bogus\n          files: [\"[é-a]\"]\n          \
             allow: [\"\"]\n        alpha:\n          files: [\"{\"]\n          deny:\n            \
             - pkg: os\n              desc: d\n",
            "alpha: { could not be compiled: glob: syntax error at 1: unclosed `{`\\n\
             zed: bogus is not a known list mode\\n\
             [é-a] could not be compiled: glob: syntax error at 6: range hi character is less than lo\\n\
             allow contains an empty package\\n\
             must have an Allow and/or Deny package list",
        ),
    ];
    for (rules, err) in cases {
        let tmp = tempfile::TempDir::new().unwrap();
        let module = tmp.path().join("m");
        std::fs::create_dir_all(&module).unwrap();
        std::fs::write(module.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
        std::fs::write(
            module.join("a.go"),
            "package m\n\nimport _ \"github.com/x/y\"\n",
        )
        .unwrap();
        let cfg = module.join(".golangci.yml");
        std::fs::write(
            &cfg,
            format!(
                "version: \"2\"\nlinters:\n  default: none\n  enable: [depguard]\n  \
                 settings:\n    depguard:\n      rules:\n{rules}"
            ),
        )
        .unwrap();
        for attempt in 0..2 {
            let out = Command::new(bin())
                .args(["run", "-c"])
                .arg(&cfg)
                .arg("./...")
                .current_dir(&module)
                .env("GUFF_CACHE", tmp.path().join("guff-cache"))
                .output()
                .expect("spawn guff run");
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert_eq!(
                out.status.code(),
                Some(guff_lint::EXIT_RUN_FAILURE),
                "{rules} (run {attempt})\nstdout:\n{stdout}\nstderr:\n{stderr}"
            );
            assert!(stdout.is_empty(), "{rules}: a failed run prints no issue:\n{stdout}");
            let want = format!(
                "level=error msg=\"[linters_context] create analyzer: {err}\"\n\
                 level=warning msg=\"[runner] Can't run linter goanalysis_metalinter: \
                 depguard: {err}\"\n\
                 level=error msg=\"Running error: can't run linter goanalysis_metalinter\\n\
                 depguard: {err}\"\n"
            );
            assert_eq!(stderr, want, "{rules} (run {attempt})");
        }
    }
}

/// golangci-lint 2.14.0's gochecksumtype returns `notFoundError` from `run`
/// when a `//sumtype:decl` documents a declaration with no `TypeSpec`, and an
/// analyzer error fails the whole `goanalysis_metalinter`: no issue of any
/// linter is printed, stderr carries the two log lines below, exit code 3.
///
/// Measured against golangci-lint 2.14.0 on the first fixture. Run twice on
/// one cache: upstream does not save issues from a failed run, so the second
/// run must fail the same way rather than replay a cached partial result.
#[test]
fn cli_run_fails_on_sumtype_decl_without_type_spec() {
    const WANT_STDERR: &str = "level=warning msg=\"[runner] Can't run linter goanalysis_metalinter: \
gochecksumtype: type '' is not defined\"\n\
level=error msg=\"Running error: can't run linter goanalysis_metalinter\\ngochecksumtype: \
type '' is not defined\"\n";
    let tmp = tempfile::TempDir::new().unwrap();
    let cache_dir = tmp.path().join("guff-cache");
    let module = tmp.path().join("m");
    std::fs::create_dir_all(module.join("brk")).unwrap();
    std::fs::create_dir_all(module.join("user")).unwrap();
    std::fs::write(module.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
    std::fs::write(
        module.join("brk/brk.go"),
        "package brk\n\n//sumtype:decl\nvar X = 1\n\n//sumtype:decl\ntype T interface{ t() }\n\n\
         type A struct{}\n\nfunc (A) t() {}\n",
    )
    .unwrap();
    // A finding of another linter, which the failed run must not print.
    std::fs::write(
        module.join("user/user.go"),
        "package user\n\nimport (\n\t\"fmt\"\n\n\t\"example.com/m/brk\"\n)\n\n\
         func F(t brk.T) {\n\tswitch t.(type) {\n\t}\n\tfmt.Printf(\"%d\\n\", \"x\")\n}\n",
    )
    .unwrap();
    let cfg = module.join(".golangci.yml");
    std::fs::write(
        &cfg,
        "version: \"2\"\nlinters:\n  default: none\n  enable: [gochecksumtype, govet]\n",
    )
    .unwrap();

    // `./...` analyses brk itself; `./user/...` reaches it only as an import,
    // read from source because guff does not analyse it.
    for pattern in ["./...", "./...", "./user/...", "./user/..."] {
        let out = Command::new(bin())
            .args(["run", "-c"])
            .arg(&cfg)
            .arg(pattern)
            .current_dir(&module)
            .env("GUFF_CACHE", &cache_dir)
            .output()
            .expect("spawn guff run");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(guff_lint::EXIT_RUN_FAILURE),
            "{pattern}\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert!(stdout.is_empty(), "{pattern}: a failed run prints no issue:\n{stdout}");
        assert_eq!(stderr, WANT_STDERR, "{pattern}");
    }

    // Fixed, the same cache reports both linters' findings.
    std::fs::write(
        module.join("brk/brk.go"),
        "package brk\n\n//sumtype:decl\ntype T interface{ t() }\n\ntype A struct{}\n\nfunc (A) t() {}\n",
    )
    .unwrap();
    let out = Command::new(bin())
        .args(["run", "-c"])
        .arg(&cfg)
        .arg("./...")
        .current_dir(&module)
        .env("GUFF_CACHE", &cache_dir)
        .output()
        .expect("spawn guff run");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "stdout:\n{stdout}");
    assert!(stdout.contains("missing cases for A (gochecksumtype)"), "{stdout}");
    assert!(stdout.contains("(govet)"), "{stdout}");
}

/// A `godebug` line `cmd/go` refuses fails `go list` before any package is
/// loaded (`modload.CheckGodebug` / `x/mod`'s parse), go/packages returns
/// that as an error, and golangci-lint 2.15.0 ends the run: nothing on
/// stdout, one `level=error` line, exit 3. Each `want` below is the stderr
/// golangci-lint printed for the same tree with go1.27.1 (only `default=`
/// names the toolchain, so that one is checked up to the version).
///
/// The native lister cannot see the line it does not validate, so before
/// this the run linted as if go.mod were fine. The accepted shapes must
/// still lint: `default=go1.21` and `panicnil=1` are both valid.
#[test]
fn cli_run_fails_on_an_invalid_godebug_line() {
    const PREFIX: &str = "level=error msg=\"Running error: context loading failed: failed to load \
packages: failed to load packages: failed to load with go/packages: err: exit status 1: stderr: ";
    let tmp = tempfile::TempDir::new().unwrap();
    let cache_dir = tmp.path().join("guff-cache");
    let main_go = "package main\n\nfunc main() {}\n";
    // (name, go.mod godebug part, go.work, run dir, want stderr after PREFIX)
    let cases: &[(&str, &str, Option<&str>, &str, &str)] = &[
        ("unknown", "godebug foo=1\n", None, ".",
         "go: error loading go.mod:\\ngo.mod:5: unknown godebug \\\"foo\\\"\\n\"\n"),
        ("block", "godebug (\n\tpanicnil=1\n\tfoo=2\n)\n", None, ".",
         "go: error loading go.mod:\\ngo.mod:7: unknown godebug \\\"foo\\\"\\n\"\n"),
        ("two", "godebug foo=1\ngodebug bar=2\n", None, ".",
         "go: error loading go.mod:\\ngo.mod:5: unknown godebug \\\"foo\\\"\\n\
go: error loading go.mod:\\ngo.mod:6: unknown godebug \\\"bar\\\"\\n\"\n"),
        ("usage", "godebug panicnil\n", None, ".",
         "go: errors parsing go.mod:\\ngo.mod:5: usage: godebug key=value\\n\"\n"),
        ("subdir", "godebug foo=1\n", None, "sub",
         "go: error loading go.mod:\\n../go.mod:5: unknown godebug \\\"foo\\\"\\n\"\n"),
        ("gowork", "", Some("go 1.27\n\nuse .\n\ngodebug foo=1\n"), ".",
         "go: error loading go.work:\\ngo.work:5: unknown godebug \\\"foo\\\"\\n\"\n"),
        ("tab", "godebug\tfoo=1\n", None, ".",
         "go: error loading go.mod:\\ngo.mod:5: unknown godebug \\\"foo\\\"\\n\"\n"),
        ("block-verb", "godebug (\n\tgodebug panicnil=1\n)\n", None, ".",
         "go: errors parsing go.mod:\\ngo.mod:6:2: usage: godebug key=value\\n\"\n"),
        // In workspace mode go.mod's entries are not checked, but parsed.
        ("gowork-gomod", "godebug panicnil\n", Some("go 1.27\n\nuse .\n"), ".",
         "go: cannot load module . listed in go.work file: errors parsing go.mod:\\n\
go.mod:5: usage: godebug key=value\\n\"\n"),
        ("too-new", "godebug default=go1.999\n", None, ".",
         "go: error loading go.mod:\\ngo.mod:5: default=go1.999 too new (toolchain is go"),
    ];
    for (name, godebug, gowork, run_dir, want) in cases {
        let module = tmp.path().join(name);
        std::fs::create_dir_all(module.join("sub")).unwrap();
        std::fs::write(
            module.join("go.mod"),
            format!("module example.com/m\n\ngo 1.24\n\n{godebug}"),
        )
        .unwrap();
        if let Some(w) = gowork {
            std::fs::write(module.join("go.work"), w).unwrap();
        }
        std::fs::write(module.join("main.go"), main_go).unwrap();
        std::fs::write(module.join("sub/sub.go"), "package sub\n").unwrap();
        let out = Command::new(bin())
            .args(["run", "--no-config", "./..."])
            .current_dir(module.join(run_dir))
            .env("GUFF_CACHE", &cache_dir)
            .env_remove("GOWORK")
            .env_remove("GOFLAGS")
            .output()
            .expect("spawn guff run");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = slash(&String::from_utf8_lossy(&out.stderr));
        assert_eq!(
            out.status.code(),
            Some(guff_lint::EXIT_RUN_FAILURE),
            "{name}\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert!(stdout.is_empty(), "{name}: a failed run prints no issue:\n{stdout}");
        assert!(
            stderr.starts_with(&format!("{PREFIX}{want}")),
            "{name}: stderr:\n{stderr}"
        );
    }

    // Valid entries keep the native listing and lint normally.
    let module = tmp.path().join("ok");
    std::fs::create_dir_all(&module).unwrap();
    std::fs::write(
        module.join("go.mod"),
        "module example.com/m\n\ngo 1.24\n\ngodebug default=go1.21\n\ngodebug (\n\tpanicnil=1\n)\n",
    )
    .unwrap();
    std::fs::write(
        module.join("main.go"),
        "package main\n\nimport \"fmt\"\n\nfunc main() { fmt.Printf(\"%d\\n\", \"x\") }\n",
    )
    .unwrap();
    let out = Command::new(bin())
        .args(["run", "--no-config", "./..."])
        .current_dir(&module)
        .env("GUFF_CACHE", &cache_dir)
        .env_remove("GOWORK")
        .output()
        .expect("spawn guff run");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("(govet)"), "{stdout}");
}

/// A workspace that was linted, and then has a wrong line in `go.work.sum` or in
/// the `go.sum` of any of its modules: the listing that was kept does not hold
/// any longer. golangci-lint 2.16.0 ends with exit code 5 too. Which sums are
/// wrong is in `guff-golist/tests/gosum.rs`.
#[test]
fn cli_run_notices_a_wrong_sum_in_a_workspace() {
    const SUM: &str = "ex.com/d v1.0.0 h1:n4bQgYhMfWWaL+qgxVrQFaO/TxsrC4Is0V1sFbDwCgg=\n\
ex.com/d v1.0.0/go.mod h1:+XzRKL5DdaYRXTiVQo5Rl8f+QPr0NB6TY5CRyQnVbD0=\n";
    let tmp = tempfile::TempDir::new().unwrap();
    // The last two are for `go list` to read, whatever the route.
    for (route, native, work, uses) in [
        ("native", "1", "go.work", "./a\n\t./b"),
        ("go list", "off", "go.work", "./a\n\t./b"),
        ("quoted", "1", "go.work", "\"./a\"\n\t\"./b\""),
        ("GOWORK", "1", "w/go.work", "../a\n\t../b"),
    ] {
        for (at, broken) in [
            ("go.work.sum", SUM.replace("h1:n4", "h1:n5")),
            ("a/go.sum", SUM.replace("h1:n4", "h1:n5")),
            ("b/go.sum", SUM.replace("h1:+X", "h1:+Y")),
            ("b/go.sum", format!("<<<<<<< HEAD\n{SUM}")),
        ] {
            let what = format!("{route}, {at}: {broken}");
            let at = if at == "go.work.sum" { format!("{work}.sum") } else { at.to_string() };
            let root = tempfile::TempDir::new_in(tmp.path()).unwrap();
            let write = |path: &str, text: &str| {
                let path = root.path().join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            };
            for (path, text) in [
                (work, format!("go 1.22\n\nuse (\n\t{uses}\n)\n").as_str()),
                ("a/go.mod", "module ex.com/a\n\ngo 1.22\n\nrequire ex.com/d v1.0.0\n"),
                ("a/a.go", "package a\n\nimport (\n\t\"os\"\n\n\t_ \"ex.com/d\"\n)\n\nfunc F() { os.Remove(\"x\") }\n"),
                ("a/go.sum", SUM),
                ("b/go.mod", "module ex.com/b\n\ngo 1.22\n"),
                ("b/b.go", "package b\n"),
                ("cache/ex.com/d@v1.0.0/d.go", "package d\n"),
                ("cache/ex.com/d@v1.0.0/go.mod", "module ex.com/d\n"),
                ("cache/cache/download/ex.com/d/@v/v1.0.0.info", "{\"Version\":\"v1.0.0\"}"),
                ("cache/cache/download/ex.com/d/@v/v1.0.0.mod", "module ex.com/d\n"),
                ("cache/cache/download/ex.com/d/@v/v1.0.0.ziphash", "h1:n4bQgYhMfWWaL+qgxVrQFaO/TxsrC4Is0V1sFbDwCgg="),
            ] {
                write(path, text);
            }
            let run = || {
                let mut command = Command::new(bin());
                command.env_remove("GOWORK");
                if route == "GOWORK" {
                    // The working directory has no link in it either (macOS's /var).
                    let root = if cfg!(unix) { root.path().canonicalize().unwrap() } else { root.path().into() };
                    command.env("GOWORK", root.join(work));
                }
                let out = command
                    .args(["run", "--no-config", "./..."])
                    .current_dir(root.path().join("a"))
                    .env("GUFF_CACHE", root.path().join("guff-cache"))
                    .env("GUFF_NATIVE_LIST", native)
                    .env("GOMODCACHE", root.path().join("cache"))
                    .env("GOPROXY", "off")
                    .env("GONOSUMDB", "ex.com/*")
                    .env_remove("GOFLAGS")
                    .output()
                    .expect("spawn guff run");
                let text = [out.stdout, out.stderr].map(|o| String::from_utf8_lossy(&o).into_owned());
                (out.status.code(), text.concat())
            };
            for _ in 0..2 {
                let (code, text) = run();
                assert_eq!(code, Some(1), "{what}\n{text}");
                assert!(text.contains("(errcheck)"), "{what}\n{text}");
            }
            write(&at, &broken);
            let (code, text) = run();
            assert_eq!(code, Some(guff_lint::EXIT_NO_GO_FILES), "{what}\n{text}");
            assert!(!text.contains("(errcheck)"), "{what}\n{text}");
        }
    }
}

/// `go.mod` and `go.work` files, and settings, that `go list` refuses before it
/// looks at a package. golangci-lint 2.16.0 (go1.27.5) ends the run with exit 3
/// and nothing on stdout, whichever linters are on; each `want` is what it
/// prints after the prefix. guff's own listing used to read past them and lint
/// as if nothing were wrong.
///
/// Two shapes depend on the linters: go/packages turns `no such file or
/// directory` into a package error, exit 7, in a load that wants no types.
#[test]
fn cli_run_fails_when_go_does_not_load_the_module() {
    const PREFIX: &str = "level=error msg=\"Running error: context loading failed: failed to load \
packages: failed to load packages: failed to load with go/packages: err: exit status ";
    const HEAD: &str = "module example.com/m\n\ngo 1.24\n";
    const WORK: &str = "go 1.24\n\nuse .\n";
    type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], &'a [(&'a str, &'a str)], &'a str);
    let with = |more: &str| format!("{HEAD}\n{more}\n");
    let (unknown, unclosed, block) = (with("frobnicate x"), with("retract [v1.0.0"), with("frobnicate (\n\tx\n)"));
    let (twice, no_version, major) =
        (with("go 1.23"), with("require example.com/gone"), with("require example.com/gone v2.0.0"));
    let (replace, retract, tool) =
        (with("replace example.com/gone => nodir"), with("retract v2.0.0"), with("tool"));
    let duplicate = with("require example.com/gone v1.0.0\nrequire example.com/gone v1.1.0");
    let (work_unknown, work_missing) = (format!("{WORK}\nfrob x\n"), format!("{WORK}use ./nodir\n"));
    let cases: &[Case] = &[
        ("unknown directive", &[("go.mod", &unknown)], &[],
         "1: stderr: go: errors parsing go.mod:\\ngo.mod:5: unknown directive: frobnicate\\n"),
        ("unknown block", &[("go.mod", &block)], &[],
         "1: stderr: go: errors parsing go.mod:\\ngo.mod:5: unknown block type: frobnicate\\n"),
        ("no module", &[("go.mod", "go 1.24\n")], &[],
         "1: stderr: go: error reading go.mod: missing module declaration. To specify the module path:\\n\\t\
go mod edit -module=example.com/mod\\n"),
        ("go twice", &[("go.mod", &twice)], &[],
         "1: stderr: go: errors parsing go.mod:\\ngo.mod:5: repeated go statement\\n"),
        ("go version", &[("go.mod", "module example.com/m\n\ngo 1.24.x\n")], &[],
         "1: stderr: go: errors parsing go.mod:\\ngo.mod:3: invalid go version '1.24.x': must match format 1.23.0\\n"),
        ("module path", &[("go.mod", "module example.com/m@v1\n\ngo 1.24\n")], &[],
         "1: stderr: go: malformed module path \\\"example.com/m@v1\\\": invalid char '@'\\n"),
        ("require", &[("go.mod", &no_version)], &[],
         "1: stderr: go: errors parsing go.mod:\\ngo.mod:5: usage: require module/path v1.2.3\\n"),
        ("require major", &[("go.mod", &major)], &[],
         "1: stderr: go: errors parsing go.mod:\\ngo.mod:5: require example.com/gone: version \\\"v2.0.0\\\" \
invalid: should be v0 or v1, not v2\\n"),
        ("require twice", &[("go.mod", &duplicate)], &[],
         "1: stderr: go: updates to go.mod needed; to update it:\\n\\tgo mod tidy\\n"),
        ("replace", &[("go.mod", &replace)], &[],
         "1: stderr: go: errors parsing go.mod:\\ngo.mod:5: replacement module without version must be directory \
path (rooted or starting with . or ..)\\n"),
        ("retract", &[("go.mod", &unclosed)], &[],
         "1: stderr: go: errors parsing go.mod:\\ngo.mod:5: expected ',' after version\\n"),
        ("retract major", &[("go.mod", &retract)], &[],
         "1: stderr: go: errors parsing go.mod:\\ngo.mod:5: retract example.com/m: version \\\"v2.0.0\\\" invalid: \
should be v0 or v1, not v2\\n"),
        ("tool", &[("go.mod", &tool)], &[],
         "1: stderr: go: errors parsing go.mod:\\ngo.mod:5: tool directive expects exactly one argument\\n"),
        ("go.work directive", &[("go.mod", HEAD), ("go.work", &work_unknown)], &[],
         "1: stderr: go: errors parsing go.work:\\ngo.work:5: unknown directive: frob\\n"),
        ("go.work's go.mod", &[("go.mod", &unknown), ("go.work", WORK)], &[],
         "1: stderr: go: cannot load module . listed in go.work file: errors parsing go.mod:\\n\
go.mod:5: unknown directive: frobnicate\\n"),
        ("go.work too old", &[("go.mod", HEAD), ("go.work", "go 1.21\n\nuse .\n")], &[],
         "1: stderr: go: module . listed in go.work file requires go >= 1.24, but go.work lists go 1.21; \
to download and use go 1.24:\\n\\tgo work use\\n"),
        ("GOFLAGS", &[("go.mod", HEAD)], &[("GOFLAGS", "bogus")],
         "1: stderr: go: parsing $GOFLAGS: non-flag \\\"bogus\\\"\\n"),
        ("GOFLAGS -mod", &[("go.mod", HEAD)], &[("GOFLAGS", "-mod=bogus")],
         "1: stderr: -mod=bogus not supported (can be '', 'mod', 'readonly', or 'vendor')\\n"),
        ("GOTOOLCHAIN", &[("go.mod", HEAD)], &[("GOTOOLCHAIN", "bogus")],
         "1: stderr: go: invalid GOTOOLCHAIN \\\"bogus\\\"\\n"),
        ("GO111MODULE", &[("go.mod", HEAD)], &[("GO111MODULE", "bogus")],
         "1: stderr: go: unknown environment setting GO111MODULE=bogus\\n"),
        // The rest is what `misspell` alone makes of it, below.
        ("go.work's directory", &[("go.mod", HEAD), ("go.work", &work_missing)], &[],
         "1: stderr: go: cannot load module nodir listed in go.work file: open nodir/go.mod: no such file or directory\\n"),
    ];
    // `go` prints the system's own words for a path whose directory is missing.
    let system = |want: &str| {
        if cfg!(windows) {
            want.replace("no such file or directory", "The system cannot find the path specified.")
        } else {
            want.to_string()
        }
    };
    let tmp = tempfile::TempDir::new().unwrap();
    let cache_dir = tmp.path().join("guff-cache");
    let run = |dir: &std::path::Path, linter: &str, env: &[(&str, &str)]| {
        let mut cmd = Command::new(bin());
        cmd.args(["run", "--no-config", "--default=none", "-E", linter, "./..."]).current_dir(dir);
        for var in ["GOFLAGS", "GOWORK", "GO111MODULE", "GOEXPERIMENT"] {
            cmd.env_remove(var);
        }
        cmd.env("GUFF_CACHE", &cache_dir).env("GOTOOLCHAIN", "local").env("GOPROXY", "off");
        let out = cmd.envs(env.iter().copied()).output().expect("spawn guff run");
        let text = |b: &[u8]| slash(&String::from_utf8_lossy(b));
        (out.status.code(), text(&out.stdout), text(&out.stderr))
    };
    for (i, (name, files, env, want)) in cases.iter().enumerate() {
        let dir = tmp.path().join(format!("m{i}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.go"), "package main\n\n// recieve\nfunc main() {}\n").unwrap();
        // First a module that loads: its listing must not answer for the next.
        std::fs::write(dir.join("go.mod"), HEAD).unwrap();
        assert_eq!(run(&dir, "misspell", &[]).0, Some(1), "{name}: before");
        for (file, text) in *files {
            std::fs::write(dir.join(file), text).unwrap();
        }
        let failure = (Some(guff_lint::EXIT_RUN_FAILURE), String::new(), format!("{PREFIX}{}\"\n", system(want)));
        assert_eq!(run(&dir, "govet", env), failure, "{name}: govet");
        if *name == "go.work's directory" {
            let (code, _, stderr) = run(&dir, "misspell", env);
            assert_eq!(code, Some(7), "{name}: misspell\n{stderr}");
            assert!(stderr.starts_with("level=error msg=\"[linters_context] typechecking error: go: cannot load"), "{stderr}");
        } else {
            assert_eq!(run(&dir, "misspell", env), failure, "{name}: misspell");
        }
    }
}

/// A package that fails to list fails the roots that import it: golangci-lint
/// type-checks each root with an importer returning the dependency's first
/// error, and go/types prints `could not import P (…)` at the path literal,
/// nested through non-root packages. Each `want` is golangci-lint 2.15.0's
/// stdout for the same tree and patterns with go1.27.1 (the `compile-*`
/// cases, a dependency that lists but does not compile: 2.16.0 / go1.27.5)
/// (crates/guff-golist/tests/testdata/importfail/README.md has the golden
/// cases; these are the shapes a golden case cannot carry — the pattern is
/// not `./...`, or the root is ill-typed in guff too).
#[test]
fn cli_run_reports_a_failing_dependency_on_its_importer() {
    let tmp = tempfile::TempDir::new().unwrap();
    // `/var/folders` is a symlink on macOS: lint from the resolved path, as a
    // user's shell would print it, so `go list` and the native lister agree.
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let cache_dir = root.join("guff-cache");
    let config = "version: \"2\"\nlinters:\n  default: none\n  enable: [staticcheck, errcheck]\n\
issues:\n  max-same-issues: 0\n  uniq-by-line: false\n";
    let bad_a = ("a/a.go", "//go:debug foo=1\npackage a\n\nfunc F() {}\n");
    let chain: &[(&str, &str)] = &[
        bad_a,
        ("b/b.go", "package b\n\nimport \"example.com/m/a\"\n\nfunc H() { a.F() }\n"),
        ("r/r.go", "package r\n\nimport \"example.com/m/b\"\n\nfunc G() { b.H() }\n"),
    ];
    let two_roots: &[(&str, &str)] = &[
        bad_a,
        ("r/r.go", "package r\n\nimport \"example.com/m/a\"\n\nfunc G() { a.F() }\n"),
        ("q/q.go", "package q\n\nimport \"example.com/m/a\"\n\nfunc G() { a.F() }\n"),
    ];
    let test_only: &[(&str, &str)] = &[
        bad_a,
        ("r/r.go", "package r\n\nfunc G() {}\n"),
        ("r/r_test.go", "package r\n\nimport (\n\t\"testing\"\n\n\t\"example.com/m/a\"\n)\n\n\
func TestX(t *testing.T) { a.F() }\n"),
    ];
    let missing: &[(&str, &str)] = &[(
        "r/r.go",
        "package r\n\nimport \"example.com/m/nope\"\n\nfunc G() { nope.F() }\n",
    )];
    let cycle: &[(&str, &str)] = &[
        ("a/a.go", "package a\n\nimport _ \"example.com/m/c\"\n"),
        ("c/c.go", "package c\n\nimport _ \"example.com/m/a\"\n"),
        ("r/r.go", "package r\n\nimport _ \"example.com/m/a\"\n"),
    ];
    // `r`'s own invalid directive is withdrawn (its dependency failed first),
    // so it gets `could not import`.
    let own_directive: &[(&str, &str)] = &[
        bad_a,
        ("r/r.go", "//go:debug bar=1\npackage r\n\nimport \"example.com/m/a\"\n\nfunc G() { a.F() }\n"),
    ];
    // `r` has its own load error: `loadFromSource` never type-checks it.
    let own_embed: &[(&str, &str)] = &[
        bad_a,
        ("r/r.go", "package r\n\nimport (\n\t_ \"embed\"\n\n\t\"example.com/m/a\"\n)\n\n\
//go:embed missing.txt\nvar S string\n\nfunc G() { a.F() }\n"),
    ];
    // Packages that list but do not compile (issue #351): `go list -export`
    // compiles every dependency, so its compiler report is `Errors[0]`.
    let broken_a = ("a/a.go", "package a\n\nfunc F() int { return \"s\" }\n");
    let good_b = ("b/b.go", "package b\n\nimport \"example.com/m/a\"\n\nfunc H() { a.F() }\n");
    let broken_b = (
        "b/b.go",
        "package b\n\nimport \"example.com/m/a\"\n\nfunc H() { a.F(); var x string = 1; _ = x }\n",
    );
    let r_on_b = ("r/r.go", "package r\n\nimport \"example.com/m/b\"\n\nfunc G() { b.H() }\n");
    let compile_chain: &[(&str, &str)] = &[broken_a, good_b, r_on_b];
    // `b` is not built at all once `a` fails: only `a`'s report shows.
    let compile_both: &[(&str, &str)] = &[broken_a, broken_b, r_on_b];
    let compile_middle: &[(&str, &str)] =
        &[("a/a.go", "package a\n\nfunc F() int { return 1 }\n"), broken_b, r_on_b];
    // `b` is no root and is not built either: what is wrong with it is not
    // said on `r`. Five runs of golangci-lint out of five.
    let unbuilt_body: &[(&str, &str)] = &[
        broken_a,
        ("b/b.go", "package b\n\nimport \"example.com/m/a\"\n\nfunc H() { a.F() }\n\nfunc own()\n"),
        r_on_b,
    ];
    let unbuilt_directive: &[(&str, &str)] = &[
        broken_a,
        ("b/b.go", "//go:debug foo=1\npackage b\n\nimport \"example.com/m/a\"\n\nfunc H() { a.F() }\n"),
        r_on_b,
    ];
    const A_COMPILE: &str = "# example.com/m/a\na/a.go:3:23: cannot use \"s\" (untyped string constant) as \
int value in return statement";
    const A_ERR: &str = "# example.com/m/a\na/a.go:1:1: invalid //go:debug: unknown //go:debug setting \"foo\"";
    let a_import = |file: &str, line: &str, src: &str, caret: &str| {
        format!("{file}:{line}: could not import example.com/m/a (-: {A_ERR}) (typecheck)\n{src}\n{caret}^\n")
    };
    let a_alone = format!("a/a.go:1: : {A_COMPILE} (typecheck)\npackage a\n");
    // (name, files, patterns, want stdout)
    let cases: Vec<(&str, &[(&str, &str)], &[&str], String)> = vec![
        ("chain", chain, &["./r/..."], format!(
            "r/r.go:3:8: could not import example.com/m/b (b/b.go:3:8: could not import \
example.com/m/a (-: {A_ERR})) (typecheck)\nimport \"example.com/m/b\"\n       ^\n")),
        // `a` is a root: its failed actions cancel the run before `r` (and
        // `b`) are analyzed, so only its own error prints.
        ("chain-all", chain, &["./..."], format!("a/a.go:1: : {A_ERR} (typecheck)\n//go:debug foo=1\n")),
        // `b` is a root and fails on `a`: `r` is cancelled.
        ("chain-b", chain, &["./r/...", "./b/..."],
         a_import("b/b.go", "3:8", "import \"example.com/m/a\"", "       ")),
        ("two-roots", two_roots, &["./r/...", "./q/..."], format!("{}{}",
            a_import("q/q.go", "3:8", "import \"example.com/m/a\"", "       "),
            a_import("r/r.go", "3:8", "import \"example.com/m/a\"", "       "))),
        ("test-only", test_only, &["./r/..."],
         a_import("r/r_test.go", "6:2", "\t\"example.com/m/a\"", "\t")),
        ("own-directive", own_directive, &["./r/..."],
         a_import("r/r.go", "4:8", "import \"example.com/m/a\"", "       ")),
        ("own-embed", own_embed, &["./r/..."], "r/r.go:9:12: pattern missing.txt: no matching files \
found (typecheck)\n//go:embed missing.txt\n           ^\n".to_string()),
        ("missing", missing, &["./r/..."], "r/r.go:3:8: could not import example.com/m/nope \
(r/r.go:3:8: no required module provides package example.com/m/nope; to add it:\n\tgo get \
example.com/m/nope) (typecheck)\nimport \"example.com/m/nope\"\n       ^\n".to_string()),
        ("cycle", cycle, &["./r/..."], "r/r.go:3:10: could not import example.com/m/a (-: import \
cycle not allowed: import stack: [example.com/m/r example.com/m/a example.com/m/c \
example.com/m/a]) (typecheck)\nimport _ \"example.com/m/a\"\n         ^\n".to_string()),
        ("compile-chain", compile_chain, &["./r/..."], format!(
            "r/r.go:3:8: could not import example.com/m/b (b/b.go:3:8: could not import \
example.com/m/a (-: {A_COMPILE})) (typecheck)\nimport \"example.com/m/b\"\n       ^\n")),
        ("compile-both", compile_both, &["./r/..."], format!(
            "r/r.go:3:8: could not import example.com/m/b (b/b.go:3:8: could not import \
example.com/m/a (-: {A_COMPILE})) (typecheck)\nimport \"example.com/m/b\"\n       ^\n")),
        ("compile-middle", compile_middle, &["./r/..."], "r/r.go:3:8: could not import example.com/m/b \
(-: # example.com/m/b\nb/b.go:5:34: cannot use 1 (untyped int constant) as string value in variable \
declaration) (typecheck)\nimport \"example.com/m/b\"\n       ^\n".to_string()),
        ("unbuilt-body", unbuilt_body, &["./a/...", "./r/..."], a_alone.clone()),
        ("unbuilt-type", compile_both, &["./a/...", "./r/..."], a_alone.clone()),
        ("unbuilt-directive", unbuilt_directive, &["./a/...", "./r/..."], a_alone),
    ];
    let lint = |module: &std::path::Path, config: &str, patterns: &[&str]| {
        std::fs::write(module.join(".golangci.yml"), config).unwrap();
        Command::new(bin())
            .arg("run")
            .args(patterns)
            .current_dir(module)
            .env("GUFF_CACHE", &cache_dir)
            .env("PWD", module)
            .env_remove("GOWORK")
            .env_remove("GOFLAGS")
            .output()
            .expect("spawn guff run")
    };
    let write_module = |name: &str, files: &[(&str, &str)]| {
        let module = root.join(name);
        for (path, src) in files {
            let path = module.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, src).unwrap();
        }
        std::fs::write(module.join("go.mod"), "module example.com/m\n\ngo 1.22\n").unwrap();
        module
    };
    for (name, files, patterns, want) in &cases {
        let module = write_module(name, files);
        let out = lint(&module, config, patterns);
        let module_prefix = slash(&module.to_string_lossy());
        let module_prefix = module_prefix
            .strip_prefix("//?/")
            .or_else(|| module_prefix.strip_prefix("/?/"))
            .unwrap_or(&module_prefix);
        let mut stdout = slash(&String::from_utf8_lossy(&out.stdout))
            .replace(&format!("{module_prefix}/"), "");
        if cfg!(windows) {
            // `PathShortener` cuts `wd + "/"`, then `wd`, whatever the system's
            // separator is: `C:\m\b\b.go` in a message becomes `\b\b.go`.
            stdout = stdout.replace("(/b/b.go:", "(b/b.go:").replace("(/r/r.go:", "(r/r.go:");
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{name}\nstdout:\n{stdout}\nstderr:\n{stderr}");
        // `output.show-stats` (default true) follows the report.
        let n = want.matches(" (typecheck)\n").count();
        let want = format!("{want}{n} issues:\n* typecheck: {n}\n");
        assert_eq!(stdout, want, "{name}\nstderr:\n{stderr}");
    }

    // A syntax-only run is never type-checked upstream: no `could not import`,
    // and revive's own findings stay.
    let module = write_module("syntax-only", chain);
    let revive = "version: \"2\"\nlinters:\n  default: none\n  enable: [revive]\n";
    let out = lint(&module, revive, &["./r/..."]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(!stdout.contains("(typecheck)"), "{stdout}");
    assert!(stdout.contains("(revive)"), "{stdout}");
}

/// What imports a package made of test files only does not build, and says so
/// where golangci-lint 2.16.0 does. The `./...` shapes are golden cases
/// (`typecheck-import-test-only*`); these depend on which packages are named.
/// Each answer is the same five times out of five upstream, but for `ring`,
/// where it leaves out one of the two lines at times.
#[cfg(unix)]
#[test]
fn cli_run_reports_an_import_of_a_package_with_tests_only() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let write = |name: &str, files: &[(&str, &str)]| {
        let module = root.join(name);
        for (path, src) in files {
            let path = module.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, src).unwrap();
        }
        std::fs::write(module.join("go.mod"), "module example.com/m\n\ngo 1.22\n").unwrap();
        module
    };
    let main = write("main", &[
        ("u/u_test.go", "package u\n"),
        ("t/t_test.go", "package t\n\nimport _ \"example.com/m/u\"\n"),
        ("r/r.go", "package r\n\nimport _ \"example.com/m/t\"\n"),
        // No variant of `x` is built, so the package itself is the root.
        ("x/x_test.go", "package x_test\n"),
        ("v/v.go", "package v\n\nimport _ \"example.com/m/x\"\n"),
        ("syn/s.go", "package syn\n\nimport _ \"example.com/m/u\"\n\nfunc F( {\n"),
        ("onsyn/o.go", "package onsyn\n\nimport _ \"example.com/m/syn\"\n"),
        ("synx/s.go", "package synx\n\nimport _ \"example.com/m/x\"\n\nfunc F( {\n"),
        // The build of `sw` has the Go file SWIG writes; `swoff` has no such source left.
        ("sw/sw.swig", "%module sw\n"),
        ("sw/sw_test.go", "package sw_test\n"),
        ("onsw/o.go", "package onsw\n\nimport _ \"example.com/m/sw\"\n"),
        ("dbgsw/o.go", "//go:debug nosuch=1\npackage main\n\nimport _ \"example.com/m/sw\"\n\nfunc main() {}\n"),
        ("swoff/sw.swigcxx", "//go:build ignore\n\n%module swoff\n"),
        ("swoff/sw_test.go", "package swoff\n"),
        ("onswoff/o.go", "package onswoff\n\nimport _ \"example.com/m/swoff\"\n"),
    ]);
    let ring = write("ring", &[
        ("t/t_test.go", "package t\n\nimport _ \"example.com/m/a\"\n"),
        ("a/a.go", "package a\n\nimport _ \"example.com/m/b\"\n"),
        ("b/b.go", "package b\n\nimport _ \"example.com/m/t\"\n"),
    ]);
    let t = "could not import example.com/m/t (-: no non-test Go files in t) (typecheck)";
    let r_on_t = format!("r/r.go:3:10: {t}");
    let t_on_u = "t/t_test.go:3:10: could not import example.com/m/u (-: no non-test Go files in u) (typecheck)";
    let v_on_x = "v/v.go:3:10: could not import example.com/m/x (-: no non-test Go files in x) (typecheck)";
    let x_log = format!(
        "level=error msg=\"[linters_context] typechecking error: no non-test Go files in {}/x\"\n",
        main.display()
    );
    let b_on_t = format!("b/b.go:3:10: {t}");
    let t_cycle = "t/t_test.go:1: : import cycle not allowed in test: import stack: [example.com/m/t \
example.com/m/a example.com/m/b example.com/m/t] (typecheck)";
    // (module, args, exit code, issue lines, stderr)
    type Case<'a> = (&'a std::path::Path, &'a [&'a str], i32, Vec<&'a str>, &'a str);
    let cases: Vec<Case> = vec![
        (&main, &["./r"], 1, vec![&r_on_t], ""),
        // `t [t.test]` fails too, and is not what `r` imports.
        (&main, &["./r", "./t"], 1, vec![&r_on_t, t_on_u], ""),
        (&main, &["./v"], 1, vec![v_on_x], ""),
        (&main, &["--tests=false", "./v"], 1, vec![v_on_x], ""),
        // As a root it has the error itself, and cancels what imports it.
        (&main, &["./v", "./x"], 7, vec![], &x_log),
        // Imported by nothing, it is not built.
        (&main, &["./x"], 0, vec![], ""),
        // Not type-checked: it does not parse.
        (&main, &["./syn"], 1, vec!["syn/s.go:5:9: expected ')', found '{' (typecheck)"], ""),
        (&main, &["./onsyn"], 1, vec!["onsyn/o.go:3:10: could not import example.com/m/syn (syn/s.go:5:9: \
expected ')', found '{') (typecheck)"], ""),
        // `x` cancels a root with an error of its own too.
        (&main, &["./synx", "./x"], 7, vec![], &x_log),
        (&main, &["./onsw"], 0, vec![], ""),
        (&main, &["./onsw", "./sw"], 0, vec![], ""),
        (&main, &["--tests=false", "./onsw", "./sw"], 0, vec![], ""),
        (&main, &["./dbgsw"], 1, vec!["dbgsw/o.go:1:1: invalid //go:debug: unknown //go:debug setting \"nosuch\" \
(typecheck)"], ""),
        (&main, &["./onswoff"], 1, vec!["onswoff/o.go:3:10: could not import example.com/m/swoff (-: no non-test \
Go files in swoff) (typecheck)"], ""),
        (&ring, &["./..."], 1, vec![&b_on_t, t_cycle], ""),
    ];
    for (module, args, code, want, stderr_want) in &cases {
        // The second run is answered from the cache.
        for run in ["cold", "warm"] {
            let out = Command::new(bin())
                .args(["run", "--no-config", "--default=none", "-E", "govet"])
                .args(*args)
                .current_dir(module)
                .env("PWD", module)
                .env("GUFF_CACHE", root.join("guff-cache"))
                // SWIG sources count with cgo only.
                .env("CGO_ENABLED", "1")
                .env_remove("GOWORK")
                .env_remove("GOFLAGS")
                .output()
                .expect("spawn guff run");
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let got: Vec<&str> = stdout.lines().filter(|l| l.ends_with("(typecheck)")).collect();
            assert_eq!(&got, want, "{run} {args:?}\nstdout:\n{stdout}\nstderr:\n{stderr}");
            assert_eq!(out.status.code(), Some(*code), "{run} {args:?}\nstdout:\n{stdout}\nstderr:\n{stderr}");
            assert_eq!(&stderr, stderr_want, "{run} {args:?}");
        }
    }
}

/// A checkout reached through a symlink prints the paths golangci-lint does.
///
/// `go list` reports directories under `$PWD` (the logical path), and the
/// config directory — `relative-path-mode: cfg`, the default — is
/// `filepath.Abs` of it, logical too. The native lister used the canonical
/// path, so every issue printed as `../../real/main.go` (on macOS, where the
/// temp dir is itself a link, as `../../../../private/var/...`).
#[cfg(unix)]
#[test]
fn cli_run_under_a_symlinked_directory_prints_paths_like_golangci() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cache_dir = tmp.path().join("guff-cache");
    let real = tmp.path().join("real");
    std::fs::create_dir_all(real.join("sub")).unwrap();
    std::fs::write(real.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
    let body = "package main\n\nfunc main() {\n\tx := 1\n\tx = 2\n\t_ = x\n}\n";
    std::fs::write(real.join("main.go"), body).unwrap();
    std::fs::write(
        real.join("sub/s.go"),
        "package sub\n\nfunc F() int {\n\tx := 1\n\tx = 2\n\treturn x\n}\n",
    )
    .unwrap();
    let cfg = "version: \"2\"\nlinters:\n  default: none\n  enable: [ineffassign]\n";
    std::fs::write(real.join(".golangci.yml"), cfg).unwrap();
    let link = tmp.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();

    // (run dir under the link, args, want stdout issue lines)
    let cases: &[(&str, &[&str], &[&str])] = &[
        ("", &["run", "./..."], &[
            "main.go:4:2: ineffectual assignment to x (ineffassign)",
            "sub/s.go:4:2: ineffectual assignment to x (ineffassign)",
        ]),
        ("sub", &["run", "./..."], &["sub/s.go:4:2: ineffectual assignment to x (ineffassign)"]),
        ("sub", &["run", "-c", "../.golangci.yml", "../..."], &[
            "main.go:4:2: ineffectual assignment to x (ineffassign)",
            "sub/s.go:4:2: ineffectual assignment to x (ineffassign)",
        ]),
    ];
    for (dir, args, want) in cases {
        let run_dir = link.join(dir);
        let out = Command::new(bin())
            .args(*args)
            .current_dir(&run_dir)
            .env("PWD", &run_dir)
            .env("GUFF_CACHE", &cache_dir)
            .env_remove("GOWORK")
            .env_remove("GOFLAGS")
            .output()
            .expect("spawn guff run");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut got: Vec<&str> = stdout
            .lines()
            .filter(|l| l.contains("(ineffassign)"))
            .collect();
        got.sort();
        assert_eq!(
            got,
            *want,
            "{dir} {args:?}\nstdout:\n{stdout}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// With no config file anywhere up the tree, golangci-lint v2 runs as if the
/// config said only `version: "2"`: no EXC* default exclusions (EXC0001 hid
/// errcheck's `Close` / `os.Remove` / `os.Setenv` in v1) and generated files
/// judged `strict` — a header that merely says "autogenerated file … do not
/// edit" is not generated. Measured against golangci-lint 2.15.0: the five
/// findings below, the same with `--no-config` and with an empty v2 config.
#[test]
fn cli_run_without_a_config_file_uses_v2_defaults() {
    let tmp = tempfile::TempDir::new().unwrap();
    let dir = tmp.path().join("m");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
    std::fs::write(
        dir.join("a.go"),
        "package m\n\nimport (\n\t\"fmt\"\n\t\"os\"\n)\n\nfunc F() {\n\tos.Remove(\"x\")\n\tf, _ := os.Open(\"x\")\n\tdefer f.Close()\n\tfmt.Println(\"hi\")\n\tos.Setenv(\"A\", \"B\")\n\tf.Close()\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("gen.go"),
        "// This file is autogenerated file, do not edit.\n\npackage m\n\nimport \"os\"\n\nfunc H() { os.Remove(\"y\") }\n",
    )
    .unwrap();
    let empty_v2 = tmp.path().join("v2.yml");
    std::fs::write(&empty_v2, "version: \"2\"\n").unwrap();
    let cache = tmp.path().join("cache");

    let run = |extra: &[&str]| -> Vec<String> {
        let out = Command::new(bin())
            .args(["run", "--no-cache", "--issues-exit-code", "0"])
            .args(extra)
            .arg("./...")
            .current_dir(&dir)
            .env("GUFF_CACHE", &cache)
            .env_remove("GOLANGCI_LINT_CACHE")
            .output()
            .expect("spawn");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "status={:?}\nstdout={stdout}\nstderr={}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        let mut found: Vec<String> = stdout
            .lines()
            .filter(|l| l.ends_with("(errcheck)"))
            .map(|l| {
                // Only the file name: the directory part depends on the
                // path-relativity base (`-c` outside the module prints
                // `m/a.go` relative to the config's directory).
                let loc = l.split(": ").next().unwrap();
                loc.rsplit(['/', '\\']).next().unwrap().to_string()
            })
            .collect();
        found.sort();
        found
    };

    let want = ["a.go:11:15", "a.go:13:11", "a.go:14:9", "a.go:9:11", "gen.go:7:21"];
    assert_eq!(run(&[]), want, "no config file");
    assert_eq!(run(&["--no-config"]), want, "--no-config");
    assert_eq!(run(&["-c", empty_v2.to_str().unwrap()]), want, "empty v2 config");
}

/// `--no-config` only skips golangci-lint's config-file search
/// (`errConfigDisabled` in `BaseLoader`): the issues flags keep their defaults
/// (`max-issues-per-linter: 50`, `max-same-issues: 3`) and `Loader.Load` still
/// judges generated files `strict`. Measured against golangci-lint 2.15.0 on
/// this module: 3 of the 5 identical `os.Remove` texts, nothing from the
/// `Code generated … DO NOT EDIT.` file, and 50 findings in total — the same
/// as with no config file. guff used to print all 66 under `--no-config`.
#[test]
fn cli_run_no_config_keeps_upstream_issue_limits_and_generated_mode() {
    let tmp = tempfile::TempDir::new().unwrap();
    let dir = tmp.path().join("m");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
    std::fs::write(
        dir.join("a.go"),
        "package m\n\nimport \"os\"\n\nfunc A() {\n\tos.Remove(\"a\")\n\tos.Remove(\"b\")\n\tos.Remove(\"c\")\n\tos.Remove(\"d\")\n\tos.Remove(\"e\")\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("gen.go"),
        "// Code generated by hand. DO NOT EDIT.\n\npackage m\n\nimport \"os\"\n\nfunc G() { os.Remove(\"g\") }\n",
    )
    .unwrap();
    // 60 distinct texts (`x.F0` … `x.F59`): only the per-linter cap applies.
    let mut distinct = String::from("package m\n\ntype X struct{}\n\n");
    for i in 0..60 {
        distinct.push_str(&format!("func (X) F{i}() error {{ return nil }}\n"));
    }
    distinct.push_str("func Distinct(x X) {\n");
    for i in 0..60 {
        distinct.push_str(&format!("\tx.F{i}()\n"));
    }
    distinct.push_str("}\n");
    std::fs::write(dir.join("distinct.go"), distinct).unwrap();
    let cache = tmp.path().join("cache");

    let run = |extra: &[&str]| -> Vec<String> {
        let out = Command::new(bin())
            .args(["run", "--no-cache", "--issues-exit-code", "0", "--default", "none", "-E", "errcheck"])
            .args(extra)
            .arg("./...")
            .current_dir(&dir)
            .env("GUFF_CACHE", &cache)
            .env_remove("GOLANGCI_LINT_CACHE")
            .output()
            .expect("spawn");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "status={:?}\nstdout={stdout}\nstderr={}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        let mut found: Vec<String> = stdout
            .lines()
            .filter(|l| l.ends_with("(errcheck)"))
            .map(|l| {
                let loc = l.split(": ").next().unwrap();
                loc.rsplit(['/', '\\']).next().unwrap().to_string()
            })
            .collect();
        found.sort();
        found
    };

    let got = run(&["--no-config"]);
    let in_file = |f: &str| got.iter().filter(|l| l.starts_with(&format!("{f}:"))).count();
    assert_eq!(in_file("a.go"), 3, "max-same-issues 3: {got:?}");
    assert_eq!(in_file("gen.go"), 0, "generated strict: {got:?}");
    assert_eq!(got.len(), 50, "max-issues-per-linter 50: {got:?}");
    assert_eq!(got, run(&[]), "--no-config vs no config file");
}

/// golangci-lint (`BaseLoader.evaluateOptions`) refuses `--no-config` with a
/// non-empty `--config` on `run`, `fmt` and `linters`, before the path is
/// read: a missing file gets the same error. `-c ""` is no `--config`.
/// guff used to ignore `-c` and run without a config.
#[test]
fn cli_rejects_config_combined_with_no_config() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("go.mod"), "module example.com\n\ngo 1.24\n").unwrap();
    std::fs::write(tmp.path().join("a.go"), "package a\n\nfunc F() {}\n").unwrap();
    std::fs::write(tmp.path().join("x.yml"), "version: \"2\"\n").unwrap();

    const WANT: &str = "can't load config: can't parse --config option: \
                        can't combine option --config and --no-config";
    for cmd in ["run", "fmt", "linters"] {
        for cfg in ["x.yml", "missing.yml"] {
            let out = Command::new(bin())
                .args([cmd, "--no-config", "-c", cfg])
                .current_dir(tmp.path())
                .output()
                .expect("spawn guff");
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert_ne!(out.status.code(), Some(0), "{cmd} -c {cfg}: stderr={stderr}");
            assert!(stderr.contains(WANT), "{cmd} -c {cfg}: stderr={stderr}");
        }
        // `-c ""` and either flag alone still load as before.
        let alone: [&[&str]; 3] = [&["--no-config", "-c", ""], &["--no-config"], &["-c", "x.yml"]];
        for flags in alone {
            let mut args = vec![cmd];
            args.extend_from_slice(flags);
            if cmd == "run" {
                args.extend_from_slice(&["--default", "none", "-E", "errcheck"]);
            }
            let out = Command::new(bin())
                .args(&args)
                .current_dir(tmp.path())
                .output()
                .expect("spawn guff");
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert_eq!(out.status.code(), Some(0), "{args:?}: stderr={stderr}");
            assert!(!stderr.contains("can't combine"), "{args:?}: stderr={stderr}");
        }
    }

    // `-c ""` alone still discovers `.golangci.yml`, as upstream does.
    std::fs::write(
        tmp.path().join(".golangci.yml"),
        "version: \"2\"\nlinters:\n  default: none\n  enable: [misspell]\n",
    )
    .unwrap();
    let out = Command::new(bin())
        .args(["linters", "-c", ""])
        .current_dir(tmp.path())
        .output()
        .expect("spawn guff linters -c ''");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&out.stderr));
    let enabled = stdout.split("Disabled").next().unwrap();
    assert!(enabled.contains("misspell:"), "{stdout}");
    assert!(!enabled.contains("errcheck:"), "{stdout}");
}

/// golangci-lint searches for a config in `./`, then from `args[0]` up to `/`,
/// then `$HOME` (`BaseLoader.getConfigSearchPaths`), and expands `~` in `-c`.
#[test]
fn cli_discovers_config_from_the_first_argument_and_home() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().join("root");
    let home = tmp.path().join("home");
    std::fs::create_dir_all(root.join("sub/pkg")).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(root.join("go.mod"), "module example.com/x\n\ngo 1.24\n").unwrap();
    // A misspelling (misspell) and a block that gofumpt, not gofmt, rewrites.
    std::fs::write(
        root.join("sub/pkg/a.go"),
        "package pkg\n\n// F does not recieve anything.\nfunc F() {\n\n\tprintln()\n}\n",
    )
    .unwrap();
    const MISSPELL: &str = "version: \"2\"\nlinters:\n  default: none\n  enable: [misspell]\n\
                            formatters:\n  enable: [gofumpt]\n";
    const ERRCHECK: &str = "version: \"2\"\nlinters:\n  default: none\n  enable: [errcheck]\n";

    let guff = |args: &[&str], cwd: &std::path::Path| {
        let out = Command::new(bin())
            .args(args)
            .current_dir(cwd)
            .env("PWD", cwd)
            .env("HOME", &home)
            .output()
            .expect("spawn guff");
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let misspelled = |args: &[&str], cwd: &std::path::Path| {
        let (code, stdout, stderr) = guff(args, cwd);
        assert!(matches!(code, Some(0) | Some(1)), "{args:?}: {stderr}");
        stdout.contains("recieve")
    };

    // No config anywhere: v2 defaults, misspell is off, `fmt` is gofmt only.
    assert!(!misspelled(&["run", "./sub/..."], &root));
    let (code, _, stderr) = guff(&["fmt", "-d", "./sub/pkg"], &root);
    assert_eq!(code, Some(0), "{stderr}");

    // A config next to `args[0]` is found from the module root, for a
    // `dir/...` pattern and a directory alike (a file argument starts at its
    // directory too: `config_search_paths_follow_golangci`).
    std::fs::write(root.join("sub/.golangci.yml"), MISSPELL).unwrap();
    for arg in ["./sub/...", "./sub/pkg"] {
        assert!(misspelled(&["run", arg], &root), "{arg}");
    }
    // ...but not for `./...`, which starts at the working directory.
    assert!(!misspelled(&["run", "./..."], &root));
    // Only the first argument counts.
    assert!(!misspelled(&["run", "./...", "./sub/..."], &root));
    // `fmt` searches the same way: gofumpt from the `sub` config.
    let (code, stdout, stderr) = guff(&["fmt", "-d", "./sub/pkg"], &root);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stdout.contains("println"), "{stdout}");

    // A config in the working directory wins over the one next to `args[0]`.
    // (`.golangci.yml` here enables errcheck, so an unchecked error proves it was read.)
    std::fs::write(root.join(".golangci.yml"), ERRCHECK).unwrap();
    std::fs::write(
        root.join("sub/pkg/b.go"),
        "package pkg\n\nimport \"os\"\n\nfunc G() { os.Remove(\"x\") }\n",
    )
    .unwrap();
    let (code, stdout, stderr) = guff(&["run", "./sub/..."], &root);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stdout.contains("errcheck") && !stdout.contains("recieve"), "{stdout}");
    std::fs::remove_file(root.join("sub/pkg/b.go")).unwrap();
    std::fs::remove_file(root.join(".golangci.yml")).unwrap();
    std::fs::remove_file(root.join("sub/.golangci.yml")).unwrap();

    // `$HOME/.golangci.yml` is the last resort.
    std::fs::write(home.join(".golangci.yml"), MISSPELL).unwrap();
    assert!(misspelled(&["run", "./..."], &root));
    let (code, stdout, stderr) = guff(&["linters"], &root);
    assert_eq!(code, Some(0), "{stderr}");
    let enabled = stdout.split("Disabled").next().unwrap();
    assert!(enabled.contains("misspell:"), "{stdout}");

    // `-c ~/...` reads the home directory; `~user` is refused like upstream.
    std::fs::write(home.join("other.yml"), MISSPELL).unwrap();
    std::fs::remove_file(home.join(".golangci.yml")).unwrap();
    assert!(misspelled(&["run", "-c", "~/other.yml", "./..."], &root));
    for cmd in ["run", "fmt", "linters"] {
        let (code, _, stderr) = guff(&[cmd, "-c", "~nobody/x.yml"], &root);
        assert_ne!(code, Some(0), "{cmd}: {stderr}");
        assert!(
            stderr.contains(
                "can't load config: can't parse --config option: failed to expand configuration path"
            ),
            "{cmd}: {stderr}"
        );
    }
}

/// `guff run ./dir/a.go`: named `.go` files are one `command-line-arguments`
/// package of exactly those files (`load.GoFilesPackage`): the other files of
/// the directory are not read, build constraints are ignored
/// (`ctxt.UseAllFiles`), and a lone `_test.go` is linted as its test variant.
/// golangci-lint 2.15.0 (go1.27.1) reported each finding below for the same
/// tree. The native lister took `./a.go` for a directory and linted nothing;
/// the `./`-less `sub/pkg/a.go` already reached `go list` (outside the main
/// module) and is kept as a control.
///
/// A `.go` file mixed with a directory is `go list`'s `named files must be .go
/// files`, on an entry with no `ImportPath`; go/packages returns it from
/// `Load` and the run fails with exit 3. guff could not decode that entry.
#[test]
fn cli_run_lints_named_go_files_as_one_package() {
    let tmp = tempfile::TempDir::new().unwrap();
    let module = tmp.path().join("m");
    let pkg = module.join("sub/pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(module.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
    std::fs::write(
        module.join(".golangci.yml"),
        "version: \"2\"\nlinters:\n  default: none\n  enable: [govet, unused]\n\
issues:\n  max-same-issues: 0\n  max-issues-per-linter: 0\n",
    )
    .unwrap();
    for (file, tag) in [("a", ""), ("b", ""), ("c_plan9", ""), ("d", "//go:build ignore\n\n")] {
        std::fs::write(
            pkg.join(format!("{file}.go")),
            format!(
                "{tag}package pkg\n\nimport \"fmt\"\n\nfunc F{file}() {{ fmt.Printf(\"%d\\n\", \"{file}\") }}\n\n\
func unused_{file}() {{}}\n"
            ),
        )
        .unwrap();
    }
    std::fs::write(
        pkg.join("a_test.go"),
        "package pkg\n\nimport (\n\t\"fmt\"\n\t\"testing\"\n)\n\n\
func TestA(t *testing.T) { fmt.Printf(\"%d\\n\", \"t\") }\n",
    )
    .unwrap();
    let cache_dir = tmp.path().join("guff-cache");
    let abs_b = pkg.join("b.go").to_string_lossy().into_owned();
    let found = |f: &str| {
        vec![
            format!("sub/pkg/{f}.go:"),
            format!("has arg \"{f}\" of wrong type string (govet)"),
            format!("func unused_{f} is unused (unused)"),
        ]
    };
    // (args, files whose findings must appear; every other file's must not)
    let cases: &[(&[&str], &[&str])] = &[
        (&["./sub/pkg/a.go"], &["a"]),
        (&["sub/pkg/a.go"], &["a"]),
        (&["./sub/pkg/a.go", "./sub/pkg/b.go"], &["a", "b"]),
        (&[abs_b.as_str()], &["b"]),
        (&["./sub/pkg/c_plan9.go"], &["c_plan9"]),
        (&["./sub/pkg/d.go"], &["d"]),
    ];
    for (args, want) in cases {
        let out = Command::new(bin())
            .arg("run")
            .args(*args)
            .current_dir(&module)
            .env("GUFF_CACHE", &cache_dir)
            .output()
            .expect("spawn guff run");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{args:?}\nstdout:\n{stdout}\nstderr:\n{stderr}");
        for f in ["a", "b", "c_plan9", "d"] {
            for line in found(f) {
                assert_eq!(
                    stdout.contains(&line),
                    want.contains(&f),
                    "{args:?}: {line:?}\nstdout:\n{stdout}"
                );
            }
        }
        assert!(!stdout.contains("a_test.go"), "{args:?}: {stdout}");
    }

    // A lone test file: its finding, nothing from the package's other files.
    let out = Command::new(bin())
        .args(["run", "./sub/pkg/a_test.go"])
        .current_dir(&module)
        .env("GUFF_CACHE", &cache_dir)
        .output()
        .expect("spawn guff run");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "stdout:\n{stdout}");
    assert!(
        stdout.contains(
            "sub/pkg/a_test.go:8:40: printf: fmt.Printf format %d has arg \"t\" of wrong type string (govet)"
        ),
        "{stdout}"
    );
    assert!(!stdout.contains("sub/pkg/a.go"), "{stdout}");

    // A named file next to a directory, in either order.
    for args in [["./sub/pkg/b.go", "./sub/pkg"], ["./sub/pkg", "./sub/pkg/b.go"]] {
        let out = Command::new(bin())
            .arg("run")
            .args(args)
            .current_dir(&module)
            .env("GUFF_CACHE", &cache_dir)
            .output()
            .expect("spawn guff run");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(guff_lint::EXIT_RUN_FAILURE), "{args:?}\n{stderr}");
        assert!(stdout.is_empty(), "{args:?}: {stdout}");
        assert_eq!(
            stderr,
            "level=error msg=\"Running error: context loading failed: failed to load packages: \
failed to load packages: failed to load with go/packages: -: named files must be .go files: \
./sub/pkg\"\n",
            "{args:?}"
        );
    }
}

/// Path arguments the way golangci-lint's `buildArgs` hands them to
/// go/packages, and what happens to the ones `go list` cannot find.
///
/// - No argument is `./...`, not `.`: a module with no package at its root
///   is linted whole.
/// - An argument starting with neither `.` nor `/` gets `./` in front, so `q`
///   is the directory `q`, and an in-module import path is a directory that
///   is usually not there.
/// - An argument that names nothing (`./nodir`, `./nodir/...`, a missing
///   `.go` file) is a `go list -e` entry with an error and no position. It is
///   not an issue: `BuildIssuesFromIllTypedError` logs it once as
///   `[linters_context] typechecking error: …`, and a run that prints no issue
///   then exits 7 (`ErrorWasLogged`), issues found still 1.
///
/// - `go list` failing outright (`./a.go ./x/missing.go`, files in two
///   directories) is not a load failure either: `invokeGo` makes its stderr
///   the error of one `command-line-arguments` entry, logged the same way.
///
/// Every stderr line and exit code below is golangci-lint 2.15.0's
/// (go1.27.1) for the same tree. With another root, upstream's cold-cache
/// run can lose that root's findings to the run-wide cancel (a race); guff
/// keeps them, as upstream does whenever the race or its cache lets it.
#[test]
fn cli_run_builds_args_and_logs_missing_paths() {
    let tmp = tempfile::TempDir::new().unwrap();
    let module = tmp.path().join("m");
    for dir in ["p", "q"] {
        std::fs::create_dir_all(module.join(dir)).unwrap();
        std::fs::write(
            module.join(dir).join(format!("{dir}.go")),
            format!("package {dir}\n\nfunc F() error {{ return nil }}\n\nfunc G() {{ F() }}\n"),
        )
        .unwrap();
    }
    std::fs::write(module.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
    std::fs::write(
        module.join(".golangci.yml"),
        "version: \"2\"\nlinters:\n  default: none\n  enable: [errcheck]\n",
    )
    .unwrap();
    let cache_dir = tmp.path().join("guff-cache");
    let m = slash(&module.to_string_lossy());
    let stat = |rel: &str| {
        format!("level=error msg=\"[linters_context] typechecking error: stat {m}/{rel}: directory not found\"\n")
    };
    // Go's stat error wording is the OS's: `lstat ...: no such file or
    // directory` on Unix, `GetFileAttributesEx ...: The system cannot find
    // the file specified.` on Windows.
    #[cfg(windows)]
    let lstat = |dir: &str| {
        format!(
            "level=error msg=\"[linters_context] typechecking error: pattern ./{dir}/...: \
GetFileAttributesEx ./{dir}/: The system cannot find the file specified.\"\n"
        )
    };
    #[cfg(not(windows))]
    let lstat = |dir: &str| {
        format!(
            "level=error msg=\"[linters_context] typechecking error: pattern ./{dir}/...: lstat ./{dir}/: \
no such file or directory\"\n"
        )
    };
    let typecheck =
        |msg: &str| format!("level=error msg=\"[linters_context] typechecking error: {msg}\"\n");
    // Go's stat wording is the OS's: `stat ...: no such file or directory`
    // on Unix; on Windows the call is GetFileAttributesEx and a missing
    // path component differs from a missing file.
    let stat_x_missing = if cfg!(windows) {
        "GetFileAttributesEx ./x/missing.go: The system cannot find the path specified."
    } else {
        "stat ./x/missing.go: no such file or directory"
    };
    let stat_p_missing = if cfg!(windows) {
        "GetFileAttributesEx ./p/missing.go: The system cannot find the file specified."
    } else {
        "stat ./p/missing.go: no such file or directory"
    };
    let finding = |dir: &str| format!("{dir}/{dir}.go:5:13: Error return value is not checked (errcheck)");
    // (args, exit code, stderr, packages whose finding is printed)
    let cases: Vec<(Vec<&str>, i32, String, Vec<&str>)> = vec![
        (vec![], 1, String::new(), vec!["p", "q"]),
        (vec!["q"], 1, String::new(), vec!["q"]),
        (vec!["q/..."], 1, String::new(), vec!["q"]),
        (vec!["./nodir"], 7, stat("nodir"), vec![]),
        (vec!["./nodir/..."], 7, lstat("nodir"), vec![]),
        (vec!["./nonexist.go"], 7, stat("nonexist.go"), vec![]),
        (vec!["./sub/b.go"], 7, stat("sub/b.go"), vec![]),
        (vec!["./q/nonexist.go"], 7, stat("q/nonexist.go"), vec![]),
        (vec!["example.com/m/q"], 7, stat("example.com/m/q"), vec![]),
        (vec!["./nodir", "./nodir"], 7, stat("nodir"), vec![]),
        (vec!["q", "./nodir"], 1, stat("nodir"), vec!["q"]),
        // `go list` itself fails on these; go/packages' `invokeGo` turns its
        // stderr into one `command-line-arguments` entry.
        (vec!["./p/p.go", "./x/missing.go"], 7, typecheck(stat_x_missing), vec![]),
        (vec!["./x/missing.go", "./p/p.go"], 7, typecheck(stat_x_missing), vec![]),
        (vec!["./p/p.go", "./p/missing.go"], 7, typecheck(stat_p_missing), vec![]),
        (
            vec!["./p/p.go", "./q/q.go"],
            7,
            typecheck("named files must all be in one directory; have p and q"),
            vec![],
        ),
    ];
    for (args, code, stderr_want, want) in &cases {
        let out = Command::new(bin())
            .arg("run")
            .args(args)
            .current_dir(&module)
            .env("PWD", &module)
            .env("GUFF_CACHE", &cache_dir)
            .output()
            .expect("spawn guff run");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = slash(&String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.status.code(), Some(*code), "{args:?}\nstdout:\n{stdout}\nstderr:\n{stderr}");
        assert_eq!(&stderr, stderr_want, "{args:?}");
        for dir in ["p", "q"] {
            assert_eq!(
                stdout.contains(&finding(dir)),
                want.contains(&dir),
                "{args:?}: {dir}\nstdout:\n{stdout}"
            );
        }
    }

    // `--issues-exit-code 0` with an issue found: the code is still 0 when
    // `setupExitCode` sees the logged error, so it is 7 (upstream measured).
    let out = Command::new(bin())
        .args(["run", "--issues-exit-code", "0", "q", "./nodir"])
        .current_dir(&module)
        .env("PWD", &module)
        .env("GUFF_CACHE", &cache_dir)
        .output()
        .expect("spawn guff run");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(guff_lint::EXIT_ERROR_WAS_LOGGED), "{stdout}");
    assert!(stdout.contains(&finding("q")), "{stdout}");

    // Two missing `...` patterns: one line each.
    let out = Command::new(bin())
        .args(["run", "./nodir/...", "./nodir2/..."])
        .current_dir(&module)
        .env("PWD", &module)
        .env("GUFF_CACHE", &cache_dir)
        .output()
        .expect("spawn guff run");
    let stderr = slash(&String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(guff_lint::EXIT_ERROR_WAS_LOGGED), "{stderr}");
    let mut lines: Vec<&str> = stderr.lines().collect();
    lines.sort_unstable();
    assert_eq!(
        lines,
        vec![lstat("nodir").trim_end(), lstat("nodir2").trim_end()],
        "{stderr}"
    );
}

/// Arguments that leave nothing to lint end the run before any linter, with
/// golangci-lint's `exitcodes.NoGoFiles` (5):
///
/// - a root whose `go list` error says `no Go files` (`./emptydir`, `.` in a
///   module with no `.go` file) — `parseLoadedPackagesErrors` names the first
///   such root in argument order, even next to a root with findings or a
///   missing one (whose `typechecking error` is then never logged);
/// - no root at all (`./...` or no argument in such a module,
///   `./emptydir/...`) — `ContextBuilder.Build` adds the `go mod tidy` hint.
///
/// `--issues-exit-code 0` does not change it. A test-only directory and one
/// whose files are all excluded by build constraints do not say `no Go files`
/// and are linted / logged as before.
///
/// Every stderr line and exit code below is golangci-lint 2.15.0's (go1.27.1)
/// for the same tree.
#[test]
fn cli_run_with_no_go_files_exits_5() {
    let tmp = tempfile::TempDir::new().unwrap();
    let module = tmp.path().join("m");
    for dir in ["ok", "emptydir", "empt2", "testonly", "ign"] {
        std::fs::create_dir_all(module.join(dir)).unwrap();
    }
    std::fs::write(
        module.join("ok/a.go"),
        "package ok\n\nfunc F() error { return nil }\n\nfunc G() { F() }\n",
    )
    .unwrap();
    std::fs::write(module.join("testonly/a_test.go"), "package testonly\n").unwrap();
    std::fs::write(module.join("ign/a.go"), "//go:build ignore\n\npackage ign\n").unwrap();
    std::fs::write(module.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
    let config = "version: \"2\"\nlinters:\n  default: none\n  enable: [errcheck]\n";
    std::fs::write(module.join(".golangci.yml"), config).unwrap();
    // A module with no `.go` file anywhere.
    let bare = tmp.path().join("e");
    std::fs::create_dir_all(&bare).unwrap();
    std::fs::write(bare.join("go.mod"), "module example.com/e\n\ngo 1.24\n").unwrap();
    std::fs::write(bare.join(".golangci.yml"), config).unwrap();

    let cache_dir = tmp.path().join("guff-cache");
    let m = slash(&module.to_string_lossy());
    let no_go_files = |path: &str| {
        format!(
            "level=error msg=\"Running error: context loading failed: failed to load packages: \
failed to load packages: package {path}: no go files to analyze\"\n"
        )
    };
    let nothing_left = "level=error msg=\"Running error: context loading failed: no go files to analyze: \
running `go mod tidy` may solve the problem\"\n"
        .to_string();
    let finding = "ok/a.go:5:13: Error return value is not checked (errcheck)";
    // (dir, args, exit code, stderr, finding printed)
    let cases: Vec<(&std::path::Path, Vec<&str>, i32, String, bool)> = vec![
        (&module, vec!["./emptydir"], 5, no_go_files("./emptydir"), false),
        (&module, vec!["emptydir"], 5, no_go_files("./emptydir"), false),
        (&module, vec!["./empt2", "./emptydir"], 5, no_go_files("./empt2"), false),
        (&module, vec!["./emptydir", "./empt2"], 5, no_go_files("./emptydir"), false),
        (&module, vec!["./ok", "./emptydir"], 5, no_go_files("./emptydir"), false),
        (&module, vec!["./nodir", "./emptydir"], 5, no_go_files("./emptydir"), false),
        (&module, vec!["./ign", "./emptydir"], 5, no_go_files("./emptydir"), false),
        (&module, vec!["--issues-exit-code", "0", "./emptydir"], 5, no_go_files("./emptydir"), false),
        (&module, vec!["./emptydir/..."], 5, nothing_left.clone(), false),
        (&module, vec!["./ok/..."], 1, String::new(), true),
        (&module, vec!["./testonly"], 0, String::new(), false),
        (
            &module,
            vec!["./testonly", "./ign"],
            7,
            format!(
                "level=error msg=\"[linters_context] typechecking error: build constraints exclude all Go files in {m}/ign\"\n"
            ),
            false,
        ),
        (&bare, vec![], 5, nothing_left.clone(), false),
        (&bare, vec!["./..."], 5, nothing_left.clone(), false),
        (&bare, vec!["."], 5, no_go_files("."), false),
    ];
    for (dir, args, code, stderr_want, want) in &cases {
        let out = Command::new(bin())
            .arg("run")
            .args(args)
            .current_dir(dir)
            .env("PWD", dir)
            .env("GUFF_CACHE", &cache_dir)
            .output()
            .expect("spawn guff run");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = slash(&String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.status.code(), Some(*code), "{args:?}\nstdout:\n{stdout}\nstderr:\n{stderr}");
        assert_eq!(&stderr, stderr_want, "{args:?}");
        assert_eq!(stdout.contains(finding), *want, "{args:?}\nstdout:\n{stdout}");
        if *code == 5 {
            assert!(stdout.is_empty(), "{args:?}: nothing is printed\nstdout:\n{stdout}");
        }
    }
}

/// An absolute-path argument with no package is named by its package path,
/// like go/packages' golang.org/issue/33157 workaround: the main and replaced
/// modules of `go list -m -json all` map directories to import paths. Under
/// `-mod=vendor` (a `vendor/` dir) `all` fails; golangci-lint's load then
/// keeps the path unless no linter needs export data (revive alone), when
/// go/packages falls back to `go list -m -json`. Every case was measured
/// against golangci-lint 2.15.0 / go1.27.1.
#[test]
fn cli_run_absolute_path_arg_is_named_by_package_path() {
    let tmp = tempfile::TempDir::new().unwrap();
    let module = tmp.path().join("m");
    for dir in ["ok", "emptydir", "sub/inner", "rep/e"] {
        std::fs::create_dir_all(module.join(dir)).unwrap();
    }
    std::fs::write(module.join("ok/a.go"), "package ok\n").unwrap();
    std::fs::write(
        module.join("go.mod"),
        "module example.com/m\n\ngo 1.24\n\nrequire example.com/rep v0.0.0\n\nreplace example.com/rep => ./rep\n",
    )
    .unwrap();
    // A nested module that is not in the build list: its directory still
    // belongs to the main module's prefix.
    std::fs::write(module.join("sub/go.mod"), "module example.com/sub\n\ngo 1.24\n").unwrap();
    std::fs::write(module.join("rep/go.mod"), "module example.com/rep\n\ngo 1.24\n").unwrap();
    let errcheck = "version: \"2\"\nlinters:\n  default: none\n  enable: [errcheck]\n";
    let revive = "version: \"2\"\nlinters:\n  default: none\n  enable: [revive]\n";
    std::fs::write(module.join(".golangci.yml"), errcheck).unwrap();
    let vendored = tmp.path().join("v");
    std::fs::create_dir_all(vendored.join("e")).unwrap();
    std::fs::create_dir_all(vendored.join("vendor")).unwrap();
    std::fs::write(vendored.join("vendor/modules.txt"), "").unwrap();
    std::fs::write(vendored.join("go.mod"), "module example.com/v\n\ngo 1.24\n").unwrap();
    std::fs::write(vendored.join("errcheck.yml"), errcheck).unwrap();
    std::fs::write(vendored.join("revive.yml"), revive).unwrap();

    let cache_dir = tmp.path().join("guff-cache");
    let m = slash(&module.to_string_lossy());
    let v = slash(&vendored.to_string_lossy());
    let no_go_files = |path: &str| {
        format!(
            "level=error msg=\"Running error: context loading failed: failed to load packages: \
failed to load packages: package {path}: no go files to analyze\"\n"
        )
    };
    let mut cases: Vec<(&std::path::Path, Vec<String>, String)> = vec![
        (&module, vec![format!("{m}/emptydir")], no_go_files("example.com/m/emptydir")),
        (&module, vec![m.clone()], no_go_files("example.com/m")),
        (&module, vec![format!("{m}/sub/inner")], no_go_files("example.com/m/sub/inner")),
        (&module, vec![format!("{m}/rep/e")], no_go_files("example.com/rep/e")),
        (&module, vec![format!("{m}/ok"), format!("{m}/emptydir")], no_go_files("example.com/m/emptydir")),
        // A relative spelling of the same directory is named as given.
        (&module, vec!["./emptydir".into(), format!("{m}/emptydir")], no_go_files("./emptydir")),
        (
            &vendored,
            vec!["-c".into(), "errcheck.yml".into(), format!("{v}/e")],
            no_go_files(&format!("{v}/e")),
        ),
        (
            &vendored,
            vec!["-c".into(), "revive.yml".into(), format!("{v}/e")],
            no_go_files("example.com/v/e"),
        ),
    ];
    // Containment is lexical: through a symlink (macOS `/var` → `/private/var`)
    // the directory is outside every module root and keeps its path.
    let canonical = std::fs::canonicalize(&module).unwrap();
    // canonicalize yields the `\\?\` verbatim form on Windows; the
    // slashed spelling keeps a `//?/` prefix no path parser accepts.
    let c = slash(&canonical.to_string_lossy());
    let c = c
        .strip_prefix("//?/")
        .or_else(|| c.strip_prefix("/?/"))
        .unwrap_or(&c)
        .to_string();
    if c != m {
        cases.push((&module, vec![format!("{c}/emptydir")], no_go_files(&format!("{c}/emptydir"))));
    }
    for (dir, args, stderr_want) in &cases {
        let out = Command::new(bin())
            .arg("run")
            .args(args)
            .current_dir(dir)
            .env("PWD", dir)
            .env("GUFF_CACHE", &cache_dir)
            .output()
            .expect("spawn guff run");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = slash(&String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.status.code(), Some(5), "{args:?}\nstdout:\n{stdout}\nstderr:\n{stderr}");
        assert_eq!(&stderr, stderr_want, "{args:?}");
        assert!(stdout.is_empty(), "{args:?}: nothing is printed\nstdout:\n{stdout}");
    }
}

/// `cmd/golangci-lint/main.go`: every error out of `Execute` — a config that
/// does not load, a flag value that does not parse, an unknown flag or
/// command — exits with `exitcodes.Failure` (3), whatever the subcommand.
/// A bare invocation prints the help and exits 0. Measured on 2.15.0.
#[test]
fn cli_command_errors_exit_with_failure() {
    let tmp = tempfile::TempDir::new().unwrap();
    let dir = tmp.path();
    std::fs::write(dir.join("go.mod"), "module ex\n\ngo 1.24\n").unwrap();
    std::fs::write(dir.join("a.go"), "package ex\n\nfunc F() {}\n").unwrap();
    std::fs::write(
        dir.join("bad.yml"),
        "version: \"2\"\nlinters:\n  default: none\n  enable: [govet]\n  - bad\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("ok.yml"),
        "version: \"2\"\nlinters:\n  default: none\n  enable: [govet]\n",
    )
    .unwrap();
    let cache = dir.join("cache");

    let cases: &[&[&str]] = &[
        // can't load config
        &["run", "-c", "bad.yml", "./..."],
        &["run", "-c", "nofile.yml", "./..."],
        &["fmt", "-c", "nofile.yml"],
        &["linters", "-c", "nofile.yml"],
        &["migrate", "-c", "nofile.yml"],
        // flag values
        &["run", "-c", "ok.yml", "--timeout", "zz", "./..."],
        &["run", "--timeout"],
        // cobra usage errors
        &["run", "-c", "ok.yml", "--nosuchflag", "./..."],
        &["fmt", "--nosuchflag"],
        &["linters", "--nosuchflag"],
        &["cache", "--nosuchflag"],
        &["nosuchcmd"],
    ];
    for args in cases {
        let out = Command::new(bin())
            .args(*args)
            .current_dir(dir)
            .env("GUFF_CACHE", &cache)
            .output()
            .expect("spawn");
        assert_eq!(
            out.status.code(),
            Some(3),
            "args={args:?} stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.stdout.is_empty(), "args={args:?}");
    }

    // A bare command prints the same help as `--help`, on stdout.
    for (bare, help) in [
        (&[][..], &["--help"][..]),
        (&["cache"][..], &["cache", "--help"][..]),
    ] {
        let out = Command::new(bin()).args(bare).current_dir(dir).output().expect("spawn");
        assert_eq!(out.status.code(), Some(0), "args={bare:?}");
        assert!(out.stderr.is_empty(), "args={bare:?}");
        let want = Command::new(bin()).args(help).output().expect("spawn");
        assert_eq!(out.stdout, want.stdout, "args={bare:?}");
    }
    for help in [&["--help"][..], &["run", "--help"][..]] {
        let out = Command::new(bin()).args(help).output().expect("spawn");
        assert_eq!(out.status.code(), Some(0), "args={help:?}");
        assert!(String::from_utf8_lossy(&out.stdout).contains("Usage:"));
    }
}

/// `lintersdb.Validator.validateLintersNames` runs inside `NewManager`, which
/// `linters` builds exactly like `run`: every name in `enable` and then
/// `disable` (config first, `-E` / `-D` appended) must be a linter, and the
/// unknown ones are reported together, joined by a bare comma inside one pair
/// of quotes. guff's `linters` validated nothing (exit 0, `nosuch` listed as
/// enabled) and `run` looked only at the resolved enable set, so a typo under
/// `disable` ran clean. Every row was measured on golangci-lint 2.15.0.
#[test]
fn cli_unknown_linter_names_in_either_list_refuse_to_start() {
    let tmp = tempfile::TempDir::new().unwrap();
    let dir = tmp.path();
    std::fs::write(dir.join("go.mod"), "module ex\n\ngo 1.24\n").unwrap();
    std::fs::write(dir.join("a.go"), "package ex\n").unwrap();
    let write = |name: &str, body: &str| std::fs::write(dir.join(name), body).unwrap();
    write("en.yml", "version: \"2\"\nlinters:\n  enable: [nosuch, govet, other]\n");
    write("dis.yml", "version: \"2\"\nlinters:\n  disable: [nosuch]\n");
    write("both.yml", "version: \"2\"\nlinters:\n  disable: [nosuch]\n  enable: [nope]\n");
    write("all.yml", "version: \"2\"\nlinters:\n  default: none\n  enable: [all]\n");
    write("alias.yml", "version: \"2\"\nlinters:\n  enable: [vet, gas]\n");
    write(
        "ok.yml",
        "version: \"2\"\nlinters:\n  default: all\n  disable: [nolintlint, wsl, unused]\n  enable: [nolintlint]\n",
    );
    // A v1 file is run as `migrate` would rewrite it; its formatter names and
    // aliases are not unknown (uber-go/fx's config in the corpus).
    write("v1.yml", "linters:\n  enable: [gofumpt, vet]\n  disable: [golint]\n");
    let cache = dir.join("cache");

    let cases: &[(&[&str], Option<&str>)] = &[
        (&["linters", "-c", "en.yml"], Some("'nosuch,other'")),
        (&["linters", "-c", "dis.yml"], Some("'nosuch'")),
        (&["linters", "-c", "both.yml"], Some("'nope,nosuch'")),
        (&["linters", "-c", "all.yml"], Some("'all'")),
        (&["linters", "-c", "alias.yml"], Some("'vet,gas'")),
        (&["linters", "--no-config", "-E", "nosuch"], Some("'nosuch'")),
        (&["linters", "--no-config", "-D", "nosuch"], Some("'nosuch'")),
        (&["linters", "-c", "en.yml", "-E", "zz", "-D", "yy"], Some("'nosuch,other,zz,yy'")),
        (&["run", "-c", "dis.yml", "./..."], Some("'nosuch'")),
        (&["run", "--no-config", "-D", "nosuch", "./..."], Some("'nosuch'")),
        (&["run", "-c", "en.yml", "-E", "zz", "-D", "yy", "./..."], Some("'nosuch,other,zz,yy'")),
        (&["run", "-c", "alias.yml", "./..."], Some("'vet,gas'")),
        // `-E` / `-D` are pflag `StringSlice`s: `a,b` is two names.
        (&["linters", "--no-config", "-E", "nosuch,bodyclose"], Some("'nosuch'")),
        (&["linters", "--no-config", "-D", "govet,errcheck"], None),
        (&["run", "--no-config", "-D", "govet,errcheck", "./..."], None),
        (&["linters", "-c", "ok.yml"], None),
        (&["linters", "-c", "v1.yml"], None),
    ];
    for (args, want) in cases {
        let out = Command::new(bin())
            .args(*args)
            .current_dir(dir)
            .env("GUFF_CACHE", &cache)
            .output()
            .expect("spawn");
        let stderr = String::from_utf8_lossy(&out.stderr);
        match want {
            Some(names) => {
                assert_eq!(out.status.code(), Some(3), "args={args:?} stderr={stderr}");
                assert_eq!(
                    stderr.trim_end(),
                    format!(
                        "guff: unknown linters: {names}, run 'guff linters' to see the list \
                         of supported linters"
                    ),
                    "args={args:?}"
                );
                assert!(out.stdout.is_empty(), "args={args:?}");
            }
            None => {
                assert_eq!(out.status.code(), Some(0), "args={args:?} stderr={stderr}");
                assert!(!stderr.contains("unknown linters"), "args={args:?} stderr={stderr}");
            }
        }
    }
}

/// A warm run reports what the cold run that filled the cache did when a
/// package does not compile. Issue-cache hits are the listing's packages,
/// never type checked this run, so their `ill_typed` is false whatever the
/// source holds; the nolint index used to read it and call a
/// `//nolint:staticcheck` in an ill-typed package unused on the warm run only
/// (syncthing `lib/api`, `//nolint:sloglint`).
///
/// Since issue #332 the ill-typed root is reported as `typecheck` — the
/// compiler's report `go list -export` carries — and that issue removes every
/// other one, the well-typed package's unused directive included. golangci-lint
/// 2.16.0 prints exactly that line, three runs of three. The issue is rebuilt
/// from the type checker every run, so the ill-typed root is never served from
/// the cache (one miss on the warm run) while the healthy one is.
#[test]
fn cli_run_warm_cache_keeps_nolint_unused_of_ill_typed_packages_as_cold() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cache_dir = tmp.path().join("guff-cache");
    let root = tmp.path().join("m");
    std::fs::create_dir_all(root.join("bad")).unwrap();
    std::fs::create_dir_all(root.join("good")).unwrap();
    std::fs::write(root.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
    std::fs::write(
        root.join("bad/bad.go"),
        "package bad\n\nfunc F() int {\n\tx := 1 //nolint:staticcheck\n\treturn x + undefinedThing\n}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("good/good.go"),
        "package good\n\nfunc F() int {\n\tx := 1 //nolint:staticcheck\n\treturn x\n}\n",
    )
    .unwrap();
    let cfg = "version: \"2\"\nlinters:\n  default: none\n  enable: [nolintlint, staticcheck]\nissues:\n  max-same-issues: 0\n";
    std::fs::write(root.join(".golangci.yml"), cfg).unwrap();

    let want = ["bad/bad.go:1: : # example.com/m/bad", "bad/bad.go:5:13: undefined: undefinedThing (typecheck)"];
    for run in ["cold", "warm"] {
        let out = Command::new(bin())
            .args(["run", "./..."])
            .current_dir(&root)
            .env("PWD", &root)
            .env("GUFF_CACHE", &cache_dir)
            .env("GUFF_DEBUG_CACHE", "1")
            .env_remove("GOWORK")
            .env_remove("GOFLAGS")
            .output()
            .expect("spawn guff run");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let got: Vec<String> = stdout
            .lines()
            .map(|l| l.replace('\\', "/"))
            .filter(|l| l.starts_with("bad/") || l.starts_with("good/"))
            .collect();
        assert_eq!(got, want, "{run}\nstdout:\n{stdout}\nstderr:\n{stderr}");
        // The warm run serves the healthy root from the cache and checks the
        // ill-typed one again.
        let want_hits = if run == "cold" { "hits=0 misses=2" } else { "hits=1 misses=1" };
        assert!(
            stderr.contains(&format!("cache {want_hits}")),
            "{run}: want {want_hits}\nstderr:\n{stderr}"
        );
    }
}

/// What gomodguard says depends on go.mod, which is no source file of any
/// package: a change there alone must not be answered from the cache. A
/// matcher that does not compile is a warning, and stops that linter only.
#[test]
fn cli_run_gomodguard_sees_go_mod_change_and_warns() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().join("m");
    std::fs::create_dir_all(root.join("dep")).unwrap();
    let go_mod = |version: &str| {
        let text = format!(
            "module example.com/m\n\ngo 1.24\n\nrequire example.com/dep {version}\n\nreplace example.com/dep => ./dep\n"
        );
        std::fs::write(root.join("go.mod"), text).unwrap();
    };
    std::fs::write(root.join("dep/go.mod"), "module example.com/dep\n\ngo 1.24\n").unwrap();
    std::fs::write(root.join("dep/dep.go"), "package dep\n").unwrap();
    std::fs::write(root.join("m.go"), "package m\n\nimport _ \"example.com/dep\"\n").unwrap();
    let run = |entry: &str| {
        let cfg = format!(
            "version: \"2\"\nlinters:\n  default: none\n  enable: [gomodguard_v2]\n  settings:\n    gomodguard_v2:\n      blocked:\n        - {entry}\n"
        );
        std::fs::write(root.join(".golangci.yml"), cfg).unwrap();
        let out = Command::new(bin())
            .args(["run", "./..."])
            .current_dir(&root)
            .env("PWD", &root)
            .env("GUFF_CACHE", tmp.path().join("guff-cache"))
            .env_remove("GOWORK")
            .env_remove("GOFLAGS")
            .output()
            .expect("spawn guff run");
        (
            String::from_utf8_lossy(&out.stdout).contains("m.go:3:8: import of package `example.com/dep` is blocked"),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let old = r#"{module: example.com/dep, version: "<1.5"}"#;
    for (version, blocked) in [("v1.4.0", true), ("v1.4.0", true), ("v1.5.0", false), ("v1.4.0", true)] {
        go_mod(version);
        let (got, stderr) = run(old);
        assert_eq!(got, blocked, "{version}\n{stderr}");
    }
    let (got, stderr) = run(r#"{module: "a(", match-type: regex}"#);
    let warning = "level=warning msg=\"[linters_context] running gomodguard failed: failed compiling blocked matcher \
                   for 'a(': error parsing regexp: missing closing ): `a(`: if you are not using go modules";
    assert!(!got && stderr.contains(warning), "{stderr}");
}

/// A revive rule that refuses its configuration stops revive, not the run:
/// golangci-lint logs `setup revive: …`, revive reports nothing, the other
/// linters do, and with nothing reported the exit code is 7.
#[test]
fn cli_run_goes_on_without_a_misconfigured_revive() {
    let tmp = tempfile::TempDir::new().unwrap();
    let module = tmp.path().join("m");
    std::fs::create_dir_all(&module).unwrap();
    std::fs::write(module.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
    std::fs::write(
        module.join("m.go"),
        "package m\n\nfunc F(a, b, c int) error { return nil }\n\nfunc G() { F(1, 2, 3) }\n",
    )
    .unwrap();
    let setup = "level=error msg=\"[linters_context] setup revive: cannot configure rule: \\\"argument-limit\\\": \
invalid value passed as argument number to the \\\"argument-limit\\\" rule\"\n";
    let errcheck = "m.go:5:13: Error return value is not checked (errcheck)";
    let revive = "m.go:3:1: argument-limit: maximum number of arguments per function exceeded; max 2 but got 3 (revive)";
    // (enabled linters, arguments, extra flags, exit code, stderr, findings)
    let cases: &[(&str, &str, &[&str], i32, &str, &[&str])] = &[
        ("revive", "['2']", &[], 7, setup, &[]),
        ("revive, errcheck", "['2']", &[], 1, setup, &[errcheck]),
        ("revive, errcheck", "['2']", &["--issues-exit-code", "0"], 7, setup, &[errcheck]),
        ("revive, errcheck", "[2]", &[], 1, "", &[revive, errcheck]),
        // A linter that is not enabled is not set up.
        ("errcheck", "['2']", &[], 1, "", &[errcheck]),
    ];
    let cache = tmp.path().join("cache");
    for (enable, arguments, flags, code, stderr, findings) in cases {
        std::fs::write(
            module.join(".golangci.yml"),
            format!(
                "version: \"2\"\nlinters:\n  default: none\n  enable: [{enable}]\n  settings:\n    revive:\n      rules:\n        - {{name: argument-limit, arguments: {arguments}}}\n"
            ),
        )
        .unwrap();
        // The second run answers from the cache and says the same.
        for run in ["cold", "warm"] {
            let out = Command::new(env!("CARGO_BIN_EXE_guff"))
                .arg("run")
                .args(*flags)
                .env("GUFF_CACHE", &cache)
                .env("XDG_CACHE_HOME", &cache)
                .current_dir(&module)
                .output()
                .unwrap();
            let what = format!("{enable} {arguments} {flags:?} {run}");
            assert_eq!(out.status.code(), Some(*code), "{what}");
            assert_eq!(String::from_utf8_lossy(&out.stderr), *stderr, "{what}");
            let stdout = String::from_utf8_lossy(&out.stdout);
            let mut got: Vec<_> = stdout.lines().filter(|l| l.starts_with("m.go:")).collect();
            let mut want = findings.to_vec();
            got.sort_unstable();
            want.sort_unstable();
            assert_eq!(got, want, "{what}");
        }
    }
}

/// `.go` arguments of a cgo package: `go list` calls it `command-line-arguments`,
/// which is not a name to ask it about. A healthy one is linted; one cgo fails on
/// has a raw `import "C"`, as golangci-lint drops errors that name that package.
#[cfg(unix)]
#[test]
fn cli_run_lints_cgo_files_given_as_arguments() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    std::fs::write(root.join("go.mod"), "module example.com/m\n\ngo 1.22\n").unwrap();
    std::fs::write(
        root.join(".golangci.yml"),
        "version: \"2\"\nlinters:\n  default: none\n  enable: [errcheck]\n",
    )
    .unwrap();
    let source = |name: &str| {
        format!(
            "package p\n\n// static int f(void) {{ return 1; }}\nimport \"C\"\n\nimport \"os\"\n\n\
func E() int {{\n\tos.Remove(\"x\")\n\treturn int(C.{name}())\n}}\n"
        )
    };
    // The second time from the caches.
    for (name, want) in [
        ("f", "p.go:9:11: Error return value of `os.Remove` is not checked (errcheck)"),
        ("missing_zz", "p.go:4:8: could not import C (cgo preprocessing failed) (typecheck)"),
    ] {
        std::fs::write(root.join("p.go"), source(name)).unwrap();
        for _ in 0..2 {
            let out = Command::new(env!("CARGO_BIN_EXE_guff"))
                .args(["run", "./p.go"])
                .current_dir(&root)
                .env("GUFF_CACHE", root.join("guff-cache"))
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&out.stdout);
            let issues: Vec<&str> = stdout.lines().filter(|l| l.starts_with("p.go:")).collect();
            assert_eq!(issues, [want], "{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
        }
    }
}

/// Type errors in files given as arguments. golangci-lint drops the errors that
/// say `# command-line-arguments`, the compiler's report among them, and goes on
/// to type-check the root: go/types' errors show one by one, all of them, and
/// what only the compiler refuses does not. Measured with 2.16.0 (go1.27.5).
#[test]
fn cli_run_reports_type_errors_in_files_given_as_arguments() {
    const BROKEN: &str = "package a\n\nfunc F() {\n\tvar s string = 1\n\tx := 2\n\tzap()\n}\n";
    const GOOD: &str = "package a\n\nfunc G() int { return 1 }\n";
    const TEST: &str = "package a\n\nimport \"testing\"\n\nfunc TestA(t *testing.T) { zip() }\n";
    const DEP: &str = "package b\n\nfunc B() { nope() }\n";
    let broken = [
        "a/a.go:4:6: declared and not used: s (typecheck)",
        "a/a.go:4:17: cannot use 1 (untyped int constant) as string value in variable declaration (typecheck)",
        "a/a.go:5:2: declared and not used: x (typecheck)",
        "a/a.go:6:2: undefined: zap (typecheck)",
    ];
    let in_test = "a/a_test.go:5:28: undefined: zip (typecheck)";
    let many = format!("package a\n\nfunc F() {{\n{}}}\n", "\tzap()\n".repeat(14));
    let many_want: Vec<String> =
        (4..18).map(|line| format!("a/a.go:{line}:2: undefined: zap (typecheck)")).collect();
    let with_test = [broken.as_slice(), &[in_test]].concat();

    // (name, files, arguments, issues)
    type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], &'a [&'a str], Vec<&'a str>);
    let cases: &[Case] = &[
        ("file", &[("a/a.go", BROKEN)], &["a/a.go"], broken.to_vec()),
        ("with its test", &[("a/a.go", BROKEN), ("a/a_test.go", TEST)], &["a/a.go", "a/a_test.go"], with_test),
        ("test alone", &[("a/a.go", GOOD), ("a/a_test.go", TEST)], &["a/a_test.go"], vec![in_test]),
        ("more than ten", &[("a/a.go", &many)], &["a/a.go"], many_want.iter().map(String::as_str).collect()),
        (
            "parts of one error",
            &[("a/a.go", "package a\n\nfunc F() {}\n\nfunc F() {}\n")],
            &["a/a.go"],
            vec![
                "a/a.go:3:6: other declaration of F (typecheck)",
                "a/a.go:5:6: F redeclared in this block (typecheck)",
            ],
        ),
        (
            "go/types' text and position",
            &[("a/a.go", "package a\n\nfunc F(n int) *int {\n\treturn &(n + 1)\n}\n")],
            &["a/a.go"],
            vec!["a/a.go:4:10: invalid operation: cannot take address of (n + 1) (value of type int) (typecheck)"],
        ),
        (
            "messages that end with a position",
            &[("a/a.go", "package a\n\nconst (\n\tA, B = 1, 2\n\tC\n)\n\nfunc F() {\n\tgoto L\n\tvar x int\n\t_ = x\nL:\n}\n")],
            &["a/a.go"],
            vec![
                "a/a.go:5:2: extra init expr at a/a.go:4:2 (typecheck)",
                "a/a.go:9:7: goto L jumps over variable declaration at line 10 (typecheck)",
            ],
        ),
        ("invalid directive", &[("a/a.go", "//go:debug zork=1\npackage main\n\nfunc main() {}\n")], &["a/a.go"], vec![]),
        ("no body", &[("a/a.go", "package a\n\nfunc F()\n")], &["a/a.go"], vec![]),
        (
            "failed import",
            &[
                ("b/b.go", DEP),
                ("a/a.go", "package a\n\nimport \"example.com/m/b\"\n\nfunc F() { b.B(); zap() }\n"),
            ],
            &["a/a.go"],
            vec![
                "a/a.go:3:8: could not import example.com/m/b (-: # example.com/m/b",
                "a/a.go:5:19: undefined: zap (typecheck)",
            ],
        ),
        // Not so when the directory is the argument.
        ("directory", &[("a/a.go", "package a\n\nfunc F() { zap() }\n")], &["./a"], vec!["a/a.go:1: : # example.com/m/a"]),
    ];
    for (name, files, args, want) in cases {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = std::fs::canonicalize(tmp.path()).unwrap();
        let config = "version: \"2\"\nlinters:\n  default: none\n  enable: [govet]\n\
issues:\n  max-same-issues: 0\n  max-issues-per-linter: 0\n  uniq-by-line: false\n";
        let module = [("go.mod", "module example.com/m\n\ngo 1.22\n"), (".golangci.yml", config)];
        for (file, text) in module.iter().chain(*files) {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        // The second time from the caches.
        for _ in 0..2 {
            let out = Command::new(bin())
                .arg("run")
                .args(*args)
                .current_dir(&root)
                .env("GUFF_CACHE", root.join("guff-cache"))
                .output()
                .expect("spawn guff run");
            let mut stdout = String::from_utf8_lossy(&out.stdout).replace('\\', "/");
            if cfg!(windows) {
                // `PathShortener` leaves the separator there: `at \a\a.go:4:2`.
                stdout = stdout.replace(" at /a/a.go:", " at a/a.go:");
            }
            let mut got: Vec<&str> =
                stdout.lines().filter(|l| l.starts_with("a/a") && !l.ends_with(": undefined: nope)")).collect();
            if *name == "directory" {
                got.truncate(1);
            }
            let mut want = want.clone();
            want.sort_unstable();
            got.sort_unstable();
            assert_eq!(got, want, "{name}\n{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
            assert_eq!(out.status.code(), Some(i32::from(!want.is_empty())), "{name}\n{stdout}");
        }
    }
}
