//! The flags of golangci's `setupLintersFlagSet`, `setupRunFlagSet` and
//! `setupOutputFlagSet` that change what a run reports.
//!
//! Every expectation is what golangci-lint 2.16.0 reports for the same tree,
//! config and arguments, as `linter:path:line`.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const FILES: [(&str, &str); 5] = [
    ("go.mod", "module example.com/m\n\ngo 1.24\n"),
    (
        "a.go",
        "package m\n\nimport \"os\"\n\n// TODO: later\nfunc F() {\n\tos.Remove(\"x\")\n\tx := 1\n\tx = 2\n\t_ = x\n}\n\nfunc  G() int { //nolint:errcheck\n\treturn 1\n}\n",
    ),
    (
        "a_test.go",
        "package m\n\nimport (\n\t\"os\"\n\t\"testing\"\n)\n\nfunc TestF(t *testing.T) {\n\tos.Remove(\"y\")\n\tF()\n\ty :=  1\n\ty = 2\n\t_ = y\n}\n",
    ),
    (
        "only/only_test.go",
        "package only\n\nimport (\n\t\"os\"\n\t\"testing\"\n)\n\nfunc TestX(t *testing.T) {\n\tos.Remove(\"z\") // TODO: z\n}\n",
    ),
    ("sub/s.go", "package sub\n\nimport \"os\"\n\n// FIXME: s\nfunc S() { os.Remove(\"s\") }\n"),
];

const V2: &str = "";
/// Every part of the config that `--enable-only` drops or keeps.
const FULL: &str = r#"
linters:
  default: none
  enable: [godox, errcheck, nolintlint]
  disable: [errcheck]
  settings:
    godox: {keywords: [FIXME]}
  exclusions:
    rules: [{path: 'a_test\.go', linters: [errcheck]}]
formatters: {enable: [gofmt]}
"#;
const FAST: &str =
    "linters: {fast-only: true, enable: [godox, nolintlint]}\nformatters: {enable: [gofmt]}\n";

struct Module(tempfile::TempDir);

impl Module {
    fn new(config: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in FILES {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        fs::write(dir.path().join(".golangci.yml"), format!("version: \"2\"\n{config}")).unwrap();
        Self(dir)
    }

    fn root(&self) -> &Path {
        self.0.path()
    }

    fn guff(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_guff"))
            .args(args)
            .current_dir(self.root())
            .env_remove("PWD")
            .env_remove("GOFLAGS")
            .env_remove("GOWORK")
            .env("GUFF_CACHE", self.root().join(".cache"))
            .output()
            .expect("spawn guff")
    }

    /// The exit code and the sorted issues.
    fn lint(&self, args: &[&str]) -> (i32, Vec<String>) {
        let mut all = vec!["run", "--output.json.path=stdout", "--show-stats=false", "--max-same-issues=0"];
        all.extend(args);
        let out = self.guff(&all);
        let code = out.status.code().unwrap();
        if code == 3 {
            return (3, Vec::new());
        }
        let json: serde_json::Value = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|e| panic!("{args:?}: {e}: {}", String::from_utf8_lossy(&out.stderr)));
        let mut issues: Vec<String> = json["Issues"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| {
                let file = i["Pos"]["Filename"].as_str().unwrap().replace('\\', "/");
                format!("{}:{file}:{}", i["FromLinter"].as_str().unwrap(), i["Pos"]["Line"])
            })
            .collect();
        issues.sort();
        (code, issues)
    }

    #[track_caller]
    fn check(&self, args: &[&str], want: &str) {
        let want: Vec<&str> = want.split_whitespace().collect();
        let (code, got) = self.lint(args);
        assert_eq!(got, want, "{args:?}");
        assert_eq!(code, i32::from(!want.is_empty()), "{args:?}");
    }

    #[track_caller]
    fn refused(&self, args: &[&str], message: &str) {
        let mut all = vec!["run"];
        all.extend(args);
        let out = self.guff(&all);
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(3), "{args:?}: {stderr}");
        assert!(stderr.contains(message), "{args:?}: {stderr}");
    }
}

const DEFAULT: &str = "errcheck:a.go:7 errcheck:a_test.go:9 errcheck:only/only_test.go:9 \
                       errcheck:sub/s.go:6 ineffassign:a.go:8 ineffassign:a_test.go:11";
const NO_TESTS: &str = "errcheck:a.go:7 errcheck:sub/s.go:6 ineffassign:a.go:8";

#[test]
fn tests_flag_replaces_the_config_key() {
    let m = Module::new(V2);
    // The second round is served from the issue cache.
    for _ in 0..2 {
        m.check(&["--tests"], DEFAULT);
        m.check(&["--tests=false"], NO_TESTS);
    }
    m.check(&["--tests=false", "./only"], "");
    m.refused(&["--tests=no"], "must be true or false");
    let off = Module::new("run: {tests: false}\n");
    off.check(&[], NO_TESTS);
    off.check(&["--tests"], DEFAULT);
    // viper reads the flag, so the file's value is never decoded.
    let bad = Module::new("run: {tests: maybe}\n");
    bad.refused(&[], "");
    bad.check(&["--tests=0"], NO_TESTS);
    // A formatter reads the tests too.
    Module::new(FULL).check(&["--tests=false"], "godox:sub/s.go:5 gofmt:a.go:13");
}

#[test]
fn enable_only_replaces_the_linters_and_the_formatters() {
    let errcheck = "errcheck:a.go:7 errcheck:only/only_test.go:9 errcheck:sub/s.go:6";
    let m = Module::new(FULL);
    m.check(&["--enable-only=errcheck"], errcheck);
    m.check(
        &["--enable-only", "godox,ineffassign"],
        "godox:sub/s.go:5 ineffassign:a.go:8 ineffassign:a_test.go:11",
    );
    m.check(&["--enable-only=\"errcheck\"", "--enable-only=godox"], &format!("{errcheck} godox:sub/s.go:5"));
    m.check(&["--enable-only="], "godox:sub/s.go:5 gofmt:a.go:13 gofmt:a_test.go:11");
    m.check(&["--enable-only=nolintlint"], "");
    m.check(&["--enable-only=nolintlint,errcheck"], &format!("{errcheck} nolintlint:a.go:13"));
    m.check(&["--enable-only=typecheck,errcheck"], errcheck);
    // The other linter flags are replaced too, unread but for `typecheck`.
    for other in ["-Derrcheck", "-Enosuch", "-Egofmt", "--fast-only", "--default=all", "--default=bogus"] {
        m.check(&["--enable-only=errcheck", other], errcheck);
    }
    m.refused(&["--enable-only=errcheck", "-E", "typecheck"], "typecheck is not a linter");
    m.refused(&["--enable-only=gofmt"], "gofmt is a formatter");
    m.refused(&["--enable-only=nosuch"], "unknown linters: 'nosuch'");
    m.refused(&["--enable-only=typecheck"], "no linters enabled");
    m.refused(&["--enable-only=a\"b"], "bare \" in non-quoted-field");
    // So are the lists of a config that would be refused.
    for config in [
        "linters: {enable: [gofmt]}\n",
        "linters: {enable: [nosuch]}\n",
        "linters: {default: bogus}\n",
        "formatters: {enable: [errcheck]}\n",
    ] {
        let m = Module::new(config);
        m.refused(&[], "");
        m.check(&["--enable-only=ineffassign"], "ineffassign:a.go:8 ineffassign:a_test.go:11");
    }
}

#[test]
fn fast_only_filters_the_enabled_linters() {
    let m = Module::new(V2);
    m.check(&["--fast-only"], "ineffassign:a.go:8 ineffassign:a_test.go:11");
    m.check(&["--fast-only", "--default=none", "-E", "errcheck", "-E", "godox"],
        "godox:a.go:5 godox:only/only_test.go:9 godox:sub/s.go:5");
    m.refused(&["--fast-only", "-D", "ineffassign"], "no linters enabled");

    let fast = Module::new(FAST);
    let kept = "godox:a.go:5 godox:only/only_test.go:9 godox:sub/s.go:5 gofmt:a.go:13 gofmt:a_test.go:11 \
                ineffassign:a.go:8";
    fast.check(&[], kept);
    fast.check(&["--fast-only"], kept);
    fast.check(
        &["--fast-only=false"],
        "errcheck:a.go:7 errcheck:a_test.go:9 errcheck:only/only_test.go:9 errcheck:sub/s.go:6 \
         godox:a.go:5 godox:sub/s.go:5 gofmt:a.go:13 gofmt:a_test.go:11 ineffassign:a.go:8",
    );
    let listed = String::from_utf8(fast.guff(&["linters"]).stdout).unwrap();
    let enabled: Vec<&str> = listed
        .lines()
        .skip(1)
        .take_while(|l| !l.is_empty())
        .filter_map(|l| l.split(':').next())
        .collect();
    assert_eq!(enabled, ["godox", "ineffassign", "nolintlint"]);
}

#[test]
fn an_unknown_default_set_is_refused() {
    let m = Module::new("linters: {default: bogus}\n");
    m.refused(&[], "unknown group: bogus");
    assert_eq!(m.guff(&["linters"]).status.code(), Some(3));
    Module::new(V2).refused(&["--default=ALL"], "unknown group: ALL");
    Module::new(V2).check(&["--default="], DEFAULT);
    // The flag also hides a value that does not decode.
    Module::new("linters: {default: [a]}\n").check(&["--default=standard"], DEFAULT);
    // guff alone reads a v1 file.
    let v1 = Module::new(V2);
    fs::write(v1.root().join("v1.yml"), "linters: {disable-all: true, enable: [ineffassign]}\n").unwrap();
    v1.refused(&["-c", "v1.yml", "--default=bogus"], "unknown group: bogus");
    v1.check(&["-c", "v1.yml", "--enable-only=godox", "-E", "errcheck"],
        "godox:a.go:5 godox:only/only_test.go:9 godox:sub/s.go:5");
}

#[test]
fn path_prefix_is_joined_to_relative_paths_only() {
    let m = Module::new("output: {path-prefix: conf/}\n");
    let only = "--enable-only=ineffassign";
    for (prefix, dir) in
        [("x", "x/"), ("x/", "x/"), ("x//y", "x/y/"), ("../up", "../up/"), ("x/../y", "y/"), (".", ""), ("", "")]
    {
        m.check(
            &[only, &format!("--path-prefix={prefix}")],
            &format!("ineffassign:{dir}a.go:8 ineffassign:{dir}a_test.go:11"),
        );
    }
    m.check(&[only, "--path-prefix", "-x"], "ineffassign:-x/a.go:8 ineffassign:-x/a_test.go:11");
    m.check(&[only], "ineffassign:conf/a.go:8 ineffassign:conf/a_test.go:11");
    let (_, abs) = m.lint(&[only, "--path-mode=abs", "--path-prefix=x"]);
    assert_eq!(abs.len(), 2);
    assert!(abs.iter().all(|i| !i.contains(":x/") && !i.contains("conf")), "{abs:?}");
}

/// Flags that change nothing in guff, in the places golangci-lint takes them.
#[test]
fn flags_without_effect_are_accepted() {
    let m = Module::new("run: {allow-parallel-runners: true, allow-serial-runners: true}\n");
    for args in [
        &["--allow-parallel-runners"][..],
        &["--allow-serial-runners=false"],
        &["--print-resources-usage"],
        &["--skip-files", "x", "--skip-dirs=a,b"],
        &["-v"],
        &["--verbose=false"],
        &["-E", ""],
        &["--build-tags", ""],
    ] {
        m.check(args, DEFAULT);
    }
    m.refused(&["--allow-parallel-runners=x"], "must be true or false");
    Module::new("run: {allow-serial-runners: \"yes\"}\n").refused(&[], "");

    let out = m.guff(&["-v", "run", "--fast-only", "-E", "godox"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8(out.stderr).unwrap();
    for line in ["guff: used config file ", "guff: active 2 linters: [godox ineffassign]", "guff: execution took "] {
        assert!(stderr.contains(line), "{stderr}");
    }
}

/// The values of `run.build-tags` and `--build-tags` are one `-tags` argument,
/// joined with a space, and cmd/go splits it.
#[test]
fn build_tags_split_as_cmd_go_splits_them() {
    const PREFIX: &str = "context loading failed: failed to load packages: failed to load packages: \
                          failed to load with go/packages: err: exit status 2: stderr: ";
    let module = |config: &str| {
        let m = Module::new(config);
        let tagged = "//go:build custom\n\npackage sub\n\n// TODO: t\nvar   T = 1\n";
        fs::write(m.root().join("sub/tagged.go"), tagged).unwrap();
        m
    };
    const ON: &str = "godox:sub/s.go:5 godox:sub/tagged.go:5 gofmt:sub/tagged.go:6";
    const OFF: &str = "godox:sub/s.go:5";
    let base = "linters: {default: none, enable: [godox]}\nformatters: {enable: [gofmt]}\n";
    let m = module(base);
    for (args, want) in [
        (&["--build-tags=custom,other"][..], ON),
        (&["--build-tags", "custom other"], ON),
        (&["--build-tags='other' 'custom'"], ON),
        (&["--build-tags=x", "--build-tags=!y custom"], ON),
        (&["--build-tags='x", "--build-tags=custom'"], OFF),
        (&["--build-tags=\tcustom"], OFF),
        (&[], OFF),
    ] {
        // The second round is served from the caches.
        for _ in 0..2 {
            m.check(&[args, &["./sub"]].concat(), want);
        }
    }
    m.refused(&["--build-tags='custom"], &format!("{PREFIX}invalid value \\\"'custom\\\" for flag -tags: unterminated ' string"));

    // The flag's values follow the config's.
    let m = module(&format!("{base}run: {{build-tags: [x]}}\n"));
    m.check(&["--build-tags=custom other", "./sub"], ON);
    // A comma does not separate once a space does. go/packages reports that,
    // unless the load asks for export data: then nothing was listed.
    let m = module(&format!("{base}run: {{build-tags: ['custom,other', x]}}\n"));
    m.refused(&["./sub"], &format!("{PREFIX}go: -tags space-separated list contains comma"));
    let out = m.guff(&["run", "--enable-only=errcheck", "./sub"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(5), "{stderr}");
    assert!(stderr.contains("context loading failed: no go files to analyze"), "{stderr}");
}

/// `--issues-exit-code`, `--max-issues-per-linter` and `--max-same-issues` are
/// pflag ints: `strconv.ParseInt(s, 0, 64)`, and a value after a space may
/// start with a minus.
#[test]
fn int_flags_are_go_ints() {
    let m = Module::new("linters: {default: none, enable: [errcheck]}\n");
    let run = |args: &[&str]| {
        let (code, issues) = m.lint(args);
        (code, issues.len())
    };
    // The system keeps the low 8 bits of an exit code.
    for (value, want) in [
        ("2", 2),
        ("+2", 2),
        ("010", 8),
        ("0_7", 7),
        ("0x2", 2),
        ("0o7", 7),
        ("0b1", 1),
        ("1_000", 232),
        ("0x0", 0),
        ("-1", 255),
        ("-0x1", 255),
        ("-256", 0),
        ("2147483648", 0),
        ("4294967298", 2),
        ("-2147483649", 255),
        ("9223372036854775807", 255),
        ("-9223372036854775808", 0),
    ] {
        assert_eq!(run(&[&format!("--issues-exit-code={value}")]), (want, 4), "{value}");
        assert_eq!(run(&["--issues-exit-code", value]), (want, 4), "{value}");
    }
    // Below 1 there is no limit.
    for (value, want) in [
        ("0b1", 1),
        ("0x2", 2),
        ("03", 3),
        ("1_000", 4),
        ("0x0", 4),
        ("-1", 4),
        ("-0x1", 4),
        ("2147483648", 4),
        ("4294967298", 4),
        ("-2147483649", 4),
        ("9223372036854775807", 4),
        ("-9223372036854775808", 4),
    ] {
        for flag in ["--max-issues-per-linter", "--max-same-issues"] {
            assert_eq!(run(&[&format!("{flag}={value}")]), (1, want), "{flag}={value}");
            assert_eq!(run(&[flag, value]), (1, want), "{flag} {value}");
        }
    }
    for flag in ["--issues-exit-code", "--max-issues-per-linter", "--max-same-issues"] {
        for bad in ["", "08", "1.5", "abc", " 1", "_1", "1__0", "9223372036854775808"] {
            m.refused(&[flag, bad], "strconv.ParseInt: parsing ");
        }
    }
}

/// The config's `issues-exit-code` is a Go int too.
#[test]
fn issues_exit_code_of_the_config_is_not_cut_to_32_bits() {
    for (value, want) in [
        ("2147483648", 0),
        ("4294967296", 0),
        ("4294967298", 2),
        ("-2147483649", 255),
        ("'2147483648'", 0),
        ("'010'", 8),
    ] {
        let m = Module::new(&format!(
            "linters: {{default: none, enable: [errcheck]}}\nrun: {{issues-exit-code: {value}}}\n"
        ));
        let (code, issues) = m.lint(&[]);
        assert_eq!((code, issues.len()), (want, 4), "{value}");
    }
}

/// guff starts as many workers as it is asked for, within reason: the system
/// refuses threads after some thousands.
#[test]
fn a_huge_concurrency_runs() {
    Module::new(V2).check(&["-j", "100000"], DEFAULT);
    Module::new("run: {concurrency: 2147483648}\n").check(&[], DEFAULT);
}
