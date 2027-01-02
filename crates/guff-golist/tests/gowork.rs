//! go.work multi-module workspace support.

use std::fs;
use std::path::PathBuf;

use guff_golist::{list_packages, ListConfig};

fn write(path: &PathBuf, body: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
}

#[test]
fn lists_across_gowork_modules() {
    let tmp = std::env::temp_dir().join(format!(
        "guff-golist-work-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let app = tmp.join("app");
    let lib = tmp.join("lib");
    write(
        &tmp.join("go.work"),
        "go 1.22\n\nuse (\n\t./app\n\t./lib\n)\n",
    );
    write(
        &app.join("go.mod"),
        "module example.com/app\n\ngo 1.22\n\nrequire example.com/lib v0.0.0\n",
    );
    write(
        &app.join("main.go"),
        "package main\n\nimport \"example.com/lib\"\n\nfunc main() { _ = lib.V }\n",
    );
    write(&lib.join("go.mod"), "module example.com/lib\n\ngo 1.22\n");
    write(&lib.join("lib.go"), "package lib\n\nconst V = 1\n");
    // Used or not, the version required is one of the module graph.
    write(
        &tmp.join("empty-cache/cache/download/example.com/lib/@v/v0.0.0.mod"),
        "module example.com/lib\n",
    );

    let cfg = ListConfig {
        dir: app.clone(),
        need_deps: true,
        gomodcache: Some(tmp.join("empty-cache")),
        ..ListConfig::default()
    };
    let resp = list_packages(&cfg, &[".".to_string()]).expect("list under go.work");
    assert!(
        resp.packages.iter().any(|p| p.id == "example.com/lib"),
        "expected workspace module example.com/lib; pkgs={:?}",
        resp.packages.iter().map(|p| &p.id).collect::<Vec<_>>()
    );
    assert!(resp.packages.iter().any(|p| p.id == "example.com/app"));

    let _ = fs::remove_dir_all(&tmp);
}

/// One build list for the whole workspace: every module's importer gets the
/// highest version required, the longest module path that has the package,
/// and the `replace` of the module that declares it.
#[test]
fn gowork_modules_share_one_resolution_per_import_path() {
    let tmp = std::env::temp_dir().join(format!("guff-golist-work-shared-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let cache = tmp.join("cache");
    write(&tmp.join("go.work"), "go 1.22\n\nuse (\n\t./app\n\t./lib\n)\n");
    let imports = "import (\n\t_ \"example.com/dep\"\n\t_ \"example.com/dep/sub\"\n\t_ \"example.com/local\"\n)\n";
    write(
        &tmp.join("app/go.mod"),
        "module example.com/app\n\ngo 1.22\n\nrequire (\n\texample.com/dep v1.2.0\n\texample.com/dep/sub v0.3.0\n\texample.com/lib v0.0.0\n\texample.com/local v0.0.0\n)\n\nreplace example.com/local => ../local\n",
    );
    write(&tmp.join("app/app.go"), &format!("package app\n\nimport _ \"example.com/lib\"\n{imports}"));
    write(
        &tmp.join("lib/go.mod"),
        "module example.com/lib\n\ngo 1.22\n\nrequire (\n\texample.com/dep v1.10.0\n\texample.com/dep/sub v0.1.0\n\texample.com/local v0.0.0\n)\n\nreplace example.com/local => ../local\n",
    );
    write(&tmp.join("lib/lib.go"), &format!("package lib\n\n{imports}"));
    write(&cache.join("cache/download/example.com/lib/@v/v0.0.0.mod"), "module example.com/lib\n");
    write(&tmp.join("local/go.mod"), "module example.com/local\n\ngo 1.22\n");
    write(&tmp.join("local/local.go"), "package local\n");
    for (dir, module, name) in [
        ("example.com/dep@v1.2.0", "example.com/dep", "dep"),
        ("example.com/dep@v1.10.0", "example.com/dep", "dep"),
        ("example.com/dep/sub@v0.1.0", "example.com/dep/sub", "sub"),
        ("example.com/dep/sub@v0.3.0", "example.com/dep/sub", "sub"),
    ] {
        let go_mod = format!("module {module}\n\ngo 1.22\n");
        let (path, version) = dir.split_once('@').unwrap();
        write(&cache.join("cache/download").join(path).join(format!("@v/{version}.mod")), &go_mod);
        write(&cache.join("cache/download").join(path).join(format!("@v/{version}.ziphash")), "h1:zip=");
        write(&cache.join(dir).join("go.mod"), &go_mod);
        write(&cache.join(dir).join("x.go"), &format!("package {name}\n"));
    }

    let cfg = ListConfig {
        dir: tmp.join("app"),
        need_deps: true,
        gomodcache: Some(cache.clone()),
        ..ListConfig::default()
    };
    let resp = list_packages(&cfg, &[".".to_string()]).expect("list under go.work");
    let pkg = |id: &str| resp.packages.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("no {id}"));
    assert_eq!(pkg("example.com/dep").dir, cache.join("example.com/dep@v1.10.0"));
    assert_eq!(pkg("example.com/dep/sub").dir, cache.join("example.com/dep/sub@v0.3.0"));
    assert_eq!(pkg("example.com/local").dir, tmp.join("local"));
    for importer in ["example.com/app", "example.com/lib"] {
        for path in ["example.com/dep", "example.com/dep/sub", "example.com/local"] {
            assert!(pkg(importer).imports.iter().any(|(p, id)| p == path && id == path), "{importer} {path}");
        }
    }

    let _ = fs::remove_dir_all(&tmp);
}

/// `makeMainModules`: `go list` exits 1 with `module … appears multiple times
/// in workspace` and `workspace module … is replaced at all versions`, and so
/// does golangci-lint 2.16.0 with 3.
#[test]
fn a_module_path_is_that_of_one_module() {
    let tmp = std::env::temp_dir().join(format!("guff-golist-work-twice-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    write(&tmp.join("app/go.mod"), "module example.com/app\n\ngo 1.22\n");
    write(&tmp.join("app/a.go"), "package app\n");
    for lib in ["lib", "lib2"] {
        write(&tmp.join(lib).join("go.mod"), "module example.com/lib\n\ngo 1.22\n");
        write(&tmp.join(lib).join("a.go"), "package lib\n");
    }
    let listed = |go_work: &str| {
        write(&tmp.join("go.work"), &format!("go 1.22\n\n{go_work}"));
        let cfg = ListConfig { dir: tmp.join("app"), gomodcache: Some(tmp.join("cache")), ..ListConfig::default() };
        list_packages(&cfg, &[".".to_string()])
    };
    let two = "use (\n\t./app\n\t./lib\n)\n";
    assert!(listed(two).is_ok());
    assert!(listed("use (\n\t./app\n\t./lib\n\t./lib2\n)\n").is_err());
    assert!(listed(&format!("{two}\nreplace example.com/lib => ./lib2\n")).is_err());
    // Of one version it is no matter.
    assert!(listed(&format!("{two}\nreplace example.com/lib v1.0.0 => ./lib2\n")).is_ok());

    let _ = fs::remove_dir_all(&tmp);
}
