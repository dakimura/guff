//! goimports reads the names of packages from the modules of the working
//! directory. Only a process of its own has one, so this runs `guff fmt`, with
//! no `goimports` to fall back to. The answers were measured with golangci-lint
//! 2.16.0; where guff has none, the file is left alone.

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

/// A cgo file: `C.N` makes goimports look at the names of the imports.
const CGO: &str = "package p\n\n// int N;\nimport \"C\"\n\nimport (\n\t\"example.com/dep/odd\"\n)\n\nvar _ = strange.X + C.N\n";

fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// `guff fmt` with goimports, in `cwd`.
fn guff(root: &Path, cwd: &str, env: &[(&str, &str)]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_guff"));
    for var in ["GOFLAGS", "GOWORK", "GO111MODULE"] {
        cmd.env_remove(var);
    }
    cmd.current_dir(root.join(cwd))
        .env("PATH", root.join("nothing"))
        .env("GOENV", "off")
        .env("GOROOT", root.join("go"))
        .env("GOMODCACHE", root.join("mod"))
        .envs(env.iter().copied())
        .args(["fmt", "--enable", "goimports"]);
    cmd
}

/// What `guff fmt <file>` makes of the file `m/<name>` when run in `cwd`.
fn formatted(root: &Path, cwd: &str, name: &str, env: &[(&str, &str)]) -> String {
    let file = root.join("m").join(name);
    let before = fs::read_to_string(&file).unwrap();
    let out = guff(root, cwd, env).arg(&file).output().expect("run guff");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let after = fs::read_to_string(&file).unwrap();
    fs::write(&file, before).unwrap();
    after
}

fn tree() -> TempDir {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    write(root, "m/go.mod", "module example.com/m\n\ngo 1.26\n\nrequire example.com/dep v1.0.0\n");
    write(root, "m/go.sum", "example.com/dep v1.0.0 h1:x=\n");
    write(root, "m/p/a.go", CGO);
    write(root, "mod/example.com/dep@v1.0.0/odd/a.go", "package strange\n\nconst X = 1\n");
    // What the go command makes of a go.mod depends on its version.
    write(root, "go/VERSION", "go1.27.5\n");
    write(root, "go/src/fmt/print.go", "package fmt\n");
    write(root, "other/go.mod", "module example.com/other\n");
    tmp
}

#[test]
fn names_come_from_the_module_of_the_working_directory() {
    let tmp = tree();
    let named = CGO.replace("\t\"example.com/dep", "\tstrange \"example.com/dep");
    let run = |cwd: &str, env: &[(&str, &str)]| formatted(tmp.path(), cwd, "p/a.go", env);
    assert_eq!(run("m", &[]), named);
    assert_eq!(run("m/p", &[]), named);
    assert_eq!(run("m", &[("GOFLAGS", "-modcacherw")]), named);
    // The other module does not require it: it goes by the name that its path
    // suggests, and is taken for unused.
    assert_eq!(run("other", &[]), CGO.replace("import (\n\t\"example.com/dep/odd\"\n)\n\n", ""));
    // One that go.mod alone does not give.
    for env in [("GOFLAGS", "-mod=mod"), ("GOWORK", "off"), ("GO111MODULE", "off")] {
        assert_eq!(run("m", &[env]), CGO, "{env:?}");
    }
}

/// `log` may be the sibling's import, whose name is not known here. Upstream
/// adds that one, and the standard library's would be wrong.
#[test]
fn an_unknown_sibling_import_leaves_a_cgo_file_alone() {
    let tmp = tree();
    let root = tmp.path();
    write(root, "go.work", "go 1.26\n\nuse (\n\t./m\n\t./log2\n)\n");
    write(root, "log2/go.mod", "module example.com/log2\n\ngo 1.26\n");
    write(root, "log2/a.go", "package log\n\nfunc Println() {}\n");
    write(root, "m/q/b.go", "package q\n\nimport \"example.com/log2\"\n\nfunc g() { log.Println() }\n");
    let src = "package q\n\nimport \"C\"\n\nfunc f() { log.Println(C.N) }\n";
    write(root, "m/q/a.go", src);
    assert_eq!(formatted(root, "m", "q/a.go", &[]), src);
    write(root, "m/q/b.go", "package q\n");
    let added = formatted(root, "m", "q/a.go", &[]);
    assert!(added.contains("import \"log\"\n"), "{added}");
}

/// The package is called `log` for the first file, and is none for the last:
/// gofmt has moved `+build ignore` to where it counts. Nothing that was found
/// out before then, for the first file or ahead of the turn of the last, may
/// be used for that one.
#[test]
fn a_name_does_not_outlive_the_file_that_gave_it() {
    let tmp = tree();
    let root = tmp.path();
    write(root, "go.work", "go 1.26\n\nuse ./m\n");
    write(root, "m/a/a.go", "// +build ignore\npackage log\n\nfunc Foo() {}\n");
    let src = "package b\n\nimport \"example.com/m/a\"\n\nfunc f() { log.Foo() }\n";
    write(root, "m/b/b.go", src);
    write(root, "m/0/0.go", src);
    let out = guff(root, "m", &[]).args(["--enable", "gofmt", "."]).output().expect("run guff");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(fs::read_to_string(root.join("m/a/a.go")).unwrap().starts_with("//go:build ignore\n"));
    let named = src.replace("import ", "import log ");
    assert_eq!(fs::read_to_string(root.join("m/0/0.go")).unwrap(), named);
    assert_eq!(fs::read_to_string(root.join("m/b/b.go")).unwrap(), src);
}
