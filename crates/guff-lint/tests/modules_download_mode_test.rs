//! `run.modules-download-mode` / `--modules-download-mode` — golangci's
//! `PackageLoader.makeBuildFlags` passes it to go/packages as `-mod=<mode>`,
//! and `Run.Validate` accepts only `mod`, `readonly` and `vendor`.
//!
//! The module below requires `example.com/dep`, replaced by `./dep`, and also
//! carries a `vendor/` copy of it whose `F` returns no error. `-mod=vendor`
//! (cmd/go's default here) type-checks against the vendored copy, so errcheck
//! has nothing to say; `-mod=readonly` and `-mod=mod` read `./dep`, whose `F`
//! returns an error that `a.G` drops. guff used to parse the key and never
//! pass it on, so it always answered as `vendor` did. Every expectation below
//! is what golangci-lint 2.15.0 printed for the same tree.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn write(root: &Path, rel: &str, body: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, body).unwrap();
}

const ERRCHECK_ONLY: &str =
    "version: \"2\"\nlinters:\n  default: none\n  enable: [errcheck]\n";

fn module(name: &str, vendored: bool) -> PathBuf {
    let root = std::env::temp_dir().join(format!("guff-mod-mode-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    write(
        &root,
        "go.mod",
        "module example.com/m\n\ngo 1.22\n\nrequire example.com/dep v0.0.0\n\nreplace example.com/dep => ./dep\n",
    );
    write(&root, "dep/go.mod", "module example.com/dep\n\ngo 1.22\n");
    write(&root, "dep/dep.go", "package dep\n\nfunc F() error { return nil }\n");
    write(
        &root,
        "a/a.go",
        "package a\n\nimport \"example.com/dep\"\n\nfunc G() {\n\tdep.F()\n}\n",
    );
    if vendored {
        write(
            &root,
            "vendor/example.com/dep/dep.go",
            "package dep\n\nfunc F() int { return 0 }\n",
        );
        write(
            &root,
            "vendor/modules.txt",
            "# example.com/dep v0.0.0 => ./dep\n## explicit; go 1.22\nexample.com/dep\n# example.com/dep => ./dep\n",
        );
    }
    root
}

fn run(root: &Path, config: Option<&str>, args: &[&str]) -> Output {
    run_env(root, config, args, &[])
}

fn run_env(root: &Path, config: Option<&str>, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_guff"));
    cmd.envs(env.iter().copied());
    cmd.args(["run", "--no-cache"]);
    match config {
        Some(body) => {
            let path = root.join("guff-test.yml");
            fs::write(&path, body).unwrap();
            cmd.arg("-c").arg(path);
        }
        None => {
            cmd.args(["--no-config", "--default=none", "-E", "errcheck"]);
        }
    }
    cmd.args(args)
        .arg("./...")
        .env("GUFF_CACHE", root.join(".cache"))
        .current_dir(root)
        .output()
        .expect("spawn guff")
}

const FINDING: &str = "a/a.go:6:7: Error return value of `dep.F` is not checked (errcheck)";

/// `(exit code, whether the errcheck finding was printed)`.
fn outcome(out: &Output) -> (Option<i32>, bool) {
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.code() == Some(0) || out.status.code() == Some(1),
        "status={:?}\nstdout={stdout}\nstderr={}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code(), stdout.contains(FINDING))
}

#[test]
fn the_mode_picks_the_vendored_or_the_replaced_copy() {
    let root = module("vendored", true);
    // Unset is cmd/go's default, which is `vendor` next to vendor/modules.txt.
    assert_eq!(outcome(&run(&root, None, &[])), (Some(0), false));
    for (mode, want) in [
        ("vendor", (Some(0), false)),
        ("readonly", (Some(1), true)),
        ("mod", (Some(1), true)),
        // `--modules-download-mode=` is no flag value at all.
        ("", (Some(0), false)),
    ] {
        let flag = format!("--modules-download-mode={mode}");
        assert_eq!(outcome(&run(&root, None, &[&flag])), want, "flag {mode:?}");
        let cfg = format!("{ERRCHECK_ONLY}run:\n  modules-download-mode: \"{mode}\"\n");
        assert_eq!(outcome(&run(&root, Some(&cfg), &[])), want, "config {mode:?}");
    }
    // The flag overrides the file (viper binds it to the same key).
    let vendor_cfg = format!("{ERRCHECK_ONLY}run:\n  modules-download-mode: vendor\n");
    let readonly_cfg = format!("{ERRCHECK_ONLY}run:\n  modules-download-mode: readonly\n");
    assert_eq!(
        outcome(&run(&root, Some(&vendor_cfg), &["--modules-download-mode=readonly"])),
        (Some(1), true)
    );
    assert_eq!(
        outcome(&run(&root, Some(&readonly_cfg), &["--modules-download-mode=vendor"])),
        (Some(0), false)
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn without_a_vendor_directory_only_vendor_fails() {
    let root = module("unvendored", false);
    assert_eq!(outcome(&run(&root, None, &[])), (Some(1), true));
    for mode in ["readonly", "mod"] {
        let flag = format!("--modules-download-mode={mode}");
        assert_eq!(outcome(&run(&root, None, &[&flag])), (Some(1), true), "{mode}");
    }
    // `go list` refuses the load; golangci-lint reports it as a running error.
    let out = run(&root, None, &["--modules-download-mode=vendor"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("go: inconsistent vendoring in "),
        "stderr={stderr}"
    );
    assert!(!String::from_utf8_lossy(&out.stdout).contains(FINDING));
    let _ = fs::remove_dir_all(&root);
}

/// The native lister takes the two modes that are cmd/go's default anyway
/// (`GUFF_NATIVE_LIST=force` fails the run if it bails instead).
#[test]
fn the_default_mode_spelled_out_is_still_listed_natively() {
    let force = [("GUFF_NATIVE_LIST", "force")];
    let root = module("native-vendored", true);
    let out = run_env(&root, None, &["--modules-download-mode=vendor"], &force);
    assert_eq!(outcome(&out), (Some(0), false));
    let _ = fs::remove_dir_all(&root);
    let root = module("native-unvendored", false);
    let out = run_env(&root, None, &["--modules-download-mode=readonly"], &force);
    assert_eq!(outcome(&out), (Some(1), true));
    // `mod` may rewrite go.mod, so it is left to `go list`.
    let out = run_env(&root, None, &["--modules-download-mode=mod"], &force);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "stderr={stderr}");
    assert!(stderr.contains("-mod=mod differs from the default here"), "stderr={stderr}");
    let _ = fs::remove_dir_all(&root);
}

const INVALID: &str =
    "can't load config: invalid modules download path bogus, only (mod|readonly|vendor) allowed";

fn refused_with(out: &Output, msg: &str) {
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "stderr={stderr}");
    assert!(stderr.contains(msg), "want {msg:?}\nstderr={stderr}");
    assert!(out.stdout.is_empty(), "stdout={}", String::from_utf8_lossy(&out.stdout));
}

#[test]
fn an_unknown_mode_is_refused_before_anything_runs() {
    let root = module("invalid", true);
    refused_with(&run(&root, None, &["--modules-download-mode=bogus"]), INVALID);
    let bogus = format!("{ERRCHECK_ONLY}run:\n  modules-download-mode: bogus\n");
    refused_with(&run(&root, Some(&bogus), &[]), INVALID);
    // A valid file value does not save a bad flag, and the reverse.
    let vendor_cfg = format!("{ERRCHECK_ONLY}run:\n  modules-download-mode: vendor\n");
    refused_with(
        &run(&root, Some(&vendor_cfg), &["--modules-download-mode=bogus"]),
        INVALID,
    );
    let ok = run(&root, Some(&bogus), &["--modules-download-mode=vendor"]);
    assert_eq!(outcome(&ok), (Some(0), false));
    // `Run.Validate` runs before `Output.Validate`; the base path (relative
    // path mode) is computed before either.
    refused_with(
        &run(
            &root,
            Some(&format!("{bogus}output:\n  sort-order: [zz]\n")),
            &[],
        ),
        INVALID,
    );
    refused_with(
        &run(
            &root,
            Some(&format!("{bogus}  relative-path-mode: zz\n")),
            &[],
        ),
        "can't load config: get base path: unknown relative path mode: zz",
    );
    let _ = fs::remove_dir_all(&root);
}
