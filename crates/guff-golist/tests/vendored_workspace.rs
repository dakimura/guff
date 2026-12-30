//! `go work vendor`, and whether `vendor/modules.txt` agrees with the `go.mod`
//! files (`checkVendorConsistency`). What `go list` does with each tree was
//! measured with go1.27.5; what it refuses, the lister leaves to it.

use std::fs;
use std::path::{Path, PathBuf};

use guff_golist::{list_packages, BailReason, ListConfig, ListResponse};

const WORK: &str = "go 1.25\n\nuse (\n\t.\n\t./b\n)\n";
const A: &str = "module ex.com/a\n\ngo 1.22\n\nrequire ex.com/d v1.0.0\n";
const B: &str = "module ex.com/b\n\ngo 1.22\n\nrequire ex.com/e v1.0.0\n\nreplace ex.com/e => ../e\n";
const MODULES: &str = "## workspace\n# ex.com/d v1.0.0\n## explicit; go 1.20\nex.com/d\n# ex.com/e v1.0.0 => ./e\n## explicit; go 1.21\nex.com/e\n# ex.com/i v1.3.0\n## go 1.16\nex.com/i/sub\n# ex.com/e => ./e\n";

const TXT: &str = "vendor/modules.txt";

type Edit = (&'static str, &'static str, &'static str);

/// Two modules, `ex.com/a` next to `go.work` and `ex.com/b` below it, with each
/// edit (a file, what to replace in it, by what) made.
fn tree(edits: &[Edit]) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("guff-golist-workvendor-{}-{next}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for (path, body) in [
        ("go.work", WORK),
        ("go.mod", A),
        ("a.go", "package a\n\nimport _ \"ex.com/d\"\n"),
        ("b/go.mod", B),
        ("b/b.go", "package b\n\nimport (\n\t_ \"ex.com/a\"\n\t_ \"ex.com/e\"\n)\n"),
        ("e/go.mod", "module ex.com/e\n\ngo 1.21\n\nrequire ex.com/i v1.3.0\n"),
        ("e/e.go", "package e\n"),
        (TXT, MODULES),
        ("vendor/ex.com/d/d.go", "package d\n"),
        ("vendor/ex.com/e/e.go", "package e\n\nimport _ \"ex.com/i/sub\"\n"),
        ("vendor/ex.com/i/sub/i.go", "package sub\n"),
    ] {
        write(&root, path, body);
    }
    for (path, from, to) in edits {
        let old = fs::read_to_string(root.join(path)).unwrap_or_default();
        assert!(old.contains(from), "{path}: no {from:?}");
        write(&root, path, &old.replacen(from, to, 1));
    }
    root
}

fn write(root: &Path, path: &str, body: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

fn list(root: &Path, dir: &str, mod_flag: Option<&str>, pattern: &str) -> Result<ListResponse, BailReason> {
    let cfg = ListConfig {
        dir: root.join(dir),
        need_deps: true,
        // Nothing is downloaded, and nothing need be.
        gomodcache: Some(root.join("no-cache")),
        mod_flag: mod_flag.map(str::to_string),
        ..ListConfig::default()
    };
    list_packages(&cfg, &[pattern.to_string()]).map_err(|b| b.reason)
}

#[test]
fn every_module_of_the_workspace_is_listed_from_its_vendor_directory() {
    let root = tree(&[]);
    let lines = |resp: ListResponse| -> Vec<String> {
        let mut lines: Vec<String> = resp
            .packages
            .iter()
            .filter(|p| !p.standard)
            .map(|p| {
                let m = p.module.as_ref().unwrap();
                let dir = p.dir.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
                format!("{} [{dir}] {} {} {} {}", p.id, m.path, m.version, m.go_version, m.main)
            })
            .collect();
        lines.sort();
        lines
    };
    let own = ["ex.com/a [] ex.com/a  1.22 true", "ex.com/d [vendor/ex.com/d] ex.com/d v1.0.0 1.20 false"];
    for mode in [None, Some("vendor")] {
        assert_eq!(lines(list(&root, "", mode, "./...").unwrap()), own, "{mode:?}");
    }
    let from_b = lines(list(&root, "b", None, "./...").unwrap());
    assert_eq!(
        from_b,
        [
            own[0],
            "ex.com/b [b] ex.com/b  1.22 true",
            own[1],
            "ex.com/e [vendor/ex.com/e] ex.com/e v1.0.0 1.21 false",
            "ex.com/i/sub [vendor/ex.com/i/sub] ex.com/i v1.3.0 1.16 false",
        ]
    );
    // It has the path `ex.com/d`, and that of the module cache there is not.
    for (mode, pattern, want) in [
        (None, "./vendor/ex.com/d", BailReason::UnsupportedPattern),
        (None, "./vendor/...", BailReason::UnsupportedPattern),
        (Some("readonly"), "./...", BailReason::UnsupportedBuildFlags),
        (Some("mod"), "./...", BailReason::UnsupportedBuildFlags),
    ] {
        assert_eq!(list(&root, "", mode, pattern).err(), Some(want), "{mode:?} {pattern}");
    }
    let _ = fs::remove_dir_all(&root);
}

/// `None`: listed.
#[test]
fn modules_txt_has_to_agree_with_the_workspace() {
    let vendor = Some(BailReason::Vendor);
    let unresolved = Some(BailReason::UnresolvedImport);
    let rows: &[(&str, &[Edit], Option<BailReason>)] = &[
        ("another version required", &[("b/go.mod", "e v1.0.0", "e v1.0.1")], vendor.clone()),
        ("not marked explicit", &[(TXT, "## explicit; go 1.20", "## go 1.20")], vendor.clone()),
        ("explicit on a line of its own", &[(TXT, "## explicit; go 1.20", "## explicit\n## go 1.20")], None),
        ("explicit and not required", &[(TXT, "## go 1.16", "## explicit; go 1.16")], vendor.clone()),
        ("required and gone", &[(TXT, "# ex.com/d v1.0.0\n## explicit; go 1.20\nex.com/d\n", "")], vendor.clone()),
        ("replaced elsewhere", &[("b/go.mod", "=> ../e", "=> ../x")], vendor.clone()),
        ("the same directory, spelled at length", &[("b/go.mod", "=> ../e", "=> ../b/../e")], None),
        ("no longer replaced", &[("b/go.mod", "replace ex.com/e => ../e\n", "")], vendor.clone()),
        ("a replace not marked", &[("go.mod", "\nrequire", "\nreplace ex.com/z => ./z\n\nrequire")], vendor.clone()),
        ("marked by version alone", &[(TXT, "\n# ex.com/e => ./e\n", "\n")], vendor.clone()),
        ("go.work replaces it by the same", &[("go.work", ")\n", ")\n\nreplace ex.com/e => ./e\n")], None),
        ("go.work replaces it by another", &[("go.work", ")\n", ")\n\nreplace ex.com/e => ./x\n")], vendor.clone()),
        ("for a newer go", &[(TXT, "go 1.16", "go 1.999")], vendor.clone()),
        // The files, not only what they say of `vendor/`.
        ("go.work older than a module", &[("go.mod", "go 1.22", "go 1.26")], Some(BailReason::GoWork)),
        // One that is not in use.
        ("go mod vendor", &[(TXT, "## workspace\n", "")], Some(BailReason::ModuleNotInCache)),
        ("go.work without a version", &[("go.work", "go 1.25\n", "")], vendor.clone()),
        // What is imported.
        ("not in modules.txt", &[(TXT, "ex.com/i/sub\n", "")], unresolved.clone()),
        (
            "in a main module as well",
            &[(TXT, "ex.com/d\n", "ex.com/d\nex.com/a/p\n"), ("vendor/ex.com/a/p/p.go", "", "package p\n"), ("p/p.go", "", "package p\n"), ("b/b.go", "ex.com/a", "ex.com/a/p")],
            unresolved.clone(),
        ),
    ];
    for (what, edits, want) in rows {
        let root = tree(edits);
        assert_eq!(list(&root, "b", None, "./...").err(), *want, "{what}");
        let _ = fs::remove_dir_all(&root);
    }
    // Without the go.work.
    let root = tree(&[]);
    fs::remove_file(root.join("go.work")).unwrap();
    assert_eq!(list(&root, "", None, "./...").err(), Some(BailReason::Vendor));
    let _ = fs::remove_dir_all(&root);
}

/// The one module of a tree without a `go.work`.
#[test]
fn modules_txt_has_to_agree_with_the_go_mod() {
    let vendor = Some(BailReason::Vendor);
    let rows: &[(&str, &[Edit], Option<BailReason>)] = &[
        ("consistent", &[], None),
        ("another version required", &[("go.mod", "v1.0.0", "v1.1.0")], vendor.clone()),
        ("another version vendored", &[(TXT, "d v1.0.0", "d v1.1.0")], vendor.clone()),
        ("replaced since", &[("go.mod", "\nrequire", "\nreplace ex.com/d => ./e\n\nrequire")], vendor.clone()),
        ("a directory is as written", &[("go.mod", "\nrequire", "\nreplace ex.com/d => ./x/../e\n\nrequire"), (TXT, "d v1.0.0", "d v1.0.0 => ./e"), (TXT, "ex.com/d\n", "ex.com/d\n# ex.com/d => ./e\n")], vendor.clone()),
        // From go1.17 on, all of them are in the go.mod.
        ("one the go.mod leaves out", &[(TXT, "ex.com/d\n", "ex.com/d\n# ex.com/i v1.3.0\n## go 1.16\nex.com/i/sub\n")], vendor.clone()),
        ("for a newer go", &[(TXT, "go 1.20", "go 1.999")], vendor.clone()),
        ("two lines for it", &[(TXT, "## explicit; go 1.20\nex.com/d\n", "## go 1.20\nex.com/d\n# ex.com/d v1.0.0\n## explicit\n")], None),
    ];
    for (what, edits, want) in rows {
        let root = tree(&[]);
        fs::remove_file(root.join("go.work")).unwrap();
        write(&root, TXT, "# ex.com/d v1.0.0\n## explicit; go 1.20\nex.com/d\n");
        for (path, from, to) in *edits {
            let old = fs::read_to_string(root.join(path)).unwrap();
            assert!(old.contains(from), "{path}: no {from:?}");
            write(&root, path, &old.replacen(from, to, 1));
        }
        assert_eq!(list(&root, "", None, "./...").err(), *want, "{what}");
        let _ = fs::remove_dir_all(&root);
    }
}
