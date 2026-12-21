//! The native lister's warm disk cache must not serve a graph that an edit to
//! an existing file has made wrong.
//!
//! Its key is the module files plus the *names* of the `.go` files under the
//! patterns, so adding or removing a file re-lists. Editing one did not: a
//! file that gained `import "errors"` came back from the cache without the
//! import, and with `errors` missing from the graph altogether, so the type
//! checker reported `undefined: errors` on a package that compiles. Before
//! type errors were reported (issue #332) that only made the package silently
//! ill-typed; afterwards it fails the run. What the lister reads from a file —
//! build constraints, package clause, imports, `//go:debug`, `//go:embed` — is
//! now part of what a cached graph is checked against.
//!
//! One test, run serially: the cache location comes from `GUFF_CACHE`, which
//! is process-wide.

use std::fs;
use std::path::Path;

use guff_packages::{go_available, load, Config, LoadMode};

fn write(root: &Path, rel: &str, body: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, body).unwrap();
}

fn imports_of(root: &Path, id: &str) -> Vec<String> {
    let cfg = Config {
        mode: LoadMode::LOAD_IMPORTS,
        dir: root.to_path_buf(),
        ..Config::default()
    };
    let pkgs = load(&cfg, &["./...".to_string()]).expect("load packages");
    let pkg = pkgs
        .iter()
        .find(|p| p.id == id)
        .unwrap_or_else(|| panic!("no package {id} in {:?}", pkgs.iter().map(|p| &p.id).collect::<Vec<_>>()));
    let mut imports: Vec<String> = pkg.imports.keys().cloned().collect();
    imports.sort();
    imports
}

#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-packages -- --ignored"]
fn edits_to_listed_files_invalidate_the_cached_graph() {
    if !go_available() {
        eprintln!("skipping: go not found on PATH");
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().join("m");
    std::env::set_var("GUFF_CACHE", tmp.path().join("cache"));
    std::env::remove_var("GUFF_NATIVE_LIST");

    write(&root, "go.mod", "module example.com/m\n\ngo 1.24\n");
    write(&root, "dep/dep.go", "package dep\n\nfunc Do() {}\n");
    write(&root, "user/user.go", "package user\n\nimport \"example.com/m/dep\"\n\nfunc Use() { dep.Do() }\n");

    assert_eq!(imports_of(&root, "example.com/m/dep"), Vec::<String>::new(), "cold");
    // Served from the cache: nothing changed.
    assert_eq!(imports_of(&root, "example.com/m/dep"), Vec::<String>::new(), "warm");

    // A new import of a package the graph does not hold yet.
    write(
        &root,
        "dep/dep.go",
        "package dep\n\nimport \"errors\"\n\nfunc Do() error { return errors.New(\"boom\") }\n",
    );
    assert_eq!(imports_of(&root, "example.com/m/dep"), ["errors"], "after adding an import");

    // A body edit keeps the imports; the answer must not change either way.
    write(
        &root,
        "dep/dep.go",
        "package dep\n\nimport \"errors\"\n\nfunc Do() error { return errors.New(\"boom, again\") }\n",
    );
    assert_eq!(imports_of(&root, "example.com/m/dep"), ["errors"], "after a body edit");

    // Swapping one import for another of the same length.
    write(
        &root,
        "dep/dep.go",
        "package dep\n\nimport \"io/fs\"\n\nfunc Do() error { return fs.ErrClosed }\n",
    );
    assert_eq!(imports_of(&root, "example.com/m/dep"), ["io/fs"], "after swapping an import");

    // A build constraint that drops the only file importing `io/fs`.
    write(&root, "dep/dep.go", "package dep\n\nfunc Do() error { return nil }\n");
    write(
        &root,
        "dep/extra.go",
        "package dep\n\nimport \"strings\"\n\nvar _ = strings.ToUpper\n",
    );
    assert_eq!(imports_of(&root, "example.com/m/dep"), ["strings"], "after adding a file");
    write(
        &root,
        "dep/extra.go",
        "//go:build never\n\npackage dep\n\nimport \"strings\"\n\nvar _ = strings.ToUpper\n",
    );
    assert_eq!(imports_of(&root, "example.com/m/dep"), Vec::<String>::new(), "after a build constraint");
}
