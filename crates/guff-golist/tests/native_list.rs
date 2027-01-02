//! Integration: native list against a planted GOMODCACHE + local replace.

use std::fs;
use std::path::{Path, PathBuf};

use guff_golist::{list_packages, BailReason, ListConfig};

/// Parallel tests share a process id, and the clock ticks in microseconds on
/// macOS: two modules made in the same tick were one directory, and a test
/// listed the other's files. The counter keeps every name apart.
fn unique_suffix() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    format!(
        "{}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}

fn write(path: &PathBuf, body: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
}

/// `module`@`version` in the go.sum of `main` and, with the same sum, in `cache`.
fn write_sums(main: &Path, cache: &Path, module: &str, version: &str) {
    let sums = format!("{module} {version} h1:zip=\n{module} {version}/go.mod h1:+XzRKL5DdaYRXTiVQo5Rl8f+QPr0NB6TY5CRyQnVbD0=\n");
    write(&main.join("go.sum"), &sums);
    write(&cache.join("cache/download").join(module).join("@v").join(format!("{version}.ziphash")), "h1:zip=");
    write(&cache.join("cache/download").join(module).join("@v").join(format!("{version}.mod")), "module ex.com/d\n");
}

#[test]
fn lists_module_from_fake_gomodcache() {
    let tmp = std::env::temp_dir().join(format!(
        "guff-golist-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let main = tmp.join("main");
    let cache = tmp.join("modcache");
    write(
        &main.join("go.mod"),
        "module example.com/app\n\ngo 1.22\n\nrequire example.com/lib v1.0.0\n",
    );
    write(
        &main.join("main.go"),
        "package main\n\nimport (\n\t\"fmt\"\n\t\"example.com/lib\"\n)\n\nfunc main() { fmt.Println(lib.V) }\n",
    );

    let lib_root = cache.join("example.com").join("lib@v1.0.0");
    write(
        &lib_root.join("go.mod"),
        "module example.com/lib\n\ngo 1.22\n",
    );
    write(&lib_root.join("lib.go"), "package lib\n\nconst V = 1\n");
    write_sums(&main, &cache, "example.com/lib", "v1.0.0");

    let cfg = ListConfig {
        dir: main.clone(),
        need_deps: true,
        gomodcache: Some(cache),
        ..ListConfig::default()
    };
    let resp = list_packages(&cfg, &[".".to_string()]).expect("list");
    assert!(resp.roots.iter().any(|r| r == "example.com/app"));
    assert!(
        resp.packages.iter().any(|p| p.id == "example.com/lib"),
        "expected example.com/lib from fake GOMODCACHE; pkgs={:?}",
        resp.packages.iter().map(|p| &p.id).collect::<Vec<_>>()
    );
    assert!(resp.packages.iter().any(|p| p.id == "fmt"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn lists_local_replace() {
    let tmp = std::env::temp_dir().join(format!(
        "guff-golist-replace-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let main = tmp.join("main");
    let dep = tmp.join("dep");
    write(
        &main.join("go.mod"),
        "module example.com/app\n\ngo 1.22\n\nrequire example.com/dep v0.0.0\n\nreplace example.com/dep => ../dep\n",
    );
    write(
        &main.join("main.go"),
        "package main\n\nimport \"example.com/dep\"\n\nfunc main() { _ = dep.Hello }\n",
    );
    write(&dep.join("go.mod"), "module example.com/dep\n\ngo 1.22\n");
    write(&dep.join("dep.go"), "package dep\n\nconst Hello = \"hi\"\n");

    let cfg = ListConfig {
        dir: main,
        need_deps: true,
        gomodcache: Some(tmp.join("empty-cache")),
        ..ListConfig::default()
    };
    let resp = list_packages(&cfg, &[".".to_string()]).expect("list with replace");
    assert!(resp.packages.iter().any(|p| p.id == "example.com/dep"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn bails_on_old_go_version() {
    let tmp = std::env::temp_dir().join(format!(
        "guff-golist-old-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let _ = fs::remove_dir_all(&tmp);
    write(&tmp.join("go.mod"), "module example.com/old\n\ngo 1.16\n");
    write(&tmp.join("main.go"), "package main\n\nfunc main() {}\n");

    let cfg = ListConfig {
        dir: tmp.clone(),
        ..ListConfig::default()
    };
    let err = list_packages(&cfg, &[".".to_string()]).unwrap_err();
    assert_eq!(err.reason, BailReason::GoVersionTooOld);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn lists_test_variants_like_go_list() {
    let tmp = std::env::temp_dir().join(format!(
        "guff-golist-test-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    write(
        &tmp.join("go.mod"),
        "module example.com/foo\n\ngo 1.22\n",
    );
    write(&tmp.join("foo.go"), "package foo\n\nfunc F() int { return 1 }\n");
    write(
        &tmp.join("foo_test.go"),
        "package foo\n\nimport \"testing\"\n\nfunc TestF(t *testing.T) { if F() != 1 { t.Fatal() } }\n",
    );
    write(
        &tmp.join("foo_ext_test.go"),
        "package foo_test\n\nimport (\n\t\"testing\"\n\t\"example.com/foo\"\n)\n\nfunc TestExt(t *testing.T) { if foo.F() != 1 { t.Fatal() } }\n",
    );

    let cfg = ListConfig {
        dir: tmp.clone(),
        tests: true,
        need_deps: true,
        gomodcache: Some(tmp.join("empty-cache")),
        ..ListConfig::default()
    };
    let resp = list_packages(&cfg, &[".".to_string()]).expect("list with tests");

    let ids: Vec<_> = resp.packages.iter().map(|p| p.id.as_str()).collect();
    assert!(ids.contains(&"example.com/foo"), "plain: {ids:?}");
    assert!(
        ids.contains(&"example.com/foo [example.com/foo.test]"),
        "internal variant: {ids:?}"
    );
    assert!(
        ids.contains(&"example.com/foo_test [example.com/foo.test]"),
        "external variant: {ids:?}"
    );
    assert!(
        ids.contains(&"example.com/foo.test"),
        "testmain: {ids:?}"
    );

    let plain = resp
        .packages
        .iter()
        .find(|p| p.id == "example.com/foo")
        .unwrap();
    assert_eq!(plain.compiled_go_files.len(), 1, "plain stays prod-only");
    assert!(plain.for_test.is_empty());

    let internal = resp
        .packages
        .iter()
        .find(|p| p.id == "example.com/foo [example.com/foo.test]")
        .unwrap();
    assert_eq!(internal.pkg_path, "example.com/foo");
    assert_eq!(internal.for_test, "example.com/foo");
    assert_eq!(internal.compiled_go_files.len(), 2);

    let external = resp
        .packages
        .iter()
        .find(|p| p.id == "example.com/foo_test [example.com/foo.test]")
        .unwrap();
    assert_eq!(external.pkg_path, "example.com/foo_test");
    assert_eq!(external.for_test, "example.com/foo");
    let foo_import = external
        .imports
        .iter()
        .find(|(src, _)| src == "example.com/foo")
        .expect("imports foo");
    assert_eq!(
        foo_import.1, "example.com/foo [example.com/foo.test]",
        "xtest must import the internal test variant"
    );

    assert!(resp.roots.iter().any(|r| r == "example.com/foo"));
    assert!(resp
        .roots
        .iter()
        .any(|r| r == "example.com/foo [example.com/foo.test]"));
    assert!(resp
        .roots
        .iter()
        .any(|r| r == "example.com/foo_test [example.com/foo.test]"));
    assert!(resp.roots.iter().any(|r| r == "example.com/foo.test"));

    let _ = fs::remove_dir_all(&tmp);
}

/// `go list -test` adds the test files to `GoFiles`, and go/packages appends
/// `CgoFiles` to that.
#[test]
fn cgo_files_come_after_the_test_files() {
    if !guff_build::Context::default().cgo_enabled {
        eprintln!("skipping: cgo is off");
        return;
    }
    let tmp = std::env::temp_dir().join(format!(
        "guff-golist-cgotest-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    write(&tmp.join("go.mod"), "module example.com/foo\n\ngo 1.22\n");
    write(&tmp.join("a.go"), "package foo\n\nimport \"C\"\n");
    write(&tmp.join("b.go"), "package foo\n");
    write(&tmp.join("c_test.go"), "package foo\n");
    let cfg = ListConfig {
        dir: tmp.clone(),
        tests: true,
        gomodcache: Some(tmp.join("empty-cache")),
        ..ListConfig::default()
    };
    let resp = list_packages(&cfg, &[".".to_string()]).expect("list with tests");
    let files = |id: &str| -> Vec<String> {
        let p = resp.packages.iter().find(|p| p.id == id).expect(id);
        assert_eq!(p.go_files, p.compiled_go_files, "{id}");
        p.go_files.iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect()
    };
    assert_eq!(files("example.com/foo"), ["b.go", "a.go"]);
    assert_eq!(files("example.com/foo [example.com/foo.test]"), ["b.go", "c_test.go", "a.go"]);
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn lists_fortest_dep_variants() {
    let tmp = std::env::temp_dir().join(format!(
        "guff-golist-fortest-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(tmp.join("a")).unwrap();
    fs::create_dir_all(tmp.join("b")).unwrap();

    write(
        &tmp.join("go.mod"),
        "module example.com/mod\n\ngo 1.22\n",
    );
    write(&tmp.join("a/a.go"), "package a\n\nfunc A() int { return 1 }\n");
    write(
        &tmp.join("a/a_test.go"),
        "package a\n\nimport \"testing\"\n\nfunc TestA(t *testing.T) {}\n",
    );
    write(
        &tmp.join("a/a_ext_test.go"),
        "package a_test\n\nimport (\n\t\"testing\"\n\t\"example.com/mod/a\"\n\t\"example.com/mod/b\"\n)\n\nfunc TestExt(t *testing.T) { _ = a.A(); _ = b.B() }\n",
    );
    // b imports a → must be recompiled as b [a.test] for a's test binary.
    write(
        &tmp.join("b/b.go"),
        "package b\n\nimport \"example.com/mod/a\"\n\nfunc B() int { return a.A() }\n",
    );

    let cfg = ListConfig {
        dir: tmp.clone(),
        tests: true,
        need_deps: true,
        gomodcache: Some(tmp.join("empty-cache")),
        ..ListConfig::default()
    };
    let resp = list_packages(&cfg, &["./a".to_string()]).expect("list");
    let ids: Vec<_> = resp.packages.iter().map(|p| p.id.as_str()).collect();
    assert!(
        ids.contains(&"example.com/mod/b [example.com/mod/a.test]"),
        "missing for-test dep variant: {ids:?}"
    );
    let b_var = resp
        .packages
        .iter()
        .find(|p| p.id == "example.com/mod/b [example.com/mod/a.test]")
        .unwrap();
    assert!(b_var.dep_only);
    assert_eq!(b_var.for_test, "example.com/mod/a");
    let a_imp = b_var
        .imports
        .iter()
        .find(|(src, _)| src == "example.com/mod/a")
        .unwrap();
    assert_eq!(a_imp.1, "example.com/mod/a [example.com/mod/a.test]");

    let _ = fs::remove_dir_all(&tmp);
}

/// The packages recompiled for a test binary, with what each imports, measured
/// with `go list -test -deps -json=ImportPath,Imports,DepOnly ./...` (1.27.5):
///
/// * `mid` and `top` reach `base` in two steps, so `top` is recompiled only
///   because `mid` is;
/// * `aside` imports `base` too, but no test of `base` links it;
/// * `shared` is recompiled once for each of the two packages under test it
///   imports, and `base.test` once more, although it is named like a testmain;
/// * the directory `other_test` is not the external test of `other`, so what it
///   imports (`fixture`) is not in `other.test`;
/// * `lone` has external tests only, so its importer `overlone` is left alone;
/// * `ext` is spelled by its import path, and `vendor/` holds it.
#[test]
fn recompiles_what_a_test_binary_links_above_the_package_under_test() {
    let tmp = std::env::temp_dir().join(format!(
        "guff-golist-recompile-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let go = |file: &str, package: &str, imports: &[&str]| {
        let imports: String = imports
            .iter()
            .map(|i| match i.strip_prefix("m/") {
                Some(rest) => format!("import _ \"example.com/m/{rest}\"\n"),
                None => format!("import _ \"{i}\"\n"),
            })
            .collect();
        write(&tmp.join(file), &format!("package {package}\n\n{imports}"));
    };
    write(
        &tmp.join("go.mod"),
        "module example.com/m\n\ngo 1.22\n\nrequire example.org/ext v1.0.0\n",
    );
    write(
        &tmp.join("vendor/modules.txt"),
        "# example.org/ext v1.0.0\n## explicit; go 1.22\nexample.org/ext\n",
    );
    go("vendor/example.org/ext/ext.go", "ext", &["strings"]);
    go("base/a.go", "base", &["example.org/ext"]);
    go("base/a_test.go", "base", &["testing"]);
    go("base/x_test.go", "base_test", &["testing", "m/top", "m/shared", "m/base.test"]);
    go("mid/a.go", "mid", &["m/base", "example.org/ext"]);
    go("top/a.go", "top", &["m/mid", "strings"]);
    go("aside/a.go", "aside", &["m/base"]);
    go("base.test/a.go", "helpers", &["m/base"]);
    go("other/a.go", "other", &["strings"]);
    go("other/a_test.go", "other", &["testing"]);
    go("other/x_test.go", "other_test", &["testing", "m/shared"]);
    go("other_test/a.go", "helpers", &["m/fixture"]);
    go("fixture/a.go", "fixture", &["m/other"]);
    go("shared/a.go", "shared", &["m/base", "m/other"]);
    go("lone/a.go", "lone", &["strings"]);
    go("lone/x_test.go", "lone_test", &["testing", "m/lone", "m/overlone"]);
    go("overlone/a.go", "overlone", &["m/lone"]);

    let mut cfg = ListConfig {
        dir: tmp.clone(),
        tests: true,
        need_deps: true,
        gomodcache: Some(tmp.join("empty-cache")),
        ..ListConfig::default()
    };
    let resp = list_packages(&cfg, &["./...".to_string()]).expect("list");
    let short = |id: &str| id.replace("example.com/m/", "");
    let got: Vec<String> = resp
        .packages
        .iter()
        .filter(|p| p.id.contains(' '))
        .map(|p| {
            let mut imports: Vec<String> = p.imports.iter().map(|(_, id)| short(id)).collect();
            imports.sort();
            let only = if p.dep_only { " (dep)" } else { "" };
            format!("{}{only}: {}", short(&p.id), imports.join(", "))
        })
        .collect();
    assert_eq!(
        got,
        [
            "base [base.test]: example.org/ext, testing",
            "base.test [base.test] (dep): base [base.test]",
            "base_test [base.test]: base.test [base.test], shared [base.test], testing, top [base.test]",
            "lone_test [lone.test]: lone, overlone, testing",
            "mid [base.test] (dep): base [base.test], example.org/ext",
            "other [other.test]: strings, testing",
            "other_test [other.test]: shared [other.test], testing",
            "shared [base.test] (dep): base [base.test], other",
            "shared [other.test] (dep): base, other [other.test]",
            "top [base.test] (dep): mid [base.test], strings",
        ]
    );

    // The deps follow the recompiled packages, not the plain ones.
    let deps = |id: &str| -> Vec<String> {
        let pkg = resp.packages.iter().find(|p| short(&p.id) == id).unwrap();
        pkg.deps.iter().map(|d| short(d)).filter(|d| d.contains("base") || d.contains("mid")).collect()
    };
    assert_eq!(deps("top"), ["base", "mid"]);
    assert_eq!(deps("top [base.test]"), ["base [base.test]", "mid [base.test]"]);

    cfg.tests = false;
    let resp = list_packages(&cfg, &["./...".to_string()]).expect("list without tests");
    assert!(resp.packages.iter().all(|p| !p.id.contains(' ')));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn lists_from_vendor_modules_txt() {
    let tmp = std::env::temp_dir().join(format!(
        "guff-golist-vendor-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let main = tmp.join("main");
    write(
        &main.join("go.mod"),
        "module example.com/app\n\ngo 1.22\n\nrequire example.com/lib v1.0.0\n",
    );
    write(
        &main.join("main.go"),
        "package main\n\nimport (\n\t\"fmt\"\n\t\"example.com/lib\"\n)\n\nfunc main() { fmt.Println(lib.V) }\n",
    );

    // Plant vendor/ instead of GOMODCACHE — empty cache must still resolve.
    write(
        &main.join("vendor/modules.txt"),
        "# example.com/lib v1.0.0\n## explicit; go 1.22\nexample.com/lib\n",
    );
    write(
        &main.join("vendor/example.com/lib/go.mod"),
        "module example.com/lib\n\ngo 1.22\n",
    );
    write(
        &main.join("vendor/example.com/lib/lib.go"),
        "package lib\n\nconst V = 1\n",
    );

    let cfg = ListConfig {
        dir: main.clone(),
        need_deps: true,
        gomodcache: Some(tmp.join("empty-cache")),
        ..ListConfig::default()
    };
    let resp = list_packages(&cfg, &[".".to_string()]).expect("list with vendor/");
    let lib = resp
        .packages
        .iter()
        .find(|p| p.id == "example.com/lib")
        .expect("example.com/lib from vendor/");
    assert!(
        lib.dir.ends_with("vendor/example.com/lib"),
        "dir should be under vendor/: {}",
        lib.dir.display()
    );
    let m = lib.module.as_ref().expect("module metadata");
    assert_eq!(m.path, "example.com/lib");
    assert_eq!(m.version, "v1.0.0");
    assert_eq!(m.go_version, "1.22");
    assert!(m.dir.as_os_str().is_empty(), "go list omits Module.Dir when vendored");
    assert!(resp.packages.iter().any(|p| p.id == "fmt"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn bails_on_vendor_without_modules_txt() {
    let tmp = std::env::temp_dir().join(format!(
        "guff-golist-vendor-bail-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let _ = fs::remove_dir_all(&tmp);
    write(&tmp.join("go.mod"), "module example.com/app\n\ngo 1.22\n");
    write(&tmp.join("main.go"), "package main\n\nfunc main() {}\n");
    fs::create_dir_all(tmp.join("vendor")).unwrap();

    let cfg = ListConfig {
        dir: tmp.clone(),
        ..ListConfig::default()
    };
    let err = list_packages(&cfg, &[".".to_string()]).unwrap_err();
    assert_eq!(err.reason, BailReason::Vendor);

    let _ = fs::remove_dir_all(&tmp);
}

/// `go list -test` reports the same `IgnoredGoFiles` on `P [P.test]` as on `P`.
///
/// Build constraints do not change because test files joined the package, and
/// analyzers ask about them: modernize's `atomictypes` refuses to rewrite a
/// package-level var or a struct field when the package has source it cannot
/// see. Emptying the field on the test variant meant every package that has
/// tests — which is most of them — looked as though nothing was excluded, and
/// coredns's `plugin/forward` and `plugin/grpc` (each with a
/// `//go:build gofuzz` file) were guff-only findings because of it.
///
/// The external test package is genuinely empty here: `go list` reports no
/// `IgnoredGoFiles` for `P_test [P.test]`.
#[test]
fn test_variant_keeps_the_packages_ignored_files() {
    let tmp = std::env::temp_dir().join(format!(
        "guff-golist-ignored-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    write(&tmp.join("go.mod"), "module example.com/foo\n\ngo 1.22\n");
    write(&tmp.join("foo.go"), "package foo\n\nfunc F() int { return 1 }\n");
    write(
        &tmp.join("foo_test.go"),
        "package foo\n\nimport \"testing\"\n\nfunc TestF(t *testing.T) { if F() != 1 { t.Fatal() } }\n",
    );
    write(
        &tmp.join("foo_ext_test.go"),
        "package foo_test\n\nimport (\n\t\"testing\"\n\t\"example.com/foo\"\n)\n\nfunc TestExt(t *testing.T) { if foo.F() != 1 { t.Fatal() } }\n",
    );
    write(
        &tmp.join("fuzz.go"),
        "//go:build gofuzz\n\npackage foo\n\nfunc Fuzz(data []byte) int { return 0 }\n",
    );

    let cfg = ListConfig {
        dir: tmp.clone(),
        tests: true,
        need_deps: true,
        gomodcache: Some(tmp.join("empty-cache")),
        ..ListConfig::default()
    };
    let resp = list_packages(&cfg, &[".".to_string()]).expect("list with tests");

    let ignored_of = |id: &str| -> Vec<String> {
        resp.packages
            .iter()
            .find(|p| p.id == id)
            .unwrap_or_else(|| panic!("no package {id}"))
            .ignored_files
            .iter()
            .map(|p| {
                p.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
                    .to_string()
            })
            .collect()
    };

    assert_eq!(ignored_of("example.com/foo"), vec!["fuzz.go".to_string()]);
    assert_eq!(
        ignored_of("example.com/foo [example.com/foo.test]"),
        vec!["fuzz.go".to_string()],
        "the internal test variant carries the same excluded files"
    );
    assert!(
        ignored_of("example.com/foo_test [example.com/foo.test]").is_empty(),
        "the external test package has none, as go list reports"
    );

    let _ = fs::remove_dir_all(&tmp);
}

/// `./...` does not match a directory whose base name starts with `.` or `_`,
/// nor one named `testdata` — but naming it explicitly still resolves it.
///
/// `go list`'s own rule (`cmd/go/internal/search`, `MatchPackages`):
///
/// ```go
/// if !top && (strings.HasPrefix(elem, ".") || strings.HasPrefix(elem, "_") || elem == "testdata") {
///     return filepath.SkipDir
/// }
/// ```
///
/// The `_` half was missing here, so `./...` on pyroscope reached
/// `examples/_templates` — a package upstream's `./...` never sees, and
/// therefore one with nothing to compare guff's three goconst findings
/// against. Measured against `go list` 1.26.5 on the same layout: `./...`
/// returns `keep` only, `./_skip/` returns the package.
#[test]
fn wildcard_skips_underscore_dot_and_testdata_dirs() {
    let tmp = std::env::temp_dir().join(format!(
        "guff-golist-wildcard-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let main = tmp.join("main");
    write(&main.join("go.mod"), "module example.com/app\n\ngo 1.22\n");
    for dir in ["keep", "_skip", ".hidden", "testdata", "vendored"] {
        write(
            &main.join(dir).join("a.go"),
            &format!("package {}\n\nconst V = 1\n", dir.trim_start_matches(['_', '.'])),
        );
    }

    let cfg = ListConfig {
        dir: main.clone(),
        ..ListConfig::default()
    };
    let resp = list_packages(&cfg, &["./...".to_string()]).expect("list");
    let mut roots = resp.roots.clone();
    roots.sort();
    assert_eq!(
        roots,
        vec![
            "example.com/app/keep".to_string(),
            "example.com/app/vendored".to_string()
        ],
        "`./...` must skip _skip, .hidden and testdata"
    );

    // Named explicitly, the same directory is an ordinary package — this is
    // the half a blanket "never walk into `_`" would break.
    let resp = list_packages(&cfg, &["./_skip/".to_string()]).expect("list _skip");
    assert_eq!(resp.roots, vec!["example.com/app/_skip".to_string()]);

    let _ = fs::remove_dir_all(&tmp);
}

/// The rest of `search.MatchDirs`, measured against `go list` 1.27.5: where a
/// walk may start, `ignore` directives, `node_modules` (no rule at all), and
/// what is left to `go list` because it reports an error.
#[test]
fn wildcard_follows_match_dirs() {
    let tmp = std::env::temp_dir().join(format!(
        "guff-golist-matchdirs-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let main = tmp.join("main");
    write(
        &main.join("go.mod"),
        "module ex\n\ngo 1.25\n\nignore ./gen // only here\n\nignore (\n\tskipped\n\t\"a/b\"\n\trequire\n)\n",
    );
    for dir in [
        "keep", "keep/gen", "keep/skipped", "keep/a/b", "keep/a/bc", "gen", "gen/in", "gen2",
        "_skip", "testdata", "node_modules/n", "require",
    ] {
        write(&main.join(dir).join("a.go"), "package p\n");
    }
    write(&main.join("nested/go.mod"), "module nested\n\ngo 1.25\n");
    write(&main.join("nested/in/a.go"), "package p\n");

    let list = |dir: &str, pattern: &str| {
        let cfg = ListConfig { dir: main.join(dir), ..ListConfig::default() };
        list_packages(&cfg, &[pattern.to_string()]).map_err(|b| b.reason).map(|r| {
            let mut roots = r.roots;
            roots.sort();
            roots.join(" ")
        })
    };
    let all = "ex/gen2 ex/keep ex/keep/a/bc ex/keep/gen ex/node_modules/n";
    assert_eq!(list(".", "./..."), Ok(all.to_string()));
    assert_eq!(list("keep", "./..."), Ok("ex/keep ex/keep/a/bc ex/keep/gen".to_string()));
    assert_eq!(list("_skip", "./..."), Ok("ex/_skip".to_string()));
    assert_eq!(list(".", "./gen"), Ok("ex/gen".to_string()));
    // Nothing matched, or an error: `go list` words both.
    for pattern in ["./_skip/...", "./testdata/...", "./gen/...", "./nested", "./nested/in", "./nested/..."] {
        assert_eq!(list(".", pattern), Err(BailReason::UnsupportedPattern), "{pattern}");
    }
    // `x/mod`'s spellings, and what it refuses.
    for (ignore, want) in [
        ("ignore\t./keep", Ok("ex/a/b")),
        ("ignore ./keep ./a", Err(BailReason::Io)),
        ("ignore ()", Ok("ex/a/b ex/keep")),
    ] {
        let dir = format!("spelled-{}", ignore.len());
        write(&tmp.join(&dir).join("go.mod"), &format!("module ex\n\ngo 1.25\n\n{ignore}\n"));
        write(&tmp.join(&dir).join("keep/a.go"), "package p\n");
        write(&tmp.join(&dir).join("a/b/a.go"), "package p\n");
        assert_eq!(list(&format!("../{dir}"), "./..."), want.map(String::from), "{ignore}");
    }
    write(&main.join("keep/b.go"), "package q\n");
    assert_eq!(list(".", "./..."), Err(BailReason::PackageError));

    let _ = fs::remove_dir_all(&tmp);
}

/// An import cycle is left to `go list`: which package carries the error and
/// the `ImportStack` it prints follow `cmd/go`'s load order. The test-only
/// form (`b`'s in-package test imports `a`, which imports `b`) is a cycle only
/// among the `[b.test]` variants, so it bails only with tests on.
#[test]
fn bails_on_an_import_cycle() {
    let tmp = std::env::temp_dir().join(format!(
        "guff-golist-cycle-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let _ = fs::remove_dir_all(&tmp);
    let module = |name: &str, files: &[(&str, &str)]| {
        let dir = tmp.join(name);
        write(&dir.join("go.mod"), "module ex\n\ngo 1.22\n");
        for (path, body) in files {
            write(&dir.join(path), body);
        }
        dir
    };
    let list = |dir: &PathBuf, tests: bool| {
        let cfg = ListConfig {
            dir: dir.clone(),
            tests,
            ..ListConfig::default()
        };
        list_packages(&cfg, &["./...".to_string()])
    };

    let pair = module(
        "pair",
        &[
            ("a/a.go", "package a\n\nimport _ \"ex/b\"\n"),
            ("b/b.go", "package b\n\nimport _ \"ex/a\"\n"),
        ],
    );
    let selfimp = module("self", &[("a/a.go", "package a\n\nimport _ \"ex/a\"\n")]);
    let three = module(
        "three",
        &[
            ("a/a.go", "package a\n\nimport _ \"ex/b\"\n"),
            ("b/b.go", "package b\n\nimport _ \"ex/c\"\n"),
            ("c/c.go", "package c\n\nimport _ \"ex/a\"\n"),
        ],
    );
    for dir in [&pair, &selfimp, &three] {
        for tests in [false, true] {
            let err = list(dir, tests).unwrap_err();
            assert_eq!(err.reason, BailReason::ImportCycle, "{dir:?} tests={tests}");
        }
    }

    let in_test = module(
        "intest",
        &[
            ("a/a.go", "package a\n\nimport _ \"ex/b\"\n"),
            ("b/b.go", "package b\n"),
            (
                "b/b_test.go",
                "package b\n\nimport (\n\t\"testing\"\n\n\t_ \"ex/a\"\n)\n\nfunc TestB(t *testing.T) {}\n",
            ),
        ],
    );
    assert!(list(&in_test, false).is_ok(), "no cycle without the test variant");
    assert_eq!(
        list(&in_test, true).unwrap_err().reason,
        BailReason::ImportCycle
    );

    // An external test package importing its own package, and a test variant
    // of a package another root imports, are not cycles.
    let xtest = module(
        "xtest",
        &[
            ("a/a.go", "package a\n\nimport _ \"ex/b\"\n"),
            ("b/b.go", "package b\n"),
            (
                "b/b_test.go",
                "package b\n\nimport \"testing\"\n\nfunc TestB(t *testing.T) {}\n",
            ),
            (
                "b/x_test.go",
                "package b_test\n\nimport (\n\t\"testing\"\n\n\t_ \"ex/a\"\n\t_ \"ex/b\"\n)\n\nfunc TestX(t *testing.T) {}\n",
            ),
        ],
    );
    assert!(list(&xtest, true).is_ok());
    assert!(list(&xtest, false).is_ok());

    let _ = fs::remove_dir_all(&tmp);
}

/// Directories whose only buildable files are `*_test.go`, next to the shapes
/// that must stay out. Every expectation is what `go list [-test] ./...`
/// (go1.27.1) printed for this exact tree:
///
/// - with or without `-test`, `t1`..`t4` are listed — no GoFiles, no error
///   (go/build's NoGoError counts test files too). The native lister scanned
///   roots without opening tests when `tests: false`, called them empty, and
///   dropped them (caddy `caddytest/integration`).
/// - `t5` (everything tagged out), `t6` (only a tagged-out test) and `t7`
///   (no `.go` file) are never listed.
/// - `P_test [P.test]` imports only what its sources name: no implicit `P`.
/// - the testmain of an xtest-only package imports plain `P` only when `P`
///   has files (`x1.test` does, `t2.test` does not).
#[test]
fn test_only_directories_are_listed_like_go_list() {
    let tmp = std::env::temp_dir().join(format!(
        "guff-golist-testonly-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let internal = |p: &str| {
        format!("package {p}\n\nimport \"testing\"\n\nfunc TestX(t *testing.T) {{}}\n")
    };
    let external = |p: &str| {
        format!("package {p}_test\n\nimport \"testing\"\n\nfunc TestY(t *testing.T) {{}}\n")
    };
    write(&tmp.join("go.mod"), "module example.com/m\n\ngo 1.22\n");
    write(&tmp.join("t1/x_test.go"), &internal("t1"));
    write(&tmp.join("t2/y_test.go"), &external("t2"));
    write(&tmp.join("t3/x_test.go"), &internal("t3"));
    write(&tmp.join("t3/y_test.go"), &external("t3"));
    write(&tmp.join("t4/a.go"), "//go:build never\n\npackage t4\n");
    write(&tmp.join("t4/x_test.go"), &internal("t4"));
    write(&tmp.join("t5/a.go"), "//go:build never\n\npackage t5\n");
    write(
        &tmp.join("t5/x_test.go"),
        &format!("//go:build never\n\n{}", internal("t5")),
    );
    write(
        &tmp.join("t6/x_test.go"),
        &format!("//go:build never\n\n{}", internal("t6")),
    );
    write(&tmp.join("t7/README"), "not go\n");
    write(&tmp.join("x1/a.go"), "package x1\n\nfunc A() {}\n");
    write(&tmp.join("x1/y_test.go"), &external("x1"));
    write(&tmp.join("x2/a.go"), "package x2\n\nfunc A() {}\n");
    write(
        &tmp.join("x2/y_test.go"),
        "package x2_test\n\nimport (\n\t\"testing\"\n\t\"example.com/m/x2\"\n)\n\nfunc TestY(t *testing.T) { x2.A() }\n",
    );

    let sorted = |mut v: Vec<String>| {
        v.sort();
        v
    };
    let m = |s: &str| format!("example.com/m/{s}");

    // `tests: false` — `go list ./...`.
    let cfg = ListConfig {
        dir: tmp.clone(),
        tests: false,
        need_deps: true,
        gomodcache: Some(tmp.join("empty-cache")),
        ..ListConfig::default()
    };
    let resp = list_packages(&cfg, &["./...".to_string()]).expect("list");
    assert_eq!(
        sorted(resp.roots.clone()),
        ["t1", "t2", "t3", "t4", "x1", "x2"].map(m).to_vec()
    );
    let t1 = resp.packages.iter().find(|p| p.id == m("t1")).unwrap();
    assert!(t1.go_files.is_empty() && t1.imports.is_empty() && t1.errors.is_empty());
    assert!(
        !resp.packages.iter().any(|p| p.id.contains(".test")),
        "no test variants without tests"
    );

    // `tests: true` — `go list -test ./...`.
    let cfg = ListConfig {
        tests: true,
        ..cfg
    };
    let resp = list_packages(&cfg, &["./...".to_string()]).expect("list -test");
    let mut want: Vec<String> = ["t1", "t2", "t3", "t4", "x1", "x2"].map(m).to_vec();
    for p in ["t1", "t2", "t3", "t4", "x1", "x2"] {
        want.push(m(&format!("{p}.test")));
    }
    for p in ["t1", "t3", "t4"] {
        want.push(format!("{} [{}.test]", m(p), m(p)));
    }
    for p in ["t2", "t3", "x1", "x2"] {
        want.push(format!("{}_test [{}.test]", m(p), m(p)));
    }
    assert_eq!(sorted(resp.roots.clone()), sorted(want));

    let imports_of = |id: &str| -> Vec<String> {
        let pkg = resp
            .packages
            .iter()
            .find(|p| p.id == id)
            .unwrap_or_else(|| panic!("{id} listed"));
        sorted(pkg.imports.iter().map(|(src, _)| src.clone()).collect())
    };
    let t4v = format!("{} [{}.test]", m("t4"), m("t4"));
    let t4_files = &resp.packages.iter().find(|p| p.id == t4v).unwrap().go_files;
    assert_eq!(t4_files.len(), 1, "t4 [t4.test] is the test file alone");
    for p in ["t2", "t3", "x1"] {
        assert_eq!(
            imports_of(&format!("{}_test [{}.test]", m(p), m(p))),
            vec!["testing".to_string()],
            "{p}_test imports only what it names"
        );
    }
    assert_eq!(
        imports_of(&format!("{}_test [{}.test]", m("x2"), m("x2"))),
        vec![m("x2"), "testing".to_string()]
    );
    assert!(
        imports_of(&m("x1.test")).contains(&m("x1")),
        "xtest-only testmain links plain P when P has files"
    );
    assert!(
        !imports_of(&m("t2.test")).contains(&m("t2")),
        "and not when P has none"
    );

    let _ = fs::remove_dir_all(&tmp);
}

/// The linker's implicit deps of a command (`LinkerDeps` in cmd/go's
/// load/pkg.go). Measured against `go list -deps -test -json` (go1.27.1,
/// darwin/arm64): a `package main` that imports nothing still has the whole
/// `runtime` closure in Deps, never in Imports; `P [P.test]` inherits it;
/// the external test package and a non-main package do not get it; and a cgo
/// package's `P [P.test]` inherits `runtime/cgo` and `syscall` the same way.
#[test]
fn main_packages_list_the_linkers_implicit_deps() {
    let tmp = std::env::temp_dir().join(format!(
        "guff-golist-linkerdeps-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    write(&tmp.join("go.mod"), "module example.com/m\n\ngo 1.22\n");
    // main, no imports.
    write(&tmp.join("m0/main.go"), "package main\n\nfunc main() {}\n");
    // main + an internal test file that imports nothing either.
    write(&tmp.join("m1/main.go"), "package main\n\nfunc main() {}\n");
    write(&tmp.join("m1/h_test.go"), "package main\n\nfunc helper() {}\n");
    // main + an external test package that imports nothing.
    write(&tmp.join("m2/main.go"), "package main\n\nfunc main() {}\n");
    write(&tmp.join("m2/x_test.go"), "package main_test\n\nfunc helper() {}\n");
    // Only `package main_test` files: go/build names the package `main`.
    write(
        &tmp.join("xo/x_test.go"),
        "package main_test\n\nimport \"testing\"\n\nfunc TestY(t *testing.T) {}\n",
    );
    // main that already reaches runtime: nothing doubles up.
    write(
        &tmp.join("m3/main.go"),
        "package main\n\nimport \"errors\"\n\nvar _ = errors.New\n\nfunc main() {}\n",
    );
    // Not a command.
    write(&tmp.join("lib/a.go"), "package lib\n\nfunc F() {}\n");
    write(&tmp.join("lib/h_test.go"), "package lib\n\nfunc helper() {}\n");

    let cgo = guff_build::Context::default().cgo_enabled;
    if cgo {
        write(
            &tmp.join("c1/a.go"),
            "package c1\n\n// int x;\nimport \"C\"\n\nfunc F() {}\n",
        );
        write(&tmp.join("c1/h_test.go"), "package c1\n\nfunc helper() {}\n");
    }

    let m = |s: &str| format!("example.com/m/{s}");
    let ptest = |s: &str| format!("{} [{}.test]", m(s), m(s));
    let xtest = |s: &str| format!("{}_test [{}.test]", m(s), m(s));

    for (tests, need_deps) in [(true, true), (true, false), (false, true), (false, false)] {
        let cfg = ListConfig {
            dir: tmp.clone(),
            tests,
            need_deps,
            gomodcache: Some(tmp.join("empty-cache")),
            ..ListConfig::default()
        };
        let resp = list_packages(&cfg, &["./...".to_string()])
            .unwrap_or_else(|e| panic!("list tests={tests} need_deps={need_deps}: {e}"));
        let pkg = |id: &str| {
            resp.packages
                .iter()
                .find(|p| p.id == id)
                .unwrap_or_else(|| panic!("{id} listed (tests={tests})"))
        };
        let ctx = format!("tests={tests} need_deps={need_deps}");

        for id in [m("m0"), m("m1"), m("m2"), m("m3")] {
            let p = pkg(&id);
            assert!(p.deps.iter().any(|d| d == "runtime"), "{id} Deps has runtime ({ctx})");
            assert!(
                !p.imports.iter().any(|(src, _)| src == "runtime"),
                "{id} Imports does not ({ctx})"
            );
            let mut sorted = p.deps.clone();
            sorted.dedup();
            assert_eq!(sorted.len(), p.deps.len(), "{id} Deps has no duplicates ({ctx})");
            if need_deps {
                // The runtime closure is listed too, not just named.
                assert!(
                    p.deps.iter().any(|d| d == "internal/abi") && pkg("runtime").standard,
                    "{id} Deps is runtime's closure ({ctx})"
                );
            }
        }
        // `go list` gives m0's Deps exactly runtime's closure plus runtime.
        let rt = pkg("runtime");
        let mut want: Vec<String> = rt.deps.clone();
        want.push("runtime".into());
        want.sort();
        assert_eq!(pkg(&m("m0")).deps, want, "m0 Deps ({ctx})");

        let lib = pkg(&m("lib"));
        assert!(lib.deps.is_empty(), "a non-main package gets nothing ({ctx})");

        if tests {
            assert_eq!(pkg(&ptest("m1")).deps, want, "m1 [m1.test] inherits ({ctx})");
            assert!(pkg(&ptest("m1")).imports.is_empty(), "and lists no Imports ({ctx})");
            assert!(pkg(&xtest("m2")).deps.is_empty(), "main_test is not a command ({ctx})");
            // A command gets `P [P.test]` without internal test files, and
            // testmain links it instead of plain P — when it has files.
            assert_eq!(pkg(&ptest("m2")).deps, want, "m2 [m2.test] exists ({ctx})");
            assert_eq!(pkg(&ptest("m2")).go_files.len(), 1, "with main.go alone ({ctx})");
            let tm_imports = |s: &str| -> Vec<String> {
                let mut v: Vec<String> = pkg(&format!("{}.test", m(s)))
                    .imports
                    .iter()
                    .map(|(src, _)| src.clone())
                    .collect();
                v.sort();
                v
            };
            assert_eq!(
                tm_imports("m2"),
                vec![
                    ptest("m2"),
                    xtest("m2"),
                    "os".to_string(),
                    "reflect".to_string(),
                    "testing".to_string(),
                    "testing/internal/testdeps".to_string(),
                ],
                "m2.test ({ctx})"
            );
            assert_eq!(pkg(&ptest("xo")).deps, want, "xo [xo.test] exists ({ctx})");
            assert!(pkg(&ptest("xo")).go_files.is_empty(), "with no files ({ctx})");
            assert_eq!(pkg(&m("xo")).deps, want, "xo is a command too ({ctx})");
            assert_eq!(
                tm_imports("xo"),
                vec![
                    xtest("xo"),
                    "os".to_string(),
                    "reflect".to_string(),
                    "testing".to_string(),
                    "testing/internal/testdeps".to_string(),
                ],
                "xo.test does not link an empty xo [xo.test] ({ctx})"
            );
            assert!(pkg(&ptest("lib")).deps.is_empty(), "lib [lib.test] gets nothing ({ctx})");
            assert!(
                pkg(&format!("{}.test", m("lib"))).deps.iter().any(|d| d == "runtime"),
                "testmain links runtime ({ctx})"
            );
        } else {
            assert!(!resp.packages.iter().any(|p| p.id.contains(".test")));
        }

        if cgo {
            let implicit = ["runtime", "runtime/cgo", "syscall"];
            let ids = if tests { vec![m("c1"), ptest("c1")] } else { vec![m("c1")] };
            for id in ids {
                let p = pkg(&id);
                for d in implicit {
                    assert!(p.deps.iter().any(|x| x == d), "{id} Deps has {d} ({ctx})");
                }
                assert!(
                    !p.imports.iter().any(|(src, _)| implicit.contains(&src.as_str())),
                    "{id} Imports has none of them ({ctx})"
                );
            }
        }
    }

    let _ = fs::remove_dir_all(&tmp);
}

/// `golang.org/x/net/http/httpguts` is `vendor/golang.org/…` to `net/http`
/// and the module's own package to everyone else, in one listing, whichever
/// of the two importers is listed first.
#[test]
fn std_and_module_importers_resolve_the_same_path_apart() {
    const PATH: &str = "golang.org/x/net/http/httpguts";
    // `near`: the root imports it before `net/http` is listed.
    // `far`: a package two imports down does, after `net/http` was.
    for near in [true, false] {
        let tmp = std::env::temp_dir().join(format!(
            "guff-golist-stdvendor-{}-{}",
            std::process::id(),
            unique_suffix()
        ));
        let main = tmp.join("main");
        let cache = tmp.join("modcache");
        write(
            &main.join("go.mod"),
            "module example.com/app\n\ngo 1.22\n\nrequire golang.org/x/net v0.1.0\n",
        );
        let importer = if near { "main.go" } else { "a/b/b.go" };
        write(
            &main.join("main.go"),
            &format!(
                "package main\n\nimport (\n\t_ \"net/http\"\n\t_ \"{}\"\n)\n\nfunc main() {{}}\n",
                if near { PATH } else { "example.com/app/a" }
            ),
        );
        if !near {
            write(&main.join("a/a.go"), "package a\n\nimport _ \"example.com/app/a/b\"\n");
            write(&main.join(importer), &format!("package b\n\nimport _ \"{PATH}\"\n"));
        }
        let lib = cache.join("golang.org/x/net@v0.1.0");
        write(&lib.join("go.mod"), "module golang.org/x/net\n\ngo 1.22\n");
        write(&lib.join("http/httpguts/g.go"), "package httpguts\n");
        write_sums(&main, &cache, "golang.org/x/net", "v0.1.0");

        let cfg = ListConfig {
            dir: main.clone(),
            need_deps: true,
            gomodcache: Some(cache),
            ..ListConfig::default()
        };
        let resp = list_packages(&cfg, &[".".to_string()]).expect("list");
        let import_of = |id: &str| {
            let pkg = resp.packages.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("no {id}"));
            pkg.imports.iter().find(|(path, _)| path == PATH).map(|(_, id)| id.clone())
        };
        let ours = if near { "example.com/app" } else { "example.com/app/a/b" };
        assert_eq!(import_of(ours).as_deref(), Some(PATH), "near={near}");
        assert_eq!(import_of("net/http"), Some(format!("vendor/{PATH}")), "near={near}");
        let dir_of = |id: &str| resp.packages.iter().find(|p| p.id == id).unwrap().dir.clone();
        assert_eq!(dir_of(PATH), lib.join("http/httpguts"));
        assert!(dir_of(&format!("vendor/{PATH}")).ends_with(format!("src/vendor/{PATH}")));

        let _ = fs::remove_dir_all(&tmp);
    }
}

/// Imported packages without a buildable non-test file. Every expectation is
/// what `go list -e -deps [-test]` (go1.27.5) printed for this tree.
#[test]
fn imported_packages_the_build_excludes() {
    let tmp = std::env::temp_dir().join(format!("guff-golist-excluded-{}-{}", std::process::id(), unique_suffix()));
    let never = |p: &str| format!("//go:build never\n\npackage {p}\n");
    let m = |s: &str| format!("example.com/m/{s}");
    write(
        &tmp.join("go.mod"),
        "module example.com/m\n\ngo 1.22\n\nrequire example.com/dep v0.0.0\n\nreplace example.com/dep => ./dep\n",
    );
    write(&tmp.join("dep/go.mod"), "module example.com/dep\n\ngo 1.22\n");
    let imports: String = ["dep/p", "dep/q", "m/bc", "m/ex", "m/ext", "m/hc", "m/testonly", "m/testonlyx"]
        .iter()
        .map(|p| format!("\t_ \"example.com/{p}\"\n"))
        .collect();
    write(&tmp.join("a/a.go"), &format!("package a\n\nimport (\n{imports})\n"));
    write(&tmp.join("a/a_test.go"), "package a\n\nimport _ \"example.com/m/ex2\"\n");
    for p in ["ex", "ex2", "lone", "hc", "ext", "testonlyx"] {
        write(&tmp.join(p).join("x.go"), &never(p));
    }
    write(&tmp.join("ext/x_test.go"), &never("ext"));
    write(&tmp.join("hc/x.c"), "int x;\n");
    write(&tmp.join("bc/x.go"), "/*\nlicense\n*/\n\n//go:build never\n\npackage bc\n");
    write(&tmp.join("testonly/x_test.go"), "package testonly\n");
    write(&tmp.join("testonlyx/x_test.go"), "package testonlyx_test\n");
    write(&tmp.join("dep/p/x.go"), &never("p"));
    write(&tmp.join("dep/q/q_test.go"), "package q\n");

    // Reached by the walk as well (`./...`), and by the import alone (`./a`).
    for (pattern, tests) in [("./...", true), ("./...", false), ("./a", true), ("./a", false)] {
        let cfg = ListConfig {
            dir: tmp.clone(),
            tests,
            need_deps: true,
            gomodcache: Some(tmp.join("empty-cache")),
            ..ListConfig::default()
        };
        let resp = list_packages(&cfg, &[pattern.to_string()]).expect("list");
        let find = |id: &str| resp.packages.iter().find(|p| p.id == id);
        let excluded = |id: &str, dir: &str, ignored: &[&str]| {
            let p = find(id).unwrap_or_else(|| panic!("{pattern} {tests}: no {id}"));
            // Collected from its components: the message has the OS separator.
            let dir: std::path::PathBuf = tmp.join(dir).components().collect();
            assert_eq!(p.errors.len(), 1, "{id}: {:?}", p.errors);
            assert_eq!(p.errors[0].pos, "", "{id}");
            assert_eq!(p.errors[0].msg, format!("build constraints exclude all Go files in {}", dir.display()));
            assert_eq!(p.ignored_files, ignored.iter().map(|f| dir.join(f)).collect::<Vec<_>>(), "{id}");
            assert!(p.dep_only && p.name.is_empty() && p.go_files.is_empty() && p.deps.is_empty(), "{id}: {p:?}");
            assert!(p.module.is_some() && !resp.roots.contains(&p.id), "{id}");
        };
        excluded("example.com/dep/p", "dep/p", &["x.go"]);
        for p in ["bc", "ex", "hc"] {
            excluded(&m(p), p, &["x.go"]);
        }
        excluded(&m("ext"), "ext", &["x.go", "x_test.go"]);
        assert_eq!(find(&m("ex2")).is_some(), tests, "{pattern}: imported by a test only");
        if tests {
            excluded(&m("ex2"), "ex2", &["x.go"]);
        }
        assert!(find(&m("lone")).is_none(), "nothing imports it");
        for (id, name) in [("example.com/dep/q", "q"), (&m("testonly"), "testonly"), (&m("testonlyx"), "testonlyx")] {
            let p = find(id).unwrap_or_else(|| panic!("{pattern} {tests}: no {id}"));
            assert_eq!(p.name, name);
            assert!(p.errors.is_empty() && p.go_files.is_empty(), "{id}: {p:?}");
        }
        let a = find(&m("a")).unwrap();
        assert!(a.errors.is_empty() && a.deps.contains(&m("ex")) && a.deps.contains(&"example.com/dep/p".to_string()));
    }

    // `no Go files in <dir>`, `import "p" is a program, not an importable
    // package`, `use of internal package p not allowed` and what is wrong with
    // the header of an excluded file are left to `go list`.
    write(&tmp.join("und/_x.go"), "package und\n");
    write(&tmp.join("u/u.go"), "package u\n\nimport _ \"example.com/m/und\"\n");
    write(&tmp.join("cmd/x_test.go"), "package main\n");
    write(&tmp.join("v/v.go"), "package v\n\nimport _ \"example.com/m/cmd\"\n");
    let cfg = ListConfig {
        dir: tmp.clone(),
        need_deps: true,
        gomodcache: Some(tmp.join("empty-cache")),
        ..ListConfig::default()
    };
    let mut left_to_go = vec!["./u".to_string(), "./v".to_string()];
    let mut imported_by = |name: &str, path: &str| {
        write(&tmp.join(name).join("a.go"), &format!("package a\n\nimport _ \"{path}\"\n"));
        left_to_go.push(format!("./{name}"));
    };
    write(&tmp.join("dep/internal/k/x_test.go"), "package k\n");
    imported_by("i1", "example.com/dep/internal/k");
    write(&tmp.join("dep/internal/x.go"), &never("internal"));
    write(&tmp.join("dep/internal/x_test.go"), "package internal\n");
    imported_by("i2", "example.com/dep/internal");
    for (i, rest) in [
        "",
        "package {{.Name}}\n",
        "<<<<<<< HEAD\npackage k\n",
        "package k\n\nimport",
        "package k\n\nimport (\n",
        "package k\n\nimport (\n\t\"fmt\"\n",
        "package k\n\nimport \"fmt\n",
        "package k\n\nimport fmt\n",
        "package k\n\nimport \"a b\"\n",
    ]
    .iter()
    .enumerate()
    {
        write(&tmp.join(format!("h{i}/x.go")), &format!("//go:build never\n\n{rest}"));
        imported_by(&format!("ih{i}"), &m(&format!("h{i}")));
        write(&tmp.join(format!("t{i}/x.go")), &format!("//go:build never\n\n{rest}"));
        write(&tmp.join(format!("t{i}/x_test.go")), "package k\n");
        imported_by(&format!("it{i}"), &m(&format!("t{i}")));
    }
    write(&tmp.join("hos/x_plan9.go"), "package {{.Name}}\n");
    imported_by("ihos", &m("hos"));
    // The walk reaches the excluded package itself.
    left_to_go.push("./...".to_string());
    for pattern in &left_to_go {
        let bail = list_packages(&cfg, &[pattern.to_string()]).unwrap_err();
        assert_eq!(bail.reason, BailReason::PackageError, "{bail}");
    }

    // An importer of a package that does not build is not built either, and
    // only that would find its bad `//go:debug`.
    let bad = "//go:debug bogus=1\n\npackage main\n\n";
    write(&tmp.join("w/w.go"), bad);
    write(&tmp.join("w1/w.go"), &format!("{bad}import _ \"example.com/m/testonly\"\n"));
    write(&tmp.join("w2/w.go"), &format!("{bad}import _ \"example.com/m/ex\"\n"));
    let cfg = ListConfig { upstream_export_data: true, ..cfg };
    for (dir, errors) in [("w", 1), ("w1", 0), ("w2", 0)] {
        let resp = list_packages(&cfg, &[format!("./{dir}")]).expect("list");
        let w = resp.packages.iter().find(|p| p.id == m(dir)).unwrap();
        assert_eq!(w.errors.len(), errors, "{dir}: {:?}", w.errors);
    }

    let _ = fs::remove_dir_all(&tmp);
}

/// Imports `cmd/go` refuses although the package is there are left to it, and
/// those that only look like one are not. Each was checked with golangci-lint
/// 2.16.0 (go1.27.5).
#[test]
fn imports_cmd_go_refuses() {
    let tmp = std::env::temp_dir().join(format!("guff-golist-refused-{}-{}", std::process::id(), unique_suffix()));
    write(
        &tmp.join("go.mod"),
        "module example.com/m\n\ngo 1.22\n\nrequire (\n\texample.com v0.0.0\n\texample.com/dep v0.0.0\n)\n\n\
         replace (\n\texample.com => ./up\n\texample.com/dep => ./dep\n)\n",
    );
    write(&tmp.join("up/go.mod"), "module example.com\n\ngo 1.22\n");
    write(&tmp.join("dep/go.mod"), "module example.com/dep\n\ngo 1.22\n");
    for (dir, name) in [
        ("up/internal/x", "x"),
        ("dep/internal", "internal"),
        ("dep/internal/x", "x"),
        ("a/internal/x", "x"),
        ("a/internal/x/internal", "internal"),
        ("internal/k/internal/y", "y"),
        ("a/internalx", "internalx"),
        ("a/xinternal/y", "y"),
        ("a/vendor", "vendor"),
        ("a/vendor/x", "x"),
        ("cmd", "main"),
        ("dep/cmd", "main"),
    ] {
        write(&tmp.join(dir).join("x.go"), &format!("package {name}\n"));
    }
    write(&tmp.join("a/internal/t/t_test.go"), "package t\n");
    write(&tmp.join("a/internal/ex/x.go"), "//go:build never\n\npackage ex\n");
    write(&tmp.join("dep/ok/p.go"), "package ok\n\nimport _ \"example.com/dep/internal/x\"\n");
    write(&tmp.join("dep/bad/p.go"), "package bad\n\nimport _ \"internal/abi\"\n");

    // (importing file, its package, import path, refused)
    let cases = [
        ("p1/p.go", "p", "example.com/dep/internal/x", true),
        ("p2/p.go", "p", "example.com/dep/internal", true),
        ("p3/p.go", "p", "internal/abi", true),
        ("p4/p.go", "p", "net/http/internal", true),
        ("p5/p.go", "p", "crypto/internal/fips140/sha256", true),
        ("p6/p.go", "p", "example.com/m/a/internal/x", true),
        // `a` is not a parent of `ab`.
        ("ab/p.go", "p", "example.com/m/a/internal/x", true),
        // The last `internal` counts.
        ("a/p1/p.go", "p", "example.com/m/internal/k/internal/y", true),
        ("p7/p_test.go", "p", "example.com/m/a/internal/x", true),
        ("p8/p_test.go", "p_test", "example.com/m/a/internal/x", true),
        ("p9/p_test.go", "p", "testing/internal/testdeps", true),
        ("p10/p.go", "p", "example.com/m/a/internal/t", true),
        ("p11/p.go", "p", "example.com/dep/bad", true),
        ("p12/p.go", "p", "example.com/m/cmd", true),
        ("p13/p_test.go", "p_test", "example.com/m/cmd", true),
        ("p14/p.go", "p", "example.com/dep/cmd", true),
        ("p15/p.go", "p", "example.com/m/a/vendor/x", true),
        ("a/p2/p.go", "p", "example.com/m/a/vendor/x", true),
        ("p16/p.go", "p", "vendor/golang.org/x/net/idna", true),
        ("a/ok1/p.go", "p", "example.com/m/a/internal/x", false),
        ("a/p.go", "a", "example.com/m/a/internal/x", false),
        ("a/ok2/p_test.go", "p_test", "example.com/m/a/internal/x", false),
        ("a/internal/x/ok/p.go", "p", "example.com/m/a/internal/x/internal", false),
        ("a/ok3/p.go", "p", "example.com/m/a/internal/t", false),
        // The import path decides, not the directory or the module.
        ("ok1/p.go", "p", "example.com/internal/x", false),
        ("ok2/p.go", "p", "example.com/m/a/internalx", false),
        ("ok3/p.go", "p", "example.com/m/a/xinternal/y", false),
        ("ok4/p.go", "p", "example.com/dep/ok", false),
        // It does not load, and that error is the one reported.
        ("ok5/p.go", "p", "example.com/m/a/internal/ex", false),
        ("ok6/p.go", "p", "example.com/m/a/vendor", false),
        ("cmd/x_test.go", "main_test", "example.com/m/cmd", false),
    ];
    for (file, name, path, refused) in cases {
        write(&tmp.join(file), &format!("package {name}\n\nimport _ \"{path}\"\n"));
        let cfg = ListConfig {
            dir: tmp.clone(),
            tests: true,
            need_deps: true,
            gomodcache: Some(tmp.join("empty-cache")),
            ..ListConfig::default()
        };
        let dir = file.rsplit_once('/').unwrap().0;
        match list_packages(&cfg, &[format!("./{dir}")]) {
            Err(bail) => {
                assert!(refused, "{file}: {bail}");
                assert_eq!(bail.reason, BailReason::PackageError, "{file}: {bail}");
                assert!(bail.detail.contains("may not import"), "{file}: {bail}");
            }
            Ok(_) => assert!(!refused, "{file} imports {path}"),
        }
    }

    let _ = fs::remove_dir_all(&tmp);
}
