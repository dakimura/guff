//! `formatters.exclusions.paths`, in `run` and in `fmt`, and the regular
//! expressions a configuration is refused for.
//!
//! Every expectation is what golangci-lint 2.16.0 does with the same tree,
//! config and arguments. The golden case `formatters-exclusion-paths` has the
//! shapes of a pattern in a plain `run`; here are the ones it cannot express:
//! `fmt`, `--fix`, the flags, and where the config and the run are.

use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

/// Each one is not formatted, and `os.Remove` is errcheck's on another line.
const FILES: [&str; 5] = ["a.go", "axgo.go", "sub/s.go", "sub/x/x.go", "y/sub/s.go"];
const STDIN: &str = "package p\n\nfunc  F() {}\n";
const ALL: &str = "a.go axgo.go sub/s.go sub/x/x.go y/sub/s.go";

fn bad(file: &str) -> String {
    let name = Path::new(file).file_stem().unwrap().to_str().unwrap();
    format!("package p\n\nimport \"os\"\n\nfunc  F{name}() {{\n\tos.Remove(\"x\")\n}}\n")
}

struct Module(tempfile::TempDir);

impl Module {
    fn new(config_path: &str, config: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let write = |path: &str, text: &str| {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("go.mod", "module example.com/m\n\ngo 1.24\n");
        for file in FILES {
            write(file, &bad(file));
        }
        write(config_path, &format!("version: \"2\"\n{config}"));
        Self(dir)
    }

    fn root(&self) -> &Path {
        self.0.path()
    }

    fn guff_in(&self, cwd: &str, args: &[&str]) -> Output {
        let cwd = self.root().join(cwd);
        Command::new(env!("CARGO_BIN_EXE_guff"))
            .args(args)
            .current_dir(&cwd)
            .env("PWD", &cwd)
            .env("GUFF_CACHE", self.root().join(".cache"))
            .output()
            .unwrap()
    }

    /// The files that are no longer what they were, space-separated.
    fn changed(&self) -> String {
        let changed = |f: &&str| fs::read_to_string(self.root().join(f)).unwrap() != bad(f);
        FILES.into_iter().filter(changed).collect::<Vec<_>>().join(" ")
    }
}

fn config(patterns: &str, enable: &str) -> String {
    format!(
        "linters: {{default: none, enable: [errcheck]}}\n\
         formatters: {{enable: [{enable}], exclusions: {{paths: [{patterns}]}}}}\n"
    )
}

/// What `fmt` with `args` rewrites, run in `cwd`.
fn formatted(module: &Module, cwd: &str, args: &[&str]) -> String {
    let out = module.guff_in(cwd, &[&["fmt"], args].concat());
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    module.changed()
}

/// `linter:path` of each finding, sorted. The working directory is the root.
fn reported(module: &Module, args: &[&str]) -> Vec<String> {
    let out = module.guff_in(".", &[&["run", "--max-same-issues=0"], args].concat());
    let mut got: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let (path, _) = l.split_once(".go:")?;
            let linter = l.strip_suffix(')')?.rsplit_once('(')?.1;
            Some(format!("{linter}:{}.go", path.replace('\\', "/")))
        })
        .collect();
    got.sort();
    got
}

fn stderr_of_refusal(module: &Module, args: &[&str]) -> String {
    let out = module.guff_in(".", args);
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(3), "{args:?}: {stderr}");
    assert_eq!(module.changed(), "", "{args:?}");
    stderr
}

#[test]
fn fmt_matches_patterns_as_regular_expressions() {
    for enable in ["gofmt", ""] {
        for (patterns, want) in [
            (r"'a\.go'", "axgo.go sub/s.go sub/x/x.go y/sub/s.go"),
            ("a.go", "sub/s.go sub/x/x.go y/sub/s.go"),
            ("^sub/", "a.go axgo.go y/sub/s.go"),
            ("sub/", "a.go axgo.go"),
            (".*/x/.*", "a.go axgo.go sub/s.go y/sub/s.go"),
            (r"'^a\.go$', '^sub/x/'", "axgo.go sub/s.go y/sub/s.go"),
            (r"'(?i)A\.GO'", "axgo.go sub/s.go sub/x/x.go y/sub/s.go"),
            (r"'A\.GO'", ALL),
            // The path has no `./` in front.
            (r"'^\./'", ALL),
            ("", ALL),
        ] {
            let module = Module::new(".golangci.yml", &config(patterns, enable));
            assert_eq!(formatted(&module, ".", &[]), want, "{patterns} enable: [{enable}]");
        }
    }
}

#[test]
fn fmt_arguments_do_not_change_what_a_pattern_is_matched_with() {
    for (args, want) in [
        (&["sub"][..], ""),
        (&["./sub/..."], ""),
        (&["sub/../a.go"], "a.go"),
        (&["axgo.go", "sub/s.go"], "axgo.go"),
        (&["-E", "gofumpt"], "a.go axgo.go y/sub/s.go"),
        (&["--no-config"], ALL),
    ] {
        let module = Module::new(".golangci.yml", &config("^sub/", "gofmt"));
        assert_eq!(formatted(&module, ".", args), want, "{args:?}");
    }
    let module = Module::new(".golangci.yml", &config("^sub/", "gofmt"));
    let absolute = module.root().join("sub");
    assert_eq!(formatted(&module, ".", &[absolute.to_str().unwrap()]), "");
}

#[test]
fn fmt_does_not_exclude_stdin() {
    let module = Module::new(".golangci.yml", &config("'.*'", "gofmt"));
    let mut child = Command::new(env!("CARGO_BIN_EXE_guff"))
        .args(["fmt", "--stdin"])
        .current_dir(module.root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(child.stdin.as_mut().unwrap(), STDIN.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), STDIN.replace("func  F", "func F"));
}

#[test]
fn patterns_are_relative_to_the_base_path() {
    // `cfg`, the default: the config's directory, wherever the run is.
    let module = Module::new(".golangci.yml", &config("^sub/", "gofmt"));
    assert_eq!(formatted(&module, "sub", &[".", "../a.go"]), "a.go");

    let module = Module::new("cfg/x.yml", &config("^sub/", "gofmt"));
    assert_eq!(formatted(&module, ".", &["-c", "cfg/x.yml"]), ALL);
    let module = Module::new("cfg/x.yml", &config(r"'^\.\./sub/'", "gofmt"));
    assert_eq!(formatted(&module, ".", &["-c", "cfg/x.yml"]), "a.go axgo.go y/sub/s.go");
    // The same in `run`, which prints the paths it matched.
    let module = Module::new("cfg/x.yml", &config(r"'^\.\./sub/'", "gofmt"));
    let mut found = reported(&module, &["-c", "cfg/x.yml", "./..."]);
    found.retain(|f| f.starts_with("gofmt:"));
    assert_eq!(found, ["gofmt:../a.go", "gofmt:../axgo.go", "gofmt:../y/sub/s.go"]);

    let gomod = format!("run: {{relative-path-mode: gomod}}\n{}", config("^sub/", "gofmt"));
    let module = Module::new("cfg/x.yml", &gomod);
    assert_eq!(formatted(&module, "sub", &["-c", "../cfg/x.yml", ".", "../a.go"]), "a.go");
}

/// `ShortestRelPath` resolves the config file before its directory is taken.
#[cfg(unix)]
#[test]
fn a_config_that_is_a_symlink_has_the_directory_of_its_target() {
    let linked = |patterns| {
        let module = Module::new("cfg/x.yml", &config(patterns, "gofmt"));
        std::os::unix::fs::symlink("cfg/x.yml", module.root().join(".golangci.yml")).unwrap();
        module
    };
    assert_eq!(formatted(&linked("^sub/"), ".", &[]), ALL);
    let module = linked(r"'^\.\./sub/'");
    let mut found = reported(&module, &["./..."]);
    found.retain(|f| f.starts_with("gofmt:"));
    assert_eq!(found, ["gofmt:../a.go", "gofmt:../axgo.go", "gofmt:../y/sub/s.go"]);
    assert_eq!(formatted(&module, ".", &[]), "a.go axgo.go y/sub/s.go");
}

#[test]
fn run_excludes_the_formatters_only() {
    let module = Module::new(".golangci.yml", &config("^sub/", "gofmt"));
    let errcheck = FILES.map(|f| format!("errcheck:{f}"));
    let mut want = errcheck.to_vec();
    want.extend(["a.go", "axgo.go", "y/sub/s.go"].map(|f| format!("gofmt:{f}")));
    assert_eq!(reported(&module, &["./..."]), want);
    // The formatters are gone, their exclusions exclude nothing of errcheck's.
    assert_eq!(reported(&module, &["--enable-only=errcheck", "./..."]), errcheck);

    // `--fix` leaves an excluded file alone.
    reported(&module, &["--fix", "./..."]);
    assert_eq!(module.changed(), "a.go axgo.go y/sub/s.go");
}

#[test]
fn a_pattern_go_does_not_compile_is_refused() {
    const GLOB: &str = "error parsing regexp: missing argument to repetition operator: `*`";
    let module = Module::new(".golangci.yml", &config("'*.go'", "gofmt"));
    let as_rule = format!("can't load config: error in exclude rule #0: invalid path regex: {GLOB}");
    for args in [&["run"][..], &["fmt"], &["linters"], &["run", "--enable-only=errcheck"]] {
        let stderr = stderr_of_refusal(&module, args);
        assert!(stderr.contains(&as_rule), "{args:?}: {stderr}");
    }

    // With no formatter enabled it is no rule: `run` never reads it.
    let module = Module::new(".golangci.yml", &config("'*.go'", ""));
    assert_eq!(reported(&module, &["./..."]), FILES.map(|f| format!("errcheck:{f}")));
    let stderr = stderr_of_refusal(&module, &["fmt"]);
    let want = format!("build walk options: compile path pattern \"*.go\": {GLOB}");
    assert!(stderr.contains(&want), "{stderr}");
    let stderr = stderr_of_refusal(&module, &["fmt", "-E", "gofmt"]);
    assert!(stderr.contains(&as_rule), "{stderr}");
}

/// An empty pattern matches every path, but as a rule it is no condition.
#[test]
fn an_empty_pattern() {
    let module = Module::new(".golangci.yml", &config("''", "gofmt"));
    for args in [["run"], ["fmt"]] {
        let stderr = stderr_of_refusal(&module, &args);
        assert!(stderr.contains("error in exclude rule #0: at least 2 of"), "{stderr}");
    }
    let module = Module::new(".golangci.yml", &config("''", ""));
    assert_eq!(formatted(&module, ".", &[]), "");
}

/// `fmt` validates the parts of the config it does not use.
#[test]
fn fmt_validates_the_whole_config() {
    for (config, want) in [
        ("linters: {enable: [gofmt]}", "gofmt is a formatter"),
        ("linters: {enable: [typecheck]}", "typecheck is not a linter"),
        ("linters: {exclusions: {presets: [x]}}", "invalid preset: x"),
        ("output: {path-mode: rel}", "unsupported output path mode \"rel\""),
        ("formatters: {enable: [nope]}", "nope is not a formatter"),
    ] {
        let module = Module::new(".golangci.yml", &format!("{config}\n"));
        let stderr = stderr_of_refusal(&module, &["fmt"]);
        assert!(stderr.contains(&format!("can't load config: {want}")), "{config}: {stderr}");
    }
    // `fmt` does not know the linters, and `-E` replaces the bad list.
    let module = Module::new(".golangci.yml", "linters: {enable: [nope]}\n");
    assert_eq!(formatted(&module, ".", &[]), ALL);
    let module = Module::new(".golangci.yml", "formatters: {enable: [nope]}\n");
    assert_eq!(formatted(&module, ".", &["-E", "gofmt"]), ALL);
}

#[test]
fn linters_exclusions_paths_are_compiled_by_run_only() {
    for key in ["paths", "paths-except"] {
        let config = format!("linters: {{exclusions: {{{key}: ['(']}}}}\n");
        let module = Module::new(".golangci.yml", &config);
        let stderr = stderr_of_refusal(&module, &["run"]);
        let want = "Running error: can't compile regexp \\\"(\\\": \
                    error parsing regexp: missing closing ): `(`\"";
        assert_eq!(stderr.lines().filter(|l| l.contains("regex")).count(), 1, "{stderr}");
        assert!(stderr.contains(want), "{stderr}");
        // What is wrong with the packages comes first.
        fs::create_dir(module.root().join("empty")).unwrap();
        let out = module.guff_in(".", &["run", "./empty/..."]);
        assert_eq!(out.status.code(), Some(5), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(module.guff_in(".", &["linters"]).status.success());
        assert_eq!(formatted(&module, ".", &[]), ALL);
    }
}
