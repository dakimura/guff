//! Editing a file must never be answered with the package list from before
//! the edit, whichever lister made it and wherever the file is.
//!
//! Two caches hold package lists: the native lister's and the one of
//! `go list` answers. The keys of both have the *names* of the `.go` files
//! under the patterns. The native one also checked the files of the packages
//! it had listed, which left out a directory whose files the build excluded
//! altogether; the other checked nothing, so `guff run a.go` kept the imports
//! `a.go` had on the first run.
//!
//! The expected value is always a run with an empty cache, and what it reports
//! is asserted too, so that two runs agreeing on nothing cannot pass.

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

/// One errcheck finding.
const ONE: &str = "package a\n\nfunc F() error { return nil }\n\nfunc G() { F() }\n";
/// The same, and a second one when `b.B` returns an error.
const CALLS_B: &str = "package a\n\nimport \"ex.com/m/b\"\n\nfunc F() error { return nil }\n\nfunc G() {\n\tF()\n\tb.B()\n}\n";
const B: &str = "package b\n\nfunc B() error { return nil }\n";

const NATIVE: &str = "on";
const GO_LIST: &str = "off";

struct Tree {
    tmp: TempDir,
    /// Where guff runs, relative to the tree.
    cwd: &'static str,
    /// `GUFF_NATIVE_LIST`.
    lister: &'static str,
    args: Vec<&'static str>,
    env: Vec<(&'static str, &'static str)>,
}

impl Tree {
    /// A module `ex.com/m` in `m`, linted from its root with `args`.
    fn new(lister: &'static str, args: &[&'static str], files: &[(&str, &str)]) -> Self {
        let t = Self {
            tmp: TempDir::new().unwrap(),
            cwd: "m",
            lister,
            args: args.to_vec(),
            env: Vec::new(),
        };
        t.write("m/go.mod", "module ex.com/m\n\ngo 1.22\n");
        for (name, body) in files {
            t.write(name, body);
        }
        t
    }

    fn write(&self, name: &str, body: &str) {
        let p = self.tmp.path().join("t").join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }

    fn remove(&self, name: &str) {
        fs::remove_file(self.tmp.path().join("t").join(name)).unwrap();
    }

    /// The issues, sorted, with the exit code if it is not 0, and whether the package list came from a cache.
    fn run(&self, cache: &Path) -> (Vec<String>, bool) {
        let out = Command::new(env!("CARGO_BIN_EXE_guff"))
            .current_dir(self.tmp.path().join("t").join(self.cwd))
            .env("GUFF_CACHE", cache)
            .env("GUFF_NATIVE_LIST", self.lister)
            .env("GUFF_DEBUG_CACHE", "2")
            .envs(self.env.iter().copied())
            .args(["run", "--no-config", "--default", "none", "-E", "errcheck"])
            .args(["--issues-exit-code", "0"])
            .args(&self.args)
            .output()
            .expect("run guff");
        let stderr = String::from_utf8_lossy(&out.stderr);
        let mut issues: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| l.ends_with("(errcheck)") || l.ends_with("(typecheck)"))
            .map(str::to_string)
            .collect();
        issues.sort();
        if !out.status.success() {
            issues.push(format!("{:?}\n{stderr}", out.status.code()));
        }
        let hit = stderr.contains("native list cache hit")
            || stderr.lines().any(|l| l.contains("golist cache probe") && l.contains("(hit"));
        (issues, hit)
    }

    /// Two runs with the cache every earlier step filled report what a run
    /// with an empty one does: `want` errcheck findings and nothing else. The
    /// second must have its package list from the cache.
    fn check(&self, step: &str, want: usize) {
        let step = format!("GUFF_NATIVE_LIST={} {:?}, {step}", self.lister, self.args);
        let empty = TempDir::new().unwrap();
        let (cold, _) = self.run(empty.path());
        assert!(
            cold.len() == want && cold.iter().all(|i| i.ends_with("(errcheck)")),
            "{step}: {cold:?}"
        );
        let cache = self.tmp.path().join("cache");
        let (warm, _) = self.run(&cache);
        assert_eq!(warm, cold, "{step}, first warm run");
        let (warm, hit) = self.run(&cache);
        assert_eq!(warm, cold, "{step}, second warm run");
        assert!(hit, "{step}: the second run must have the list from the cache");
    }

    fn assert_hit(&self, step: &str) {
        let (_, hit) = self.run(&self.tmp.path().join("cache"));
        assert!(
            hit,
            "GUFF_NATIVE_LIST={} {:?}, {step}: the package list must come from the cache",
            self.lister, self.args
        );
    }
}

/// A directory none of whose files are built is in no package list.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn a_directory_the_build_excluded() {
    let x = ONE.replace("package a", "package x");
    let never = format!("//go:build never\n\n{x}");
    for lister in [NATIVE, GO_LIST] {
        for name in ["m/x/x.go", "m/d/e/x_test.go"] {
            let t = Tree::new(lister, &["./..."], &[("m/a/a.go", ONE), (name, &never)]);
            t.check("excluded", 1);
            t.write(name, &format!("{never}\nfunc H() {{ F() }}\n"));
            t.assert_hit("body of the excluded file");
            t.write(name, &x);
            t.check("constraint removed", 2);
            t.write(name, &never);
            t.check("constraint back", 1);
        }

        // Excluded by name, and by `--tests=false`: nothing in it can change that.
        let t = Tree::new(
            lister,
            &["--tests=false", "./..."],
            &[("m/a/a.go", ONE), ("m/w/w_plan9.go", &x), ("m/o/o_test.go", &x)],
        );
        t.check("excluded by name", 1);
        t.write("m/w/w.go", &x.replace("package x", "package w"));
        t.check("a file the build takes", 2);
    }
}

/// `go list` answers for named files, whatever the lister.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn imports_of_a_named_file() {
    let t = Tree::new(NATIVE, &["a.go"], &[("m/a.go", ONE), ("m/b/b.go", B)]);
    t.check("no import", 1);
    t.write("m/a.go", CALLS_B);
    t.check("import added", 2);
    t.write("m/a.go", &format!("{CALLS_B}\nfunc H() {{ F() }}\n"));
    t.assert_hit("body of the named file");
    t.write("m/b/b.go", &B.replace("\n\n", "\n\nimport _ \"os\"\n\n"));
    t.check("import added to a dependency", 3);
    t.write("m/a.go", ONE);
    t.check("import removed", 1);
}

#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn headers_of_listed_files() {
    let b2 = "package b\n\nfunc C() { B() }\n";
    for lister in [NATIVE, GO_LIST] {
        let t = Tree::new(lister, &["./..."], &[("m/a/a.go", ONE), ("m/b/b.go", B), ("m/b/c.go", b2)]);
        t.check("start", 2);
        t.write("m/a/a.go", CALLS_B);
        t.check("import added", 3);
        t.write("m/b/c.go", &format!("//go:build never\n\n{b2}"));
        t.check("file excluded", 2);
        t.write("m/b/c.go", b2);
        t.check("file back", 3);
        t.write("m/b/d.go", &b2.replace("func C", "func D"));
        t.check("file added", 4);
        t.remove("m/b/d.go");
        t.check("file removed", 3);
    }
}

/// Dependencies outside the module under edit: a local `replace` target, and
/// a workspace module next to or above it.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn modules_outside_the_working_directory() {
    const REPLACED: &str = "module ex.com/m\n\ngo 1.22\n\nrequire ex.com/o v0.0.0\n\nreplace ex.com/o => ../o\n";
    const WORK: &str = "go 1.22\n\nuse (\n\t.\n\t../o\n)\n";
    let imports_o = CALLS_B.replace("ex.com/m/b", "ex.com/o");
    let o = B.replace("package b", "package b // import \"ex.com/o\"");
    let o2 = o.replace("\n\n", "\n\nimport \"ex.com/o/n\"\n\nvar _ = n.N\n\n");
    let o_other = "package b\n\nfunc X() {}\n";
    for lister in [NATIVE, GO_LIST] {
        for kind in ["replace", "use", "use, from the workspace root"] {
            let mut t = Tree::new(
                lister,
                &["./..."],
                &[
                    ("m/a/a.go", &imports_o),
                    ("o/go.mod", "module ex.com/o\n\ngo 1.22\n"),
                    ("o/o.go", &o),
                    ("o/x.go", o_other),
                    ("o/n/n.go", "package n\n\nvar N = 1\n"),
                ],
            );
            match kind {
                "replace" => t.write("m/go.mod", REPLACED),
                "use" => t.write("m/go.work", WORK),
                _ => {
                    t.write("go.work", "go 1.22\n\nuse (\n\t./m\n\t./o\n)\n");
                    t.cwd = "";
                    t.args = vec!["./m/..."];
                }
            }
            t.check(&format!("{kind}: start"), 2);
            t.write("o/o.go", &o2);
            t.check(&format!("{kind}: import added"), 2);
            // Declares `B` twice unless the constraint is seen.
            t.write("o/x.go", &format!("//go:build never\n\n{o}"));
            t.check(&format!("{kind}: file excluded"), 2);
            t.write("o/o.go", &format!("{o2}\nfunc Z() {{}}\n"));
            t.assert_hit(&format!("{kind}: body"));
            // It has the language version of its packages.
            t.write("o/go.mod", "module ex.com/o\n\ngo 1.21\n");
            let (_, hit) = t.run(&t.tmp.path().join("cache"));
            assert!(!hit, "GUFF_NATIVE_LIST={lister}, {kind}: go.mod of the dependency");
            t.check(&format!("{kind}: its go.mod edited"), 2);
        }
    }
}

/// In a workspace the `go.mod` of a module nothing is imported from says which
/// version of another is read, so an edit to it alone changes the findings.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn the_requirements_of_a_module_without_a_listed_package() {
    let calls_x = CALLS_B.replace("ex.com/m/b", "ex.com/x");
    let y = |version: &str| format!("module ex.com/y\n\ngo 1.22\n\nrequire ex.com/x {version}\n");
    for lister in [NATIVE, GO_LIST] {
        for (go_mod, work) in [("replace ex.com/y => ../y", ""), ("", "replace ex.com/y => ../y")] {
            let t = Tree::new(
                lister,
                &["./..."],
                &[
                    ("m/a/a.go", &calls_x),
                    ("x0/go.mod", "module ex.com/x\n\ngo 1.22\n"),
                    ("x0/x.go", "package b\n\nfunc B() {}\n"),
                    ("x1/go.mod", "module ex.com/x\n\ngo 1.22\n"),
                    ("x1/x.go", B),
                    ("y/go.mod", &y("v1.0.0")),
                    (
                        "m/go.mod",
                        &format!(
                            "module ex.com/m\n\ngo 1.22\n\nrequire ex.com/x v1.0.0\nrequire ex.com/y v1.0.0\n\n\
                             replace ex.com/x v1.0.0 => ../x0\nreplace ex.com/x v1.1.0 => ../x1\n{go_mod}\n"
                        ),
                    ),
                    ("m/go.work", &format!("go 1.22\n\nuse .\n\n{work}\n")),
                ],
            );
            t.check("v1.0.0, whose B returns nothing", 1);
            t.write("y/go.mod", &y("v1.1.0"));
            t.check("v1.1.0, whose B returns an error", 2);
            t.write("y/go.mod", &y("v1.0.0"));
            t.check("v1.0.0 again", 1);
        }
    }
}

/// The `go` line of a local module decides whether its packages compile, on
/// the first run and after an edit to nothing but that line.
///
/// Each step was measured with golangci-lint 2.16.0 (go1.27.5).
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn the_go_line_of_a_local_module() {
    const MAIN: &str = "module ex.com/m\n\ngo 1.27\n\nrequire ex.com/o v0.0.0\n\nreplace ex.com/o => ../o\n";
    let imports_o = CALLS_B.replace("ex.com/m/b", "ex.com/o");
    let o = "package b\n\nfunc B() error {\n\tfor range 3 {\n\t}\n\treturn nil\n}\n";
    let too_old = |lang: &str| {
        format!(
            "4:12: cannot range over 3 (untyped int constant): requires go1.22 or later \
             (-lang was set to {lang}; check go.mod)"
        )
    };
    for lister in [NATIVE, GO_LIST] {
        let t = Tree::new(
            lister,
            &["./..."],
            &[("m/go.mod", MAIN), ("m/a/a.go", &imports_o), ("o/o.go", o)],
        );
        // The `go` line, and the version the compiler refuses the loop at.
        for (line, lang) in [
            ("go 1.22", None),
            ("go 1.20", Some("go1.20")),
            ("go 1.21.5", Some("go1.21")),
            ("", Some("go1.16")),
            ("go 1.27", None),
        ] {
            let step = format!("GUFF_NATIVE_LIST={lister}, {line:?}");
            t.write("o/go.mod", &format!("module ex.com/o\n\n{line}\n"));
            let Some(lang) = lang else {
                t.check(line, 2);
                continue;
            };
            let empty = TempDir::new().unwrap();
            let (cold, _) = t.run(empty.path());
            // The compiler's report, on the second line of the `could not
            // import` issue, and the importer's own error: with no export
            // data the package is named after its path, `o`, not `b`.
            assert!(
                cold.len() == 2
                    && cold[0].contains(&too_old(lang))
                    && cold[1] == "a/a.go:9:2: undefined: b (typecheck)",
                "{step}: {cold:?}"
            );
            let cache = t.tmp.path().join("cache");
            assert_eq!(t.run(&cache).0, cold, "{step}, first warm run");
            assert_eq!(t.run(&cache).0, cold, "{step}, second warm run");
        }
    }
}

/// What a `go list` answer depends on besides the files of its packages.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn modules_and_packages_that_come_and_go() {
    // The import of a package that does not exist yet. The native lister
    // leaves that to `go list`.
    for lister in [NATIVE, GO_LIST] {
        let t = Tree::new(lister, &["./a"], &[("m/a/a.go", CALLS_B)]);
        for _ in 0..2 {
            let (issues, _) = t.run(&t.tmp.path().join("cache"));
            assert!(issues.iter().any(|i| i.ends_with("(typecheck)")), "{issues:?}");
        }
        t.write("m/b/b.go", B);
        t.check("package created", 2);
    }

    // The same in a module nothing of which was listed.
    let imports_o = CALLS_B.replace("ex.com/m/b", "ex.com/o/b");
    for lister in [NATIVE, GO_LIST] {
        let t = Tree::new(
            lister,
            &["./..."],
            &[
                ("m/go.mod", "module ex.com/m\n\ngo 1.22\n\nrequire ex.com/o v0.0.0\n\nreplace ex.com/o => ../o\n"),
                ("m/a/a.go", &imports_o),
                ("o/go.mod", "module ex.com/o\n\ngo 1.22\n"),
            ],
        );
        for _ in 0..2 {
            let (issues, _) = t.run(&t.tmp.path().join("cache"));
            assert!(issues.iter().any(|i| i.ends_with("(typecheck)")), "{issues:?}");
        }
        t.assert_hit("package of the replaced module missing");
        t.write("o/b/b.go", B);
        t.check("package of the replaced module created", 2);
    }

    for lister in [NATIVE, GO_LIST] {
        let c = ONE.replace("package a", "package c");
        let t = Tree::new(lister, &["./..."], &[("m/a/a.go", ONE), ("m/c/c.go", &c)]);
        t.check("one module", 2);
        t.write("m/c/go.mod", "module ex.com/c\n\ngo 1.22\n");
        t.check("a module of its own", 1);
        t.remove("m/c/go.mod");
        t.check("one module again", 2);
    }

    // The same with a pattern, or an import, that names the directory.
    for lister in [NATIVE, GO_LIST] {
        for args in [["./b"], ["./b/..."], ["./a"]] {
            let t = Tree::new(lister, &args, &[("m/a/a.go", CALLS_B), ("m/b/b.go", B)]);
            t.check("one module", if args[0] == "./a" { 2 } else { 0 });
            t.write("m/b/go.mod", "module ex.com/m/b\n\ngo 1.22\n");
            let empty = TempDir::new().unwrap();
            let (cold, _) = t.run(empty.path());
            let (warm, hit) = t.run(&t.tmp.path().join("cache"));
            // Compared up to the exit code: what follows has timings in it.
            let head = |issues: &[String]| issues.iter().map(|i| i.lines().next().unwrap().to_string()).collect::<Vec<_>>();
            assert_eq!(head(&warm), head(&cold), "GUFF_NATIVE_LIST={lister} {args:?}: b split off");
            assert!(!hit, "GUFF_NATIVE_LIST={lister} {args:?}: b split off");
            // Not found for as long as that go.mod is there: kept until then.
            if args[0] == "./a" {
                t.assert_hit("b split off");
            }
            t.remove("m/b/go.mod");
            t.check("one module again", if args[0] == "./a" { 2 } else { 0 });
        }
    }

    // A module that cannot be downloaded now may be the next time.
    for lister in [NATIVE, GO_LIST] {
        let mut t = Tree::new(
            lister,
            &["./..."],
            &[
                ("m/go.mod", "module ex.com/m\n\ngo 1.22\n\nrequire ex.com/far v1.0.0\n"),
                ("m/a/a.go", &CALLS_B.replace("ex.com/m/b", "ex.com/far")),
            ],
        );
        t.env.push(("GOPROXY", "off"));
        t.env.push(("GOFLAGS", "-mod=mod"));
        t.env.push(("GONOSUMDB", "*"));
        for _ in 0..2 {
            let (issues, hit) = t.run(&t.tmp.path().join("cache"));
            assert!(!hit && issues.iter().any(|i| i.ends_with("(typecheck)")), "{issues:?}");
        }
    }
}

/// `GOWORK` names a workspace file no directory leads to.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn a_workspace_file_named_by_the_environment() {
    let imports_o = CALLS_B.replace("ex.com/m/b", "ex.com/o");
    for lister in [NATIVE, GO_LIST] {
        let mut t = Tree::new(
            lister,
            &["./..."],
            &[
                ("m/a/a.go", &imports_o),
                ("o1/go.mod", "module ex.com/o\n\ngo 1.22\n"),
                ("o1/o.go", B),
                ("o2/go.mod", "module ex.com/o\n\ngo 1.22\n"),
                ("o2/o.go", "package b\n\nfunc B() {}\n"),
                ("w/dev.work", "go 1.22\n\nuse (\n\t../m\n\t../o1\n)\n"),
            ],
        );
        let work = fs::canonicalize(t.tmp.path().join("t/w/dev.work")).unwrap().to_str().unwrap().to_string();
        t.env.push(("GOWORK", work.leak()));
        t.check("first module", 2);
        t.write("w/dev.work", "go 1.22\n\nuse (\n\t../m\n\t../o2\n)\n");
        t.check("second module", 1);
    }
}

/// Names that end in `.go` and are not files `go/build` looks at must not
/// keep the list out of the cache.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn names_that_are_no_source_files() {
    for lister in [NATIVE, GO_LIST] {
        let t = Tree::new(lister, &["./..."], &[("m/a/a.go", ONE), ("m/a/nats.go/README", "x")]);
        #[cfg(unix)]
        for (link, target) in [("m/a/.#a.go", "user@host.1:2"), ("m/a/dir.go", "nats.go")] {
            std::os::unix::fs::symlink(target, t.tmp.path().join("t").join(link)).unwrap();
        }
        t.check("a directory and links", 1);
    }
}

/// With export data asked for, the list names what the dependencies were
/// compiled to, so their bodies count as well.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn export_data_of_an_edited_dependency() {
    let quiet = B.replace("func B() error { return nil }", "func B() {}");
    let mut t = Tree::new(NATIVE, &["./a"], &[("m/a/a.go", CALLS_B), ("m/b/b.go", &quiet)]);
    t.env.push(("GUFF_DEP_SOURCE", "0"));
    t.check("no result", 1);
    t.write("m/b/b.go", B);
    t.check("an error result", 2);
}

/// What decides a package's error is not all in the `.go` headers.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn a_go_list_answer_and_an_error_that_appears_later() {
    let embeds = "package e\n\nimport _ \"embed\"\n\n//go:embed t.txt\nvar T string\n";
    let t = Tree::new(GO_LIST, &["./..."], &[("m/a/a.go", ONE), ("m/e/e.go", embeds), ("m/e/t.txt", "1")]);
    t.check("target there", 1);
    t.remove("m/e/t.txt");
    let (issues, hit) = t.run(&t.tmp.path().join("cache"));
    assert!(!hit && issues.iter().any(|i| i.contains("no matching files found")), "{issues:?}");
}

/// Where an import was looked for and not found is in no package of the list:
/// a package there makes the import ambiguous.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn a_directory_an_import_could_have_come_from() {
    let nested = "module ex.com/m/b\n\ngo 1.22\n";
    for (step, before, edit) in [
        ("a package appears", vec![], ("m/b/b.go", Some(B))),
        ("a file appears", vec![("m/b/README", "x")], ("m/b/b.go", Some(B))),
        ("its go.mod goes", vec![("m/b/go.mod", nested), ("m/b/b.go", B)], ("m/b/go.mod", None)),
    ] {
        let mut files = vec![
            ("m/go.mod", "module ex.com/m\n\ngo 1.22\n\nrequire ex.com/m/b v1.0.0\nreplace ex.com/m/b => ../other\n"),
            ("m/a/a.go", CALLS_B),
            ("other/go.mod", nested),
            ("other/b.go", B),
        ];
        files.extend(before);
        let t = Tree::new(NATIVE, &["./a/..."], &files);
        t.check(step, 2);
        match edit {
            (name, Some(body)) => t.write(name, body),
            (name, None) => t.remove(name),
        }
        // The last line of `ambiguous import: found package … in multiple modules`.
        let (issues, hit) = t.run(&t.tmp.path().join("cache"));
        assert!(!hit && issues.iter().any(|i| i.contains("ex.com/m/b v1.0.0 (") && i.ends_with("(typecheck)")), "{step}: hit={hit} {issues:?}");
        match edit {
            (name, Some(_)) => t.remove(name),
            (name, None) => t.write(name, nested),
        }
        t.check(&format!("{step}, and back"), 2);
    }
}

/// Every package of a program for another system may import one that is not
/// built here. That error is kept with the list, and goes with its cause.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn an_imported_package_the_build_excluded() {
    let never = format!("//go:build never\n\n{B}");
    for lister in [NATIVE, GO_LIST] {
        for args in [["./..."], ["./a"]] {
            let t = Tree::new(lister, &args, &[("m/a/a.go", CALLS_B), ("m/b/b.go", &never)]);
            let cache = t.tmp.path().join("cache");
            let (cold, _) = t.run(&cache);
            assert!(
                cold.len() == 1 && cold[0].contains("build constraints exclude all Go files in b"),
                "{lister} {args:?}: {cold:?}"
            );
            assert_eq!(t.run(&cache), (cold.clone(), true), "{lister} {args:?}");
            let names = |dir: &str| cache.join(dir).is_dir();
            assert_eq!((names("native_list"), names("golist")), (lister == NATIVE, lister == GO_LIST), "who answered");
            t.write("m/b/b.go", B);
            t.check("constraint removed", 2);
            t.write("m/b/b.go", &never);
            assert_eq!(t.run(&cache).0, cold, "{lister} {args:?}: constraint back");
            t.write("m/b/c.go", B);
            t.check("another file", 2);
        }
    }
}

/// So is that of a package with a C file and no cgo, whatever ends it.
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-lint -- --ignored"]
fn a_c_file_in_a_package_without_cgo() {
    let cgo = "package a\n\n// int x(void);\nimport \"C\"\n";
    for lister in [NATIVE, GO_LIST] {
        let mut t = Tree::new(lister, &["./..."], &[("m/a/a.go", ONE), ("m/a/main.c", "int x(void) { return 1; }\n")]);
        t.env = vec![("CGO_ENABLED", "1")];
        let cache = t.tmp.path().join("cache");
        let error = |step: &str, hit: bool, files: &str| {
            let (cold, _) = t.run(TempDir::new().unwrap().path());
            let want = format!("C source files not allowed when not using cgo or SWIG: {files} (typecheck)");
            assert!(cold.len() == 1 && cold[0].ends_with(&want), "{lister}, {step}: {cold:?}");
            assert_eq!(t.run(&cache), (cold.clone(), hit), "{lister}, {step}");
            assert_eq!(t.run(&cache), (cold, true), "{lister}, {step}, again");
        };
        error("first run", false, "main.c");
        t.write("m/a/two.c", "int y;\n");
        error("a second C file", false, "main.c two.c");
        t.write("m/a/two.c", "//go:build never\n\nint y;\n");
        error("one of them excluded", false, "main.c");
        t.write("m/a/cgo.go", cgo);
        t.check("a cgo file", 1);
        t.remove("m/a/cgo.go");
        // The files are those of two steps ago, and so is the entry.
        error("and without it", true, "main.c");
        t.remove("m/a/main.c");
        t.check("no C file", 1);
    }
}
