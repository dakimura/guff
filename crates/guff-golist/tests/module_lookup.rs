//! Which module an import comes from: `modload`'s `importFromModules`, with
//! each answer measured against `go list` 1.27.5 (and golangci-lint 2.16.0,
//! whose findings follow from the copy that was read).

use std::fs;
use std::path::{Path, PathBuf};

use guff_golist::{list_packages, BailReason, ListConfig, ListResponse};

/// A tree of its own; the counter keeps two made in one clock tick apart. Every
/// `go.sum` has the modules of `cache`: see `tests/gosum.rs` for what else.
fn tree(files: &[(&str, &str)]) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!(
        "guff-golist-lookup-{}-{nanos}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    for (path, body) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }
    let mut sums = std::collections::BTreeSet::new();
    for (path, _) in files {
        let Some((module, rest)) = path.strip_prefix("cache/").and_then(|p| p.split_once('@')) else {
            continue;
        };
        let version = rest.split('/').next().unwrap();
        let dir = root.join("cache/cache/download").join(module).join("@v");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(format!("{version}.ziphash")), "h1:zip=").unwrap();
        let go_mod = dir.join(format!("{version}.mod"));
        if !go_mod.exists() {
            fs::write(go_mod, "module ex.com/d\n").unwrap();
        }
        sums.insert(format!("{module} {version} h1:zip=\n{module} {version}/go.mod h1:+XzRKL5DdaYRXTiVQo5Rl8f+QPr0NB6TY5CRyQnVbD0=\n"));
    }
    // A workspace needs none, and its go.mod files in `cache` have more to say.
    if files.iter().any(|(path, _)| path.ends_with("go.work")) {
        sums.clear();
    }
    for (path, _) in files.iter().filter(|(path, _)| path.ends_with("go.mod") && !path.starts_with("cache/")) {
        fs::write(root.join(path).with_file_name("go.sum"), sums.iter().map(String::as_str).collect::<String>()).unwrap();
    }
    root
}

fn list(root: &Path, dir: &str, tests: bool) -> Result<ListResponse, BailReason> {
    let cfg = ListConfig {
        dir: root.join(dir),
        tests,
        need_deps: true,
        gomodcache: Some(root.join("cache")),
        ..ListConfig::default()
    };
    list_packages(&cfg, &["./...".to_string()]).map_err(|b| b.reason)
}

/// `<directory> <module>[ main]` of a package, or why there is no listing.
fn found(root: &Path, dir: &str, import: &str) -> Result<String, BailReason> {
    let resp = list(root, dir, false)?;
    let p = resp.packages.iter().find(|p| p.id == import).unwrap_or_else(|| panic!("no {import}"));
    let rel = p.dir.strip_prefix(root).unwrap_or(&p.dir).to_string_lossy().replace('\\', "/");
    let m = p.module.as_ref().map(|m| (m.path.as_str(), m.main)).unwrap_or_default();
    Ok(format!("{rel} {}{}", m.0, if m.1 { " main" } else { "" }))
}

const P: &str = "package p\n";
const D: &str = "module ex.com/d\n";
const Y: &str = "module ex.com/y\n";

/// The module `ex/x` at `main`, whose only package imports `import`. `ex/x/api`
/// v1.0.0, `ex/y` v1.0.0 and `ex/y/in` v1.0.0 and v1.1.0 are in the cache.
fn module(go_mod: &str, import: &str, more: &[(&str, &str)]) -> PathBuf {
    let go_mod = format!("module ex.com/x\n\ngo 1.22\n\n{go_mod}\n");
    let main = format!("package main\n\nimport _ \"{import}\"\n\nfunc main() {{}}\n");
    let mut files = vec![
        ("main/go.mod", go_mod.as_str()),
        ("main/m.go", main.as_str()),
        ("cache/ex.com/x/api@v1.0.0/a.go", P),
        ("cache/ex.com/x/api@v1.0.0/sub/a.go", P),
        ("cache/ex.com/y@v1.0.0/a.go", P),
        ("cache/ex.com/y@v1.0.0/in/a.go", P),
        ("cache/ex.com/y@v1.0.0/in/z/a.go", P),
        ("cache/ex.com/y/in@v1.0.0/other/a.go", P),
        ("cache/ex.com/y/in@v1.1.0/a.go", P),
    ];
    files.extend_from_slice(more);
    tree(&files)
}

#[test]
fn an_import_is_looked_for_in_every_module_that_could_hold_it() {
    const API: &str = "ex.com/x/api";
    const NESTED: &[(&str, &str)] =
        &[("main/api/go.mod", "module ex.com/x/api\n\ngo 1.22\n"), ("main/api/a.go", P), ("main/api/sub/a.go", P)];
    const PLAIN: &[(&str, &str)] = &[("main/api/a.go", P)];
    let require = "require ex.com/x/api v1.0.0";
    let replaced = "require ex.com/x/api v1.0.0\nreplace ex.com/x/api => ./api";
    let missing = Err(BailReason::UnresolvedImport);
    let ok = |s: &str| Ok(s.to_string());

    for (what, go_mod, import, more, want) in [
        // A directory with its own go.mod is not the outer module's.
        ("required", require, API, NESTED, ok("cache/ex.com/x/api@v1.0.0 ex.com/x/api")),
        ("required, below", require, "ex.com/x/api/sub", NESTED, ok("cache/ex.com/x/api@v1.0.0/sub ex.com/x/api")),
        ("replaced", replaced, API, NESTED, ok("main/api ex.com/x/api")),
        ("replaced, below", replaced, "ex.com/x/api/sub", NESTED, ok("main/api/sub ex.com/x/api")),
        ("neither", "", API, NESTED, missing.clone()),
        ("replaced only", "replace ex.com/x/api => ./api", API, NESTED, missing.clone()),
        // The same directory without one is, and then the required copy makes two.
        ("own", "", API, PLAIN, ok("main/api ex.com/x main")),
        ("two", require, API, PLAIN, missing.clone()),
        ("two, one excluded", require, API, &[("main/api/a.go", "//go:build ignore\n\npackage p\n")], missing.clone()),
        // Without a Go file it is no package.
        ("no Go file", require, API, &[("main/api/README", "")], ok("cache/ex.com/x/api@v1.0.0 ex.com/x/api")),
        ("a directory x.go", require, API, &[("main/api/x.go/README", "")], ok("cache/ex.com/x/api@v1.0.0 ex.com/x/api")),
        ("no Go file at all", "", API, &[("main/api/README", "")], Err(BailReason::PackageError)),
        // One the build excludes is found all the same, with its error.
        ("excluded", "", API, &[("main/api/a.go", "//go:build ignore\n\npackage p\n")], ok("main/api ex.com/x main")),
        // Below a `replace` to a directory.
        (
            "replaced, nested",
            "require ex.com/y v1.0.0\nreplace ex.com/y => ../y",
            "ex.com/y/in",
            &[("y/go.mod", "module ex.com/y\n"), ("y/in/go.mod", "module ex.com/y/in\n"), ("y/in/a.go", P)],
            missing.clone(),
        ),
        (
            "replaced, nested, required",
            "require ex.com/y v1.0.0\nrequire ex.com/y/in v1.1.0\nreplace ex.com/y => ../y",
            "ex.com/y/in",
            &[("y/go.mod", "module ex.com/y\n"), ("y/in/go.mod", "module ex.com/y/in\n"), ("y/in/a.go", P)],
            ok("cache/ex.com/y/in@v1.1.0 ex.com/y/in"),
        ),
        // Not always the longest module path.
        (
            "the shorter has it",
            "require ex.com/y v1.0.0\nrequire ex.com/y/in v1.0.0",
            "ex.com/y/in/z",
            &[],
            ok("cache/ex.com/y@v1.0.0/in/z ex.com/y"),
        ),
        (
            "both have it",
            "require ex.com/y v1.0.0\nrequire ex.com/y/in v1.1.0",
            "ex.com/y/in",
            &[],
            missing.clone(),
        ),
        // Even one that does not hold the package has to be there to say so.
        (
            "not downloaded",
            "require ex.com/y v1.0.1\nrequire ex.com/y/in v1.1.0",
            "ex.com/y/in",
            &[],
            Err(BailReason::ModuleNotInCache),
        ),
        // A `replace` for the version goes before one for any.
        (
            "two replaces",
            "require ex.com/y v1.0.0\nreplace ex.com/y => ../any\nreplace ex.com/y v1.0.0 => ../this",
            "ex.com/y",
            &[("any/go.mod", Y), ("any/a.go", P), ("this/go.mod", Y), ("this/a.go", P)],
            ok("this ex.com/y"),
        ),
        // `go list` reads the `go.mod` of the directory, and fails without one.
        (
            "replaced by no module",
            "require ex.com/y v1.0.0\nreplace ex.com/y => ../y",
            "ex.com/y",
            &[("y/a.go", P)],
            Err(BailReason::Io),
        ),
    ] {
        let root = module(go_mod, import, more);
        assert_eq!(found(&root, "main", import), want, "{what}");
        let _ = fs::remove_dir_all(&root);
    }
}

#[test]
fn vendor_mode_has_the_same_boundary() {
    let go_mod = "require ex.com/x/api v1.0.0\nreplace ex.com/x/api => ./api";
    let vendored = [
        ("main/vendor/modules.txt", "# ex.com/x/api v1.0.0 => ./api\n## explicit; go 1.22\nex.com/x/api\n# ex.com/x/api => ./api\n"),
        ("main/vendor/ex.com/x/api/a.go", P),
        ("main/api/a.go", P),
        ("main/api/go.mod", "module ex.com/x/api\n\ngo 1.22\n"),
    ];
    let root = module(go_mod, "ex.com/x/api", &vendored);
    assert_eq!(found(&root, "main", "ex.com/x/api"), Ok("main/vendor/ex.com/x/api ex.com/x/api".to_string()));
    fs::remove_file(root.join("main/api/go.mod")).unwrap();
    assert_eq!(found(&root, "main", "ex.com/x/api"), Err(BailReason::UnresolvedImport), "in both");
    let _ = fs::remove_dir_all(&root);
}

/// A workspace has one build list: the highest version any module requires (a
/// release is above its pre-releases), and any module's `replace` for it.
#[test]
fn a_workspace_selects_and_replaces_for_all_its_modules() {
    for (what, a, b, want) in [
        ("another module's replace", "v1.0.0\nreplace ex.com/d => ../d", "v1.1.0", "d ex.com/d"),
        ("a release", "v1.0.0", "v1.0.0-rc.1", "cache/ex.com/d@v1.0.0 ex.com/d"),
        ("pre-releases by number", "v1.0.0-rc.9", "v1.0.0-rc.10", "cache/ex.com/d@v1.0.0-rc.10 ex.com/d"),
    ] {
        let go_mod = |m: &str, req: &str| format!("module ex.com/{m}\n\ngo 1.22\n\nrequire ex.com/d {req}\n");
        let root = tree(&[
            ("go.work", "go 1.22\n\nuse (\n\t./a\n\t./b\n)\n"),
            ("a/go.mod", &go_mod("a", a)),
            ("a/a.go", "package a\n\nimport _ \"ex.com/d\"\n"),
            ("b/go.mod", &go_mod("b", b)),
            ("b/b.go", "package b\n\nimport _ \"ex.com/d\"\n"),
            ("d/go.mod", D),
            ("d/a.go", P),
            ("cache/ex.com/d@v1.0.0/a.go", P),
            ("cache/ex.com/d@v1.0.0-rc.1/a.go", P),
            ("cache/ex.com/d@v1.0.0-rc.9/a.go", P),
            ("cache/ex.com/d@v1.0.0-rc.10/a.go", P),
            ("cache/ex.com/d@v1.1.0/a.go", P),
            ("cache/cache/download/ex.com/d/@v/v1.0.0.mod", D),
            ("cache/cache/download/ex.com/d/@v/v1.0.0-rc.1.mod", D),
            ("cache/cache/download/ex.com/d/@v/v1.0.0-rc.9.mod", D),
            ("cache/cache/download/ex.com/d/@v/v1.0.0-rc.10.mod", D),
        ]);
        for dir in ["a", "b"] {
            assert_eq!(found(&root, dir, "ex.com/d"), Ok(want.to_string()), "{what}, from {dir}");
        }
        let _ = fs::remove_dir_all(&root);
    }
}

/// `readModGraph`: in a workspace what a dependency requires counts too, as
/// far down as its `go` line has it. `a` requires `ex.com/x` v1.0.0.
///
/// The golden case `gowork-selected-versions` has the main rows as
/// golangci-lint sees them.
#[test]
fn a_dependency_raises_the_versions_a_workspace_selects() {
    const Y: &str = "require ex.com/y v1.0.0";
    const V12: &str = "require ex.com/x v1.2.0";
    let ok = |s: &str| Ok(s.to_string());
    let x = |v: &str| Ok(format!("cache/ex.com/x@{v} ex.com/x"));
    let y = |go: &str, more: &str| format!("module ex.com/y\n\n{go}\n\n{more}\n");
    let z = |go: &str, more: &str| format!("module ex.com/z\n\n{go}\n\n{more}\n");
    let z1 = "require ex.com/z v1.0.0";
    let quoted = "require (\n\t\"ex.com/x\" v1.2 // indirect\n)";
    const YM: &str = "ex.com/y/@v/v1.0.0.mod";
    const ZM: &str = "ex.com/z/@v/v1.0.0.mod";
    const Z1M: &str = "ex.com/z/@v/v1.1.0.mod";
    for (what, a, work, mods, want) in [
        ("nobody asks for more", Y, "", vec![(YM, y("go 1.22", ""))], x("v1.0.0")),
        ("a dependency does", Y, "", vec![(YM, y("go 1.22", V12))], x("v1.2.0")),
        ("in the older spelling", Y, "", vec![(YM, y("", quoted))], x("v1.2.0")),
        ("one of a dependency's", Y, "", vec![(YM, y("go 1.22", z1)), (ZM, z("go 1.22", V12))], x("v1.0.0")),
        ("and it is unpruned", Y, "", vec![(YM, y("go 1.16", z1)), (ZM, z("go 1.22", V12))], x("v1.2.0")),
        ("and it has no go line", Y, "", vec![(YM, y("", z1)), (ZM, z("go 1.22", V12))], x("v1.2.0")),
        // The version of z that is selected is followed from the start again.
        (
            "one that was raised",
            "require ex.com/y v1.0.0\nrequire ex.com/z v1.0.0",
            "",
            vec![
                (YM, y("go 1.22", "require ex.com/z v1.1.0")),
                (ZM, z("go 1.22", "")),
                (Z1M, z("go 1.22", "require ex.com/w v1.0.0")),
                ("ex.com/w/@v/v1.0.0.mod", format!("module ex.com/w\n\ngo 1.22\n\n{V12}\n")),
            ],
            x("v1.2.0"),
        ),
        // Whatever stands for a module speaks for it.
        ("replaced in go.mod", "require ex.com/y v1.0.0\nreplace ex.com/y => ../y", "", vec![], x("v1.2.0")),
        ("replaced in go.work", Y, "replace ex.com/y v1.0.0 => ./y", vec![], x("v1.2.0")),
        (
            "replaced by another",
            "require ex.com/y v1.0.0\nreplace ex.com/y => ex.com/z v1.0.0",
            "",
            vec![(ZM, z("go 1.22", V12))],
            x("v1.2.0"),
        ),
        ("the version raised to is replaced", Y, "replace ex.com/x v1.2.0 => ./x", vec![(YM, y("go 1.22", V12))], ok("x ex.com/x")),
        ("excluded", "require ex.com/y v1.0.0\nexclude ex.com/x v1.2.0", "", vec![(YM, y("go 1.22", V12))], x("v1.0.0")),
        (
            "excluded, in a block",
            "require ex.com/y v1.0.0\nexclude (\n\tex.com/x v1.2.0\n)",
            "",
            vec![(YM, y("go 1.22", V12))],
            x("v1.0.0"),
        ),
        // For `go list` to fetch, or to refuse.
        ("no go.mod of it", Y, "", vec![], Err(BailReason::ModuleNotInCache)),
        ("no sources", Y, "", vec![(YM, y("go 1.22", "require ex.com/x v1.3.0"))], Err(BailReason::ModuleNotInCache)),
        ("another module's go.mod", Y, "", vec![(YM, z("go 1.22", V12))], Err(BailReason::Io)),
        ("a go1.21rc1 prunes", Y, "", vec![(YM, y("go 1.21rc1", z1)), (ZM, z("go 1.22", V12))], x("v1.0.0")),
        ("excluded, a tab", "require ex.com/y v1.0.0\nexclude\tex.com/x v1.2.0", "", vec![(YM, y("go 1.22", V12))], x("v1.0.0")),
        ("excluded, quoted", "require ex.com/y v1.0.0\nexclude \"ex.com/x\" v1.2.0", "", vec![(YM, y("go 1.22", V12))], x("v1.0.0")),
        ("a block that is a tool's", "require ex.com/y v1.0.0\nrequire ()\ntool (\n\tex.com/x\n)", "", vec![(YM, y("go 1.22", V12))], x("v1.2.0")),
        ("a merge conflict", "require (\n\tex.com/y v1.0.0\n=======\n)", "", vec![(YM, y("go 1.22", V12))], Err(BailReason::Io)),
        ("a major version not in the path", Y, "", vec![(YM, y("go 1.22", "require ex.com/x v2.0.0"))], Err(BailReason::Io)),
        ("too new a go", Y, "", vec![(YM, y("go 1.999", ""))], Err(BailReason::Io)),
        ("not a version", Y, "", vec![(YM, y("go 1.22", "require ex.com/x master"))], Err(BailReason::Io)),
        (
            "one directory for two",
            "require ex.com/y v1.0.0\nreplace ex.com/y => ../y\nreplace ex.com/x => ../y",
            "",
            vec![],
            Err(BailReason::UnresolvedImport),
        ),
    ] {
        let mods: Vec<(String, String)> =
            mods.into_iter().map(|(file, text)| (format!("cache/cache/download/{file}"), text)).collect();
        let work = format!("go 1.22\n\nuse ./a\n\n{work}\n");
        let go_mod = format!("module ex.com/a\n\ngo 1.22\n\nrequire ex.com/x v1.0.0\n{a}\n");
        let local = y("go 1.22", V12);
        let mut files = vec![
            ("go.work", work.as_str()),
            ("a/go.mod", &go_mod),
            ("a/a.go", "package a\n\nimport _ \"ex.com/x\"\n"),
            ("y/go.mod", &local),
            ("x/go.mod", "module ex.com/x\n"),
            ("x/a.go", P),
            ("cache/ex.com/x@v1.0.0/a.go", P),
            ("cache/ex.com/x@v1.2.0/a.go", P),
            ("cache/cache/download/ex.com/x/@v/v1.0.0.mod", "module ex.com/x\n"),
            ("cache/cache/download/ex.com/x/@v/v1.2.0.mod", "module ex.com/x\n"),
            ("cache/cache/download/ex.com/x/@v/v1.3.0.mod", "module ex.com/x\n"),
        ];
        files.extend(mods.iter().map(|(file, text)| (file.as_str(), text.as_str())));
        let root = tree(&files);
        assert_eq!(found(&root, "a", "ex.com/x"), want, "{what}");
        let _ = fs::remove_dir_all(&root);
    }
}

/// A module nobody requires but a dependency of a dependency is not one to
/// import from, though it is there for the dependency.
#[test]
fn what_a_workspace_requires_implicitly() {
    let mods = [
        ("go.work", "go 1.22\n\nuse ./a\n"),
        ("a/go.mod", "module ex.com/a\n\ngo 1.22\n\nrequire ex.com/y v1.0.0\n"),
        ("cache/ex.com/y@v1.0.0/a.go", "package y\n\nimport _ \"ex.com/z\"\n"),
        ("cache/ex.com/z@v1.0.0/a.go", "package z\n\nimport _ \"ex.com/w\"\n"),
        ("cache/ex.com/w@v1.0.0/a.go", P),
        ("cache/cache/download/ex.com/y/@v/v1.0.0.mod", "module ex.com/y\n\ngo 1.22\n\nrequire ex.com/z v1.0.0\n"),
        ("cache/cache/download/ex.com/z/@v/v1.0.0.mod", "module ex.com/z\n\ngo 1.22\n\nrequire ex.com/w v1.0.0\n"),
    ];
    let with = |more: &[(&'static str, &'static str)]| tree(&[&mods[..], more].concat());
    let a = ("a/a.go", "package a\n\nimport _ \"ex.com/y\"\n");
    // Neither z's go.mod nor w's is read, so w is not in the build list at all.
    let root = with(&[a, ("cache/ex.com/z@v1.0.0/a.go", P)]);
    assert_eq!(found(&root, "a", "ex.com/z"), Ok("cache/ex.com/z@v1.0.0 ex.com/z".to_string()));
    let _ = fs::remove_dir_all(&root);
    let root = with(&[a]);
    assert_eq!(found(&root, "a", "ex.com/w").err(), Some(BailReason::UnresolvedImport));
    let _ = fs::remove_dir_all(&root);
    let root = with(&[
        a,
        ("cache/ex.com/z@v1.0.0/a.go", P),
        ("cache/ex.com/z@v1.0.0/go.mod", "module ex.com/other\n"),
    ]);
    assert_eq!(list(&root, "a", false).err(), Some(BailReason::Io), "another module's go.mod");
    let _ = fs::remove_dir_all(&root);
    for (file, body) in [
        ("a/a.go", "package a\n\nimport _ \"ex.com/z\"\n"),
        ("a/a_test.go", "package a\n\nimport _ \"ex.com/z\"\n"),
    ] {
        let root = with(&[a, ("cache/ex.com/z@v1.0.0/a.go", P), (file, body)]);
        assert_eq!(list(&root, "a", true).err(), Some(BailReason::UnresolvedImport), "{file}");
        let _ = fs::remove_dir_all(&root);
    }
}

/// `module . listed in go.work file requires go >= 1.23`.
#[test]
fn a_workspace_older_than_its_modules() {
    for (work, go, fails) in [("1.22", "1.23", true), ("1.23", "1.23", false), ("1.18", "1.20", false), ("", "1.21", true)] {
        let work = if work.is_empty() { String::new() } else { format!("go {work}\n") };
        let root = tree(&[
            ("go.work", &format!("{work}\nuse ./a\n")),
            ("a/go.mod", &format!("module ex.com/a\n\ngo {go}\n")),
            ("a/a.go", P),
        ]);
        assert_eq!(list(&root, "a", false).err(), fails.then_some(BailReason::GoWork), "{work:?} {go}");
        let _ = fs::remove_dir_all(&root);
    }
}

/// `replacementFrom`: the last module to replace a version has its way, unless
/// it names the version and one before it says otherwise. `a` and `b` are the
/// lines the two `go.mod` files add, and `uses` the order of `go.work`.
#[test]
fn which_modules_replace_a_workspace_uses() {
    let conflict = Err(BailReason::GoWork);
    let ok = |dir: &str| Ok(format!("{dir} ex.com/d"));
    let any = "replace ex.com/d => ../d1";
    let this = "replace ex.com/d v1.0.0 => ../d2";
    for (what, uses, a, b, work, want) in [
        ("this version, then any", "b a", any, this, "", ok("d1")),
        ("any, then this version", "a b", any, this, "", conflict.clone()),
        ("any, then this version, the same", "a b", any, "replace ex.com/d v1.0.0 => ../d1", "", ok("d1")),
        ("any, then a module with none", "a b", any, "", "", ok("d1")),
        ("any, then both", "a b", any, "replace ex.com/d => ../d1\nreplace ex.com/d v1.0.0 => ../d2", "", conflict.clone()),
        ("both, then any", "b a", any, "replace ex.com/d => ../d1\nreplace ex.com/d v1.0.0 => ../d2", "", ok("d1")),
        ("go.work settles it", "a b", any, this, "replace ex.com/d v1.0.0 => ./d2", ok("d2")),
        ("go.work, another version", "a b", any, this, "replace ex.com/d v1.9.0 => ./d2", conflict.clone()),
        ("go.work twice", "a b", "", "", "replace ex.com/d => ./d1\nreplace ex.com/d => ./d2", conflict.clone()),
        ("one module twice", "a", "replace ex.com/d => ../d1\nreplace ex.com/d => ../d2", "", "", conflict.clone()),
        ("one module twice the same", "a", "replace ex.com/d => ../d1\nreplace ex.com/d => ../d1", "", "", ok("d1")),
    ] {
        let uses: String = uses.split(' ').map(|m| format!("use ./{m}\n")).collect();
        let go_mod = |m: &str, more: &str| format!("module ex.com/{m}\n\ngo 1.22\n\nrequire ex.com/d v1.0.0\n{more}\n");
        let root = tree(&[
            ("go.work", &format!("go 1.22\n\n{uses}{work}\n")),
            ("a/go.mod", &go_mod("a", a)),
            ("a/a.go", "package a\n\nimport _ \"ex.com/d\"\n"),
            ("b/go.mod", &go_mod("b", b)),
            ("b/b.go", "package b\n"),
            ("d1/go.mod", D),
            ("d1/a.go", P),
            ("d2/go.mod", D),
            ("d2/a.go", P),
        ]);
        assert_eq!(found(&root, "a", "ex.com/d"), want, "{what}");
        let _ = fs::remove_dir_all(&root);
    }
}

/// `text/template` of a module `text` is ambiguous; `text/mine` is not. And
/// `net/http` keeps to its own `golang.org/x/net` while that one is linted.
#[test]
fn the_standard_library_is_a_module_like_the_others() {
    let root = tree(&[
        ("text/go.mod", "module text\n\ngo 1.22\n"),
        ("text/m.go", "package text\n\nimport _ \"text/mine\"\n"),
        ("text/mine/a.go", P),
        ("net/go.mod", "module golang.org/x/net\n\ngo 1.22\n"),
        ("net/m.go", "package net\n\nimport _ \"net/http\"\n"),
        ("net/http/httpguts/a.go", "package httpguts\n"),
    ]);
    assert_eq!(found(&root, "text", "text/mine"), Ok("text/mine text main".to_string()));
    fs::create_dir_all(root.join("text/template")).unwrap();
    fs::write(root.join("text/template/a.go"), "package template\n").unwrap();
    fs::write(root.join("text/mine/a.go"), "package p\n\nimport _ \"text/template\"\n").unwrap();
    assert_eq!(found(&root, "text", "text/mine"), Err(BailReason::UnresolvedImport));

    let resp = list(&root, "net", false).unwrap();
    let http = resp.packages.iter().find(|p| p.id == "net/http").unwrap();
    let guts = http.imports.iter().find(|(path, _)| path == "golang.org/x/net/http/httpguts").unwrap();
    assert_eq!(guts.1, "vendor/golang.org/x/net/http/httpguts");
    let _ = fs::remove_dir_all(&root);
}

/// What was read of `ex.com/d` v1.0.0 is not what is in the fork a `replace`
/// puts in its place at the same version, nor in a `vendor/` that names it.
#[test]
fn a_replacement_and_a_vendored_copy_are_read_for_themselves() {
    let d = "require ex.com/d v1.0.0";
    let copies = [
        ("cache/ex.com/d@v1.0.0/a.go", P),
        ("cache/ex.com/f@v1.0.0/a.go", P),
        ("cache/ex.com/f@v1.0.0/b.go", P),
    ];
    let root = module(d, "ex.com/d", &copies);
    let files = || {
        let resp = list(&root, "main", false).unwrap();
        resp.packages.iter().find(|p| p.id == "ex.com/d").unwrap().go_files.len()
    };
    assert_eq!(files(), 1);
    let go_mod = root.join("main/go.mod");
    let with_replace = format!("{}\nreplace ex.com/d => ex.com/f v1.0.0\n", fs::read_to_string(&go_mod).unwrap());
    fs::write(&go_mod, with_replace).unwrap();
    assert_eq!(files(), 2, "the fork");

    let vendor = root.join("main/vendor");
    fs::create_dir_all(vendor.join("ex.com/d")).unwrap();
    fs::write(vendor.join("modules.txt"), "# ex.com/d v1.0.0 => ex.com/f v1.0.0\n## explicit\nex.com/d\n# ex.com/d => ex.com/f v1.0.0\n").unwrap();
    for (n, name) in ["a.go", "b.go", "c.go"].iter().enumerate() {
        fs::write(vendor.join("ex.com/d").join(name), P).unwrap();
        assert_eq!(files(), n + 1, "vendored, edited");
    }
    let _ = fs::remove_dir_all(&root);
}

/// A package nobody imports is looked for like any other.
#[test]
fn a_matched_package_in_two_modules_is_ambiguous() {
    let main = [("main/api/a.go", P)];
    let root = module("require ex.com/x/api v1.0.0", "fmt", &main);
    for tests in [false, true] {
        assert_eq!(list(&root, "main", tests).err(), Some(BailReason::UnresolvedImport), "tests={tests}");
    }
    let _ = fs::remove_dir_all(&root);
    let root = module("", "fmt", &main);
    assert!(list(&root, "main", true).is_ok(), "in one");
    let _ = fs::remove_dir_all(&root);
}

/// What only `go list` answers or words.
#[test]
fn what_is_left_to_go_list() {
    for path in ["ex.com/x/api/", "ex.com/x//api", "ex.com/x/\u{e9}", "ex.com/x/api.", "ex.com/x/a b"] {
        let dir = format!("main/{}/a.go", path.strip_prefix("ex.com/x/").unwrap().trim_matches('/'));
        // Windows drops a trailing dot, and so has no such directory.
        let root = module("", path, &[(&dir, P)]);
        assert_eq!(found(&root, "main", path), Err(BailReason::UnresolvedImport), "{path}");
        let _ = fs::remove_dir_all(&root);
    }

    // Before go1.23 a directory of `vendor/` need not be in `modules.txt`.
    for (go, want) in [("1.22", Err(BailReason::Vendor)), ("1.23", Ok("main/api ex.com/x main".to_string()))] {
        let root = module(
            "",
            "ex.com/x/api",
            &[
                ("main/api/a.go", P),
                ("main/vendor/modules.txt", "# ex.com/y v1.0.0\n## explicit\nex.com/y\n"),
                ("main/vendor/ex.com/y/a.go", P),
                ("main/vendor/ex.com/x/api/a.go", P),
            ],
        );
        fs::write(root.join("main/go.mod"), format!("module ex.com/x\n\ngo {go}\n\nrequire ex.com/y v1.0.0\n")).unwrap();
        assert_eq!(found(&root, "main", "ex.com/x/api"), want, "go {go}");
        let _ = fs::remove_dir_all(&root);
    }

    let go_mod = |m: &str, dir: &str| {
        format!("module ex.com/{m}\n\ngo 1.22\n\nrequire ex.com/d v1.0.0\nreplace ex.com/d => ../{dir}\n")
    };
    for (what, work, b, modules_txt, want) in [
        ("the same replace twice", "", "d1", "", Ok("d1 ex.com/d")),
        ("two replaces", "", "d2", "", Err(BailReason::GoWork)),
        ("go.work settles it", "replace ex.com/d => ./d2\n", "d2", "", Ok("d2 ex.com/d")),
        ("go work vendor", "", "d1", "## workspace\n# ex.com/d v1.0.0 => ./d1\nex.com/d\n", Err(BailReason::Vendor)),
        ("go mod vendor", "", "d1", "# ex.com/d v1.0.0 => ./d1\nex.com/d\n", Ok("d1 ex.com/d")),
    ] {
        let root = tree(&[
            ("go.work", &format!("go 1.22\n\nuse (\n\t./a\n\t./b\n)\n{work}")),
            ("a/go.mod", &go_mod("a", "d1")),
            ("a/a.go", "package a\n\nimport _ \"ex.com/d\"\n"),
            ("b/go.mod", &go_mod("b", b)),
            ("b/b.go", "package b\n"),
            ("d1/go.mod", D),
            ("d1/a.go", P),
            ("d2/go.mod", D),
            ("d2/a.go", P),
            ("vendor/modules.txt", modules_txt),
        ]);
        assert_eq!(found(&root, "a", "ex.com/d"), want.map(str::to_string), "{what}");
        let _ = fs::remove_dir_all(&root);
    }
}
