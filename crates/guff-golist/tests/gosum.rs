//! `-mod=readonly`: the module cache is read whatever `vendor/` holds, and
//! `go.sum` has to have what is read. What `go list` does with each tree was
//! measured with go1.27.5; what it refuses, the lister leaves to it.

use std::fs;
use std::path::{Path, PathBuf};

use guff_golist::{list_packages, BailReason, ListConfig};

const SUM: &str = "ex.com/d v1.0.0 h1:zip=\nex.com/d v1.0.0/go.mod h1:+XzRKL5DdaYRXTiVQo5Rl8f+QPr0NB6TY5CRyQnVbD0=\n";
const MOD: &str = "module ex.com/a\n\ngo 1.22\n\nrequire ex.com/d v1.0.0\n";
const USES: &str = "package a\n\nimport _ \"ex.com/d/p\"\n";
const TXT: &str = "# ex.com/d v1.0.0\n## explicit\nex.com/d/p\n";

/// `ex.com/a`, whose package imports one of `ex.com/d` v1.0.0. That and
/// `ex.com/d/p` v1.0.0, a module without the package, are in the cache.
fn tree(files: &[(&str, &str)]) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("guff-golist-gosum-{}-{next}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let common = [
        ("m/go.mod", MOD),
        ("m/a.go", USES),
        ("cache/ex.com/d@v1.0.0/p/p.go", "package p\n"),
        ("cache/ex.com/d/p@v1.0.0/README", ""),
        ("cache/cache/download/ex.com/d/@v/v1.0.0.ziphash", "h1:zip=\n"),
        ("cache/cache/download/ex.com/d/@v/v1.0.0.mod", "module ex.com/d\n"),
        ("cache/cache/download/ex.com/d/p/@v/v1.0.0.ziphash", "h1:other="),
    ];
    for (path, body) in common.iter().chain(files) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }
    root
}

/// The directory `ex.com/d/p` was found in, or why there is no listing.
fn found(root: &Path, mod_flag: Option<&str>, tests: bool) -> Result<String, BailReason> {
    let cfg = ListConfig {
        dir: root.join("m"),
        tests,
        need_deps: true,
        gomodcache: Some(root.join("cache")),
        mod_flag: mod_flag.map(str::to_string),
        ..ListConfig::default()
    };
    let resp = list_packages(&cfg, &["./...".to_string()]).map_err(|b| b.reason)?;
    let dir = resp.packages.iter().find(|p| p.id == "ex.com/d/p").map(|p| p.dir.clone());
    let dir = dir.unwrap_or_else(|| root.join("nowhere"));
    Ok(dir.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"))
}

const CACHED: &str = "cache/ex.com/d@v1.0.0/p";

#[test]
fn a_module_is_not_used_without_its_sums() {
    const NESTED: &str = "module ex.com/a\n\ngo 1.22\n\nrequire (\n\tex.com/d v1.0.0\n\tex.com/d/p v1.0.0\n)\n";
    const REPLACED: &str = "module ex.com/a\n\ngo 1.22\n\nrequire ex.com/d v0.9.0\n\nreplace ex.com/d => ex.com/d v1.0.0\n";
    const LOCAL: &str = "module ex.com/a\n\ngo 1.22\n\nrequire ex.com/d v1.0.0\n\nreplace ex.com/d => ../d\n";
    let refused = || Err(BailReason::GoSum);
    let cached = || Ok(CACHED.to_string());
    let nowhere = || Ok("nowhere".to_string());
    let sum = |body: &'static str| ("m/go.sum", body);
    let rows: Vec<(&str, Vec<(&str, &str)>, Result<String, BailReason>)> = vec![
        ("both", vec![sum(SUM)], cached()),
        ("no file", vec![], refused()),
        ("go.mod only", vec![sum("ex.com/d v1.0.0/go.mod h1:+XzRKL5DdaYRXTiVQo5Rl8f+QPr0NB6TY5CRyQnVbD0=\n")], refused()),
        ("module only", vec![sum("ex.com/d v1.0.0 h1:zip=\n")], refused()),
        ("another version", vec![sum("ex.com/d v1.0.1 h1:zip=\nex.com/d v1.0.1/go.mod h1:+XzRKL5DdaYRXTiVQo5Rl8f+QPr0NB6TY5CRyQnVbD0=\n")], refused()),
        ("CRLF and blank lines", vec![sum("\r\nex.com/d v1.0.0 h1:zip=\r\n\nex.com/d v1.0.0/go.mod h1:+XzRKL5DdaYRXTiVQo5Rl8f+QPr0NB6TY5CRyQnVbD0=\r\n")], cached()),
        ("another algorithm", vec![sum("ex.com/d v1.0.0 h2:zip=\nex.com/d v1.0.0/go.mod h1:+XzRKL5DdaYRXTiVQo5Rl8f+QPr0NB6TY5CRyQnVbD0=\n")], refused()),
        (
            "another algorithm first",
            vec![sum("ex.com/d v1.0.0 h2:x=\nex.com/d v1.0.0 h1:zip=\nex.com/d v1.0.0/go.mod h1:+XzRKL5DdaYRXTiVQo5Rl8f+QPr0NB6TY5CRyQnVbD0=\n")],
            cached(),
        ),
        // `checksum mismatch`.
        ("another sum", vec![sum("ex.com/d v1.0.0 h1:x=\nex.com/d v1.0.0/go.mod h1:+XzRKL5DdaYRXTiVQo5Rl8f+QPr0NB6TY5CRyQnVbD0=\n")], refused()),
        ("another sum behind it", vec![sum("ex.com/d v1.0.0 h1:zip=\nex.com/d v1.0.0 h1:x=\nex.com/d v1.0.0/go.mod h1:+XzRKL5DdaYRXTiVQo5Rl8f+QPr0NB6TY5CRyQnVbD0=\n")], cached()),
        ("another sum in front", vec![sum("ex.com/d v1.0.0 h1:x=\nex.com/d v1.0.0 h1:zip=\nex.com/d v1.0.0/go.mod h1:+XzRKL5DdaYRXTiVQo5Rl8f+QPr0NB6TY5CRyQnVbD0=\n")], refused()),
        ("another sum of go.mod", vec![sum("ex.com/d v1.0.0 h1:zip=\nex.com/d v1.0.0/go.mod h1:x=\n")], refused()),
        // `malformed go.sum`, for as long as anything is asked of it.
        ("a conflict", vec![sum("<<<<<<< HEAD\nex.com/d v1.0.0 h1:zip=\nex.com/d v1.0.0/go.mod h1:+XzRKL5DdaYRXTiVQo5Rl8f+QPr0NB6TY5CRyQnVbD0=\n")], refused()),
        ("a conflict, nothing imported", vec![sum("<<<<<<< HEAD\n"), ("m/a.go", "package a\n")], nowhere()),
        ("no file, nothing imported", vec![("m/a.go", "package a\n")], nowhere()),
        // One that could have the package has to be looked into.
        ("nested, without", vec![("m/go.mod", NESTED), sum(SUM)], refused()),
        (
            "nested, with its zip alone",
            vec![("m/go.mod", NESTED), sum("ex.com/d v1.0.0 h1:zip=\nex.com/d v1.0.0/go.mod h1:+XzRKL5DdaYRXTiVQo5Rl8f+QPr0NB6TY5CRyQnVbD0=\nex.com/d/p v1.0.0 h1:other=\n")],
            cached(),
        ),
        ("replaced", vec![("m/go.mod", REPLACED), sum(SUM)], cached()),
        ("replaced, sums of the old", vec![("m/go.mod", REPLACED), sum("ex.com/d v0.9.0 h1:zip=\nex.com/d v0.9.0/go.mod h1:+XzRKL5DdaYRXTiVQo5Rl8f+QPr0NB6TY5CRyQnVbD0=\n")], refused()),
        ("a directory", vec![("m/go.mod", LOCAL), ("d/go.mod", "module ex.com/d\n"), ("d/p/p.go", "package p\n")], Ok("d/p".to_string())),
        // `mustHaveSums` is of single modules.
        ("a workspace", vec![("m/go.work", "go 1.22\n\nuse .\n")], cached()),
    ];
    for (what, files, want) in rows {
        let root = tree(&files);
        for flag in [None, Some("readonly")] {
            assert_eq!(found(&root, flag, false), want, "{what}, {flag:?}");
        }
        let _ = fs::remove_dir_all(&root);
    }

    // What a test imports counts when tests are listed.
    let root = tree(&[("m/a.go", "package a\n"), ("m/a_test.go", USES)]);
    assert_eq!(found(&root, None, false), nowhere());
    assert_eq!(found(&root, None, true), refused());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn readonly_does_not_look_at_vendor() {
    let vendored = || Ok("m/vendor/ex.com/d/p".to_string());
    let cached = || Ok(CACHED.to_string());
    let txt = |body: &'static str| ("m/vendor/modules.txt", body);
    let copy = ("m/vendor/ex.com/d/p/p.go", "package p\n");
    let sum = ("m/go.sum", SUM);
    let rows: Vec<(&str, Vec<(&str, &str)>, Result<String, BailReason>, Result<String, BailReason>)> = vec![
        ("in order", vec![txt(TXT), copy, sum], vendored(), cached()),
        // With `vendor/` in use nobody asks for go.sum.
        ("no go.sum", vec![txt(TXT), copy], vendored(), Err(BailReason::GoSum)),
        ("inconsistent", vec![txt("# ex.com/d v1.0.1\n## explicit\nex.com/d/p\n"), copy, sum], Err(BailReason::Vendor), cached()),
        ("no modules.txt", vec![copy, sum], Err(BailReason::Vendor), cached()),
        ("a workspace's", vec![txt("## workspace\n# ex.com/d v1.0.0\n## explicit\nex.com/d/p\n"), copy, sum], Err(BailReason::Vendor), cached()),
        ("in a workspace", vec![txt("## workspace\n# ex.com/d v1.0.0\n## explicit\nex.com/d/p\n"), copy, ("m/go.work", "go 1.22\n\nuse .\n")], vendored(), Err(BailReason::UnsupportedBuildFlags)),
    ];
    for (what, files, by_default, readonly) in rows {
        let root = tree(&files);
        assert_eq!(found(&root, None, false), by_default, "{what}");
        assert_eq!(found(&root, Some("readonly"), false), readonly, "{what}, readonly");
        assert!(found(&root, Some("mod"), false).is_err(), "{what}, mod");
        let _ = fs::remove_dir_all(&root);
    }

    let root = tree(&[sum]);
    assert_eq!(found(&root, Some("vendor"), false), Err(BailReason::UnsupportedBuildFlags));
    let _ = fs::remove_dir_all(&root);
}
