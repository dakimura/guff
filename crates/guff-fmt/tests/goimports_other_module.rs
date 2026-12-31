//! goimports on files outside the module of the working directory, which only
//! `fmt` gets to: upstream resolves names in the module of the working
//! directory all the same.
//!
//! What it writes was measured with `imports.Process` of x/tools v0.53.0
//! (golangci-lint 2.16.0) on trees of these shapes.
#![cfg(unix)]

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

struct World(PathBuf, #[allow(dead_code)] tempfile::TempDir);

impl World {
    /// A module `e.com/m` in `m` and another, `nest`, in `m/nest`.
    fn new(nest: &str, requires: &str, files: &[(&str, &str)]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let world = Self(std::fs::canonicalize(tmp.path()).unwrap(), tmp);
        std::fs::create_dir_all(world.0.join("cache")).unwrap();
        world.write("m/go.mod", &format!("module e.com/m\n\ngo 1.22\n\n{requires}"));
        world.write("m/nest/go.mod", &format!("module {nest}\n\ngo 1.22\n"));
        for (name, text) in files {
            let package = format!("package {text}\n\nfunc New() int {{ return 0 }}\n");
            world.write(name, if name.ends_with(".go") { &package } else { text });
        }
        world
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// The import specs in `m/nest/file/p.go` afterwards, which first has
    /// `imports` and uses `used`. `None` where guff leaves it to `goimports`.
    fn imports_with(&self, imports: &[&str], used: &str, env: &[(&str, &str)]) -> Option<Vec<String>> {
        self.imports_in("nest/file/p.go", "m", imports, used, env)
    }

    /// Those in `m/<file>`, with the working directory `cwd`.
    fn imports_in(&self, file: &str, cwd: &str, imports: &[&str], used: &str, env: &[(&str, &str)]) -> Option<Vec<String>> {
        let (path, cwd) = (self.0.join("m").join(file), self.0.join(cwd));
        let mut src = "package file\n\n".to_string();
        src.extend(imports.iter().map(|i| format!("import \"{i}\"\n")));
        src.push_str(&format!("\nvar _ = {used}\n"));
        self.write(&format!("m/{file}"), &src);
        let mut child = Command::new(env!("CARGO_BIN_EXE_guff-fmt-native"))
            .args(["goimports", "--filename"])
            .arg(path)
            .current_dir(&cwd)
            .envs([("PWD", cwd), ("GOMODCACHE", self.0.join("cache")), ("GUFF_CACHE", self.0.join("gc"))])
            .envs(["GOFLAGS", "GOWORK", "GO111MODULE", "GOTOOLCHAIN"].map(|name| (name, "")))
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(src.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let spec = |line: &str| line.contains('"').then(|| line.trim().trim_start_matches("import ").replace('"', ""));
        out.status.success().then(|| text.lines().filter_map(spec).collect())
    }

    fn imports(&self, imports: &[&str], used: &str) -> Option<Vec<String>> {
        self.imports_with(imports, used, &[])
    }
}

fn some(imports: &[&str]) -> Option<Vec<String>> {
    Some(imports.iter().map(|i| i.to_string()).collect())
}

#[test]
fn packages_of_its_own_module() {
    let own = [("m/nest/go-u/a.go", "real"), ("m/nest/dag/a.go", "dag"), ("m/internal/hid/a.go", "hid")];
    let world = World::new("e.com/m/nest", "", &own);
    // It is not in the build list, so the import goes by the name that its path
    // suggests, and is taken for unused.
    assert_eq!(world.imports(&["e.com/m/nest/go-u"], "real.New"), some(&[]));
    assert_eq!(world.imports(&["e.com/m/nest/dag"], "dag.New"), some(&["e.com/m/nest/dag"]));
    // The search finds it by its place.
    assert_eq!(world.imports(&[], "dag.New"), some(&["e.com/m/nest/dag"]));
    assert_eq!(world.imports(&[], "dag.Other"), some(&[]));
    assert_eq!(world.imports(&[], "hid.New"), some(&["e.com/m/internal/hid"]));
    // The same path stands for a package of the other module.
    let world = World::new("e.com/m", "", &[("m/go-u/a.go", "one"), ("m/nest/go-u/a.go", "two")]);
    assert_eq!(world.imports(&["e.com/m/go-u"], "two.New"), some(&[]));
    assert_eq!(world.imports(&["e.com/m/go-u"], "one.New"), some(&["one e.com/m/go-u"]));
}

/// As in the modules of Dagger, whose `internal/dagger` is generated.
#[test]
fn a_package_that_is_not_there_and_one_of_a_replacement() {
    let requires = "require d.io/d v0.0.0\n\nreplace d.io/d => ./sdk\n";
    let world = World::new("dagger/x", requires, &[("m/sdk/dag/a.go", "dag"), ("m/sdk/go.mod", "module d.io/d\n")]);
    let made = "dagger/x/internal/dagger";
    assert_eq!(world.imports(&[made], "dagger.X\nvar _ = dag.New"), some(&[made, "d.io/d/dag"]));
    assert_eq!(world.imports(&[made], "dagger.X\nvar _ = dag.Other"), some(&[made]));
}

#[test]
fn modules_that_the_working_directory_requires() {
    let dep = [("cache/e.com/d@v1.0.0/go-k/a.go", "real"), ("m/go.sum", "e.com/d v1.0.0 h1:x=\n")];
    let import = "e.com/d/go-k";
    let required = World::new("e.com/m/nest", "require e.com/d v1.0.0\n", &dep);
    assert_eq!(required.imports(&[import], "real.New"), some(&["real e.com/d/go-k"]));
    // By the file's go.mod alone.
    let world = World::new("e.com/m/nest", "", &dep[..1]);
    world.write("m/nest/go.mod", "module e.com/m/nest\n\ngo 1.22\n\nrequire e.com/d v1.0.0\n");
    world.write("m/nest/go.sum", "e.com/d v1.0.0 h1:x=\n");
    assert_eq!(world.imports(&[import], "real.New"), some(&[]));

    // Another version of the module that the file is in.
    let nest = [("cache/e.com/m/nest@v1.0.0/dag/a.go", "other"), ("m/go.sum", "e.com/m/nest v1.0.0 h1:x=\n"), ("m/nest/dag/a.go", "dag")];
    let world = World::new("e.com/m/nest", "require e.com/m/nest v1.0.0\n", &nest);
    assert_eq!(world.imports(&["e.com/m/nest/dag"], "other.New"), some(&["other e.com/m/nest/dag"]));
}

#[test]
fn left_to_goimports_where_the_go_command_decides() {
    let own = [("m/nest/go-u/a.go", "real")];
    let world = World::new("e.com/m/nest", "", &own);
    let ask = |env: &[(&str, &str)]| world.imports_with(&["e.com/q/go-k"], "real.New", env);
    assert_eq!(ask(&[]), some(&[]));
    for env in [("GOFLAGS", "-mod=mod"), ("GOWORK", "off")] {
        assert_eq!(ask(&[env]), None, "{env:?}");
    }
    // It refuses the go.mod, and upstream changes no import.
    let refused = World::new("e.com/m/nest", "frobnicate x\n", &own);
    assert_eq!(refused.imports(&["e.com/m/nest/go-u"], "real.New"), None);
    // Or the vendor directory.
    world.write("m/vendor/x/a.go", "package x\n");
    assert_eq!(world.imports(&["e.com/m/nest/go-u"], "real.New"), None);
    // A go.work between the working directory and the root of its module.
    let world = World::new("e.com/m/nest", "", &own);
    world.write("m/c/go.work", "go 1.22\n\nuse ../nest\n");
    let ask = |cwd: &str| world.imports_in("nest/file/p.go", cwd, &["e.com/m/nest/go-u"], "real.New", &[]);
    assert_eq!(ask("m"), some(&[]));
    // Upstream keeps the import: the workspace has the module of the file.
    assert_eq!(ask("m/c"), None);
}

#[test]
fn a_go_mod_or_vendor_directory_that_is_out_of_date() {
    let requires = "require (\n\te.com/a v1.0.0\n\te.com/d v1.0.0\n)\n";
    let own = [("m/nest/go-u/a.go", "real"), ("m/go.sum", "e.com/a v1.0.0 h1:x=\ne.com/d v1.0.0 h1:x=\n")];
    let world = World::new("e.com/m/nest", requires, &own);
    let ask = |version: &str| {
        let go_mod = format!("module e.com/a\n\ngo 1.22\n\nrequire e.com/d {version}\n");
        world.write("cache/cache/download/e.com/a/@v/v1.0.0.mod", &go_mod);
        world.imports(&["e.com/m/nest/go-u"], "real.New")
    };
    assert_eq!(ask("v1.0.0"), some(&[]));
    assert_eq!(ask("v1.1.0"), None);

    let vendored = [("m/vendor/e.com/d/go-k/a.go", "real")];
    let world = World::new("e.com/m/nest", "require e.com/d v1.0.0\n", &vendored);
    let ask = |more: &str| {
        let modules = format!("# e.com/d v1.0.0\n## explicit; go 1.22\ne.com/d/go-k\n{more}");
        world.write("m/vendor/modules.txt", &modules);
        world.imports(&["e.com/d/go-k"], "real.New")
    };
    assert_eq!(ask(""), some(&["real e.com/d/go-k"]));
    assert_eq!(ask("# e.com/z v1.0.0 => ./q\n"), None);
}

/// `modsByModPath` has the modules with the most path elements first, and goes
/// by string prefix.
#[test]
fn the_module_with_the_longer_path_comes_first() {
    let requires = "require e.com/m/nest v0.0.0\n\nreplace e.com/m/nest => ./o\n";
    let packages = [("m/deep/go-u/a.go", "one"), ("m/o/go-u/a.go", "two"), ("m/o/go.mod", "module e.com/m/deep\n")];
    let world = World::new("e.com/z", &requires.replace("m/nest", "m/deep"), &packages);
    assert_eq!(world.imports(&["e.com/m/deep/go-u"], "two.New"), some(&["two e.com/m/deep/go-u"]));
    // `dx/go-k` of `e.com/a`, `x/go-k` of `e.com/a/d`.
    let cached = [
        ("cache/e.com/a@v1.0.0/dx/go-k/a.go", "two"),
        ("cache/e.com/a/d@v1.0.0/x/go-k/a.go", "one"),
        ("m/go.sum", "e.com/a v1.0.0 h1:x=\ne.com/a/d v1.0.0 h1:x=\n"),
    ];
    let world = World::new("e.com/z", "require (\n\te.com/a v1.0.0\n\te.com/a/d v1.0.0\n)\n", &cached);
    assert_eq!(world.imports(&["e.com/a/dx/go-k"], "one.New"), some(&["one e.com/a/dx/go-k"]));
}

/// `e.com/a`, which only go.sum has, comes before `e.com/ab` or after it, and has
/// no `b/go-k`: the package is called `log`, and stays imported.
#[test]
fn a_module_of_go_sum_whose_path_the_import_starts_with() {
    let cached = [
        ("cache/e.com/ab@v1.0.0/go-k/a.go", "log"),
        ("cache/e.com/a@v1.0.0/a.go", "a"),
        ("m/go.sum", "e.com/a v1.0.0 h1:x=\ne.com/ab v1.0.0 h1:x=\n"),
    ];
    let world = World::new("e.com/m/nest", "require e.com/ab v1.0.0\n", &cached);
    for file in ["file/p.go", "nest/file/p.go"] {
        let ask = || world.imports_in(file, "m", &["e.com/ab/go-k"], "log.New", &[]);
        assert_eq!(ask(), some(&["log e.com/ab/go-k"]), "{file}");
    }
    // Which one upstream takes hangs on the build list.
    world.write("cache/e.com/a@v1.0.0/b/go-k/a.go", "package other\n");
    assert_eq!(world.imports(&["e.com/ab/go-k"], "log.New"), None);
}

/// Upstream adds `inner/dag`: by its place below the replacement, which is
/// what the module there is called.
#[test]
fn a_module_nested_in_a_replacement_outside_the_main_module() {
    let requires = "require e.com/l v0.0.0\n\nreplace e.com/l => ../lib\n";
    let packages = [("lib/l.go", "l"), ("lib/go.mod", "module e.com/l\n"), ("lib/inner/dag/a.go", "dag"), ("m/x/dag/a.go", "dag")];
    let world = World::new("e.com/z", requires, &packages);
    let far = world.0.join("1/2/3/4/5/6/7/8/9/cache");
    let ask = |own: &str| {
        world.write("lib/inner/go.mod", &format!("module {own}\n"));
        world.imports_in("../lib/file/p.go", "m", &[], "dag.New", &[("GOMODCACHE", far.to_str().unwrap())])
    };
    assert_eq!(ask("inner"), None);
    assert_eq!(ask("e.com/other"), some(&["e.com/m/x/dag"]));
}
