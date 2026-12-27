//! `guff run` keeps the formatters' answers in its cache. They must not outlive
//! what they were made from: here the module of gci's `localmodule` section and
//! the settings of a formatter. What goimports reads is covered in guff-fmt
//! (`an_answer_does_not_outlive_the_files_it_was_made_from`).

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

fn config(formatter: &str, settings: &str) -> String {
    format!(
        "version: \"2\"\nlinters:\n  default: none\n  enable: [misspell]\n\
         formatters:\n  enable: [{formatter}]\n  settings:\n    {formatter}: {settings}\n"
    )
}

fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn guff(dir: &Path, cache: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_guff"))
        .current_dir(dir)
        .env("GUFF_CACHE", cache)
        // Set by `go generate` and the like; upstream does not look at it.
        .env("GOMOD", "/no/such/go.mod")
        .args(["run", "--issues-exit-code", "0", "--out-format", "json"])
        .args(args)
        .output()
        .expect("run guff")
}

/// `file:line` of each issue, the same from a cache that earlier runs filled
/// and from an empty one.
fn issues(dir: &Path, cache: &Path, args: &[&str]) -> Vec<String> {
    let read = |cache: &Path| {
        let out = guff(dir, cache, args);
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
        let v: serde_json::Value =
            serde_json::from_str(stdout.lines().next().expect("json line")).expect("json");
        v["Issues"]
            .as_array()
            .expect("Issues")
            .iter()
            .map(|i| {
                let file = i["Pos"]["Filename"].as_str().unwrap().replace('\\', "/");
                format!("{file}:{}", i["Pos"]["Line"])
            })
            .collect::<Vec<_>>()
    };
    let warm = read(cache);
    let empty = TempDir::new().unwrap();
    assert_eq!(warm, read(empty.path()), "cached and uncached");
    warm
}

/// Two local-looking imports, one group each: right while `ex.com/b` is the
/// module, and wrong while `ex.com/a` is. The findings are golangci-lint
/// 2.16.0's, from the root and from a subdirectory.
#[test]
fn gci_localmodule_follows_go_mod() {
    let tmp = TempDir::new().unwrap();
    let (root, cache) = (tmp.path().join("m"), tmp.path().join("cache"));
    write(&root, ".golangci.yml", &config("gci", "{sections: [standard, default, localmodule]}"));
    // The module named, and the other one as its dependency in `dep`.
    let set_module = |module: &str, other: &str| {
        let go_mod = format!(
            "module {module}\n\ngo 1.26\n\nrequire {other} v0.0.0\n\nreplace {other} => ./dep\n"
        );
        write(&root, "go.mod", &go_mod);
        write(&root, "dep/go.mod", &format!("module {other}\n\ngo 1.26\n"));
    };
    write(&root, "x/x.go", "package x\n\nvar V = 1\n");
    write(&root, "dep/x/x.go", "package x\n\nvar V = 1\n");
    let user = "package k\n\nimport (\n\t\"fmt\"\n\n\tax \"ex.com/a/x\"\n\n\tbx \"ex.com/b/x\"\n)\n\nvar _ = fmt.Sprint(ax.V, bx.V)\n";
    write(&root, "sub/k/k.go", user);
    let (all, k): (&[&str], &[&str]) = (&["./..."], &["./k"]);
    let sub = root.join("sub");

    set_module("ex.com/b", "ex.com/a");
    assert_eq!(issues(&root, &cache, all), [""; 0]);
    assert_eq!(issues(&sub, &cache, k), [""; 0]);
    set_module("ex.com/a", "ex.com/b");
    assert_eq!(issues(&root, &cache, all), ["sub/k/k.go:6"]);
    assert_eq!(issues(&sub, &cache, k), ["sub/k/k.go:6"]);
    set_module("ex.com/b", "ex.com/a");
    assert_eq!(issues(&root, &cache, all), [""; 0]);
}

/// A workspace root is in no module: golangci-lint gives up there, too.
#[test]
fn gci_localmodule_needs_a_module() {
    let tmp = TempDir::new().unwrap();
    let (root, cache) = (tmp.path().join("w"), tmp.path().join("cache"));
    write(&root, ".golangci.yml", &config("gci", "{sections: [standard, localmodule]}"));
    write(&root, "go.work", "go 1.26\n\nuse ./a\n");
    write(&root, "a/go.mod", "module ex.com/a\n\ngo 1.26\n");
    write(&root, "a/a.go", "package a\n");
    let out = guff(&root, &cache, &["./a/..."]);
    assert_eq!(out.status.code(), Some(3));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("could not find module path for `localModule`"), "{stderr}");
}

/// `golines` is an external tool: a stand-in whose answer is its `-m`.
#[cfg(unix)]
#[test]
fn a_changed_setting_is_a_new_question() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("m");
    write(&root, "go.mod", "module m\n\ngo 1.26\n");
    write(&root, "a.go", "package m\n");
    let tool = tmp.path().join("bin/golines");
    write(tmp.path(), "bin/golines", "#!/bin/sh\ncat\n[ \"$2\" -lt 50 ] && echo '// long'\nexit 0\n");
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::join_paths(
        std::iter::once(tmp.path().join("bin"))
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let count = |max_len: u32| {
        write(&root, ".golangci.yml", &config("golines", &format!("{{max-len: {max_len}}}")));
        let out = Command::new(env!("CARGO_BIN_EXE_guff"))
            .current_dir(&root)
            .env("GUFF_CACHE", tmp.path().join("cache"))
            .env("PATH", &path)
            .args(["run", "--issues-exit-code", "0", "--out-format", "json", "./..."])
            .output()
            .expect("run guff");
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        stdout.matches("\"FromLinter\":\"golines\"").count()
    };
    assert_eq!([count(100), count(40), count(100), count(40)], [0, 1, 0, 1]);
}
