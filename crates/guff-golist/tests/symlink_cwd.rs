//! Directories reached through a symlink keep the path they were reached by.
//!
//! `go list` never resolves links: the module root, `./x` patterns, go.work
//! `use` and local `replace` directories are all lexical joins of the logical
//! working directory (`guff_build::wd`). Every expectation below was read off
//! `go list -f '{{.ImportPath}} {{.Dir}} {{.EmbedFiles}} {{.Module.Dir}}'`
//! (go1.27.1) on the same tree. Before this, the native lister canonicalized
//! every directory, and a run from a linked checkout printed each issue as
//! `../../../../private/var/.../x.go` — the physical path, relativized
//! against the (logical) config directory.
//!
//! Unix only: the tree is built with `std::os::unix::fs::symlink`.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use guff_golist::{list_packages, BailReason, ListConfig, ListResponse};

fn write(path: &Path, body: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
}

/// The tree, with every link pointing at a directory under `phys/`:
///
/// ```text
/// link            -> phys/real        module example.com/m (embeds assets/a.txt), sub/
/// mod/            module example.com/mod
/// mod/pkgs        -> phys/pkgs        a package whose directory is outside the module
/// ws/go.work      use ./a ./b
/// ws/a            module example.com/a, replace example.com/dep => ../dep
/// ws/b            -> phys/b           module example.com/b
/// ws/dep          -> phys/dep         module example.com/dep
/// ```
fn tree(tag: &str) -> PathBuf {
    let tmp = std::env::temp_dir().join(format!(
        "guff-golist-symlink-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let phys = tmp.join("phys");
    write(&phys.join("real/go.mod"), "module example.com/m\n\ngo 1.24\n");
    write(
        &phys.join("real/main.go"),
        "package main\n\nimport _ \"embed\"\n\n//go:embed assets/a.txt\nvar a string\n\nfunc main() {}\n",
    );
    write(&phys.join("real/assets/a.txt"), "hi\n");
    write(&phys.join("real/sub/s.go"), "package sub\n");
    symlink(phys.join("real"), tmp.join("link")).unwrap();

    write(&tmp.join("mod/go.mod"), "module example.com/mod\n\ngo 1.24\n");
    write(&phys.join("pkgs/p.go"), "package pkgs\n");
    symlink(phys.join("pkgs"), tmp.join("mod/pkgs")).unwrap();

    write(&tmp.join("ws/go.work"), "go 1.24\n\nuse (\n\t./a\n\t./b\n)\n");
    write(
        &tmp.join("ws/a/go.mod"),
        "module example.com/a\n\ngo 1.24\n\nrequire example.com/dep v0.0.0\n\nreplace example.com/dep => ../dep\n",
    );
    write(
        &tmp.join("ws/a/a.go"),
        "package a\n\nimport \"example.com/dep\"\n\nvar _ = dep.X\n",
    );
    write(&phys.join("b/go.mod"), "module example.com/b\n\ngo 1.24\n");
    write(&phys.join("b/b.go"), "package b\n");
    symlink(phys.join("b"), tmp.join("ws/b")).unwrap();
    write(&phys.join("dep/go.mod"), "module example.com/dep\n\ngo 1.24\n");
    write(&phys.join("dep/d.go"), "package dep\n\nconst X = 1\n");
    symlink(phys.join("dep"), tmp.join("ws/dep")).unwrap();
    tmp
}

fn list(dir: PathBuf, patterns: &[&str], need_deps: bool) -> ListResponse {
    let cfg = ListConfig {
        dir,
        need_deps,
        // Resolves the `//go:embed` patterns too.
        upstream_export_data: true,
        ..ListConfig::default()
    };
    let pats: Vec<String> = patterns.iter().map(|s| s.to_string()).collect();
    list_packages(&cfg, &pats).unwrap_or_else(|b| panic!("list {patterns:?}: {}", b.detail))
}

/// `(import path, Dir, Module.Dir)` of every non-std package, sorted.
fn dirs(resp: &ListResponse) -> Vec<(String, PathBuf, PathBuf)> {
    let mut out: Vec<_> = resp
        .packages
        .iter()
        .filter(|p| !p.standard)
        .map(|p| {
            (
                p.pkg_path.clone(),
                p.dir.clone(),
                p.module.as_ref().map(|m| m.dir.clone()).unwrap_or_default(),
            )
        })
        .collect();
    out.sort();
    out
}

fn row(path: &str, dir: PathBuf, module_dir: PathBuf) -> (String, PathBuf, PathBuf) {
    (path.to_string(), dir, module_dir)
}

#[test]
fn a_linked_module_root_keeps_the_link() {
    let t = tree("root");
    let link = t.join("link");
    let want = vec![
        row("example.com/m", link.clone(), link.clone()),
        row("example.com/m/sub", link.join("sub"), link.clone()),
    ];
    // From the root, and from a subdirectory naming the root as `..`.
    assert_eq!(dirs(&list(link.clone(), &["./..."], false)), want);
    assert_eq!(dirs(&list(link.join("sub"), &[".", ".."], false)), want);
    assert_eq!(dirs(&list(link.join("sub"), &["./../..."], false)), want);

    let resp = list(link.clone(), &["."], false);
    let main = resp.packages.iter().find(|p| p.pkg_path == "example.com/m").unwrap();
    assert_eq!(main.go_files, vec![link.join("main.go")]);
    assert_eq!(main.embed_files, vec!["assets/a.txt".to_string()]);
    let _ = fs::remove_dir_all(&t);
}

#[test]
fn a_package_linked_from_outside_the_module_keeps_the_link() {
    let t = tree("outside");
    let m = t.join("mod");
    assert_eq!(
        dirs(&list(m.join("pkgs"), &["."], false)),
        vec![row("example.com/mod/pkgs", m.join("pkgs"), m.clone())]
    );
    let _ = fs::remove_dir_all(&t);
}

#[test]
fn dot_dot_dot_does_not_follow_a_linked_directory() {
    // `go: warning: "./..." matched no packages`: `modload.matchPackages`
    // walks with `fsys.WalkDir`, which does not descend into `mod/pkgs`.
    let t = tree("walk");
    let cfg = ListConfig {
        dir: t.join("mod"),
        need_deps: false,
        ..ListConfig::default()
    };
    match list_packages(&cfg, &["./...".to_string()]) {
        Ok(r) => panic!("native lister matched {:?}", dirs(&r)),
        Err(b) => {
            assert_eq!(b.reason, BailReason::UnsupportedPattern, "{}", b.detail);
            assert_eq!(b.detail, "no packages matched patterns");
        }
    }
    let _ = fs::remove_dir_all(&t);
}

#[test]
fn go_work_use_and_replace_keep_the_link() {
    let t = tree("work");
    let ws = t.join("ws");
    assert_eq!(
        dirs(&list(ws.join("a"), &["."], true)),
        vec![
            row("example.com/a", ws.join("a"), ws.join("a")),
            row("example.com/dep", ws.join("dep"), ws.join("dep")),
        ]
    );
    assert_eq!(
        dirs(&list(ws.join("b"), &["."], false)),
        vec![row("example.com/b", ws.join("b"), ws.join("b"))]
    );
    let _ = fs::remove_dir_all(&t);
}
