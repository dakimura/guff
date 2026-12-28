//! Which cgo packages a run needs cmd/cgo's output for.
//!
//! The listing names a cgo package's sources; the files the compiler sees
//! (`CompiledGoFiles`: `_cgo_gotypes.go`, `x.cgo1.go`) come from a second
//! `go list -compiled=true`. On a cold prometheus `./tsdb/...` that one
//! subprocess was a tenth of the wall time, for `runtime/cgo` and client_golang
//! (docs/PERF_TASKS_V9.md §V9-137).
//!
//! A dependency is only ever type-checked for its API, from a tree without
//! function bodies (`parse_dep_sources`). When nothing outside the bodies
//! mentions `C` or a name cgo generates for it (`_Ctype_int`), that tree is the same with or without cgo: the rewritten file
//! differs inside the bodies alone, and `_cgo_gotypes.go` declares names nothing
//! left in the tree refers to. Such a package keeps its own sources. The check
//! below reads the very tree the seed is built from, so what it does not see
//! the seed does not see either.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use guff::parser::{parse_file, SKIP_FUNC_BODIES, SKIP_OBJECT_RESOLUTION};
use guff::position::FileSet;
use guff::walk::{self, NodeRef};

use crate::config::Config;
use crate::package::Package;
use crate::typecheck::{in_local_module, package_module_key};

/// Drop from `want` (import paths) the packages of `packages` whose own sources
/// serve this run as well as cmd/cgo's output.
///
/// Left alone, because their bodies are type-checked too: the roots, every
/// package of a module the user can edit (the compile check of a dependency,
/// `with_dependency_compile_errors` in guff-lint), every package that counts as
/// a root's module (the packages contextcheck needs facts from,
/// `expand_fact_typecheck_ids` there), and every package when the caller did not
/// promise [`Config::deps_api_only`].
pub(crate) fn drop_unneeded(cfg: &Config, want: &mut Vec<String>, roots: &[String], packages: &[Arc<Package>]) {
    if !cfg.deps_api_only || want.is_empty() {
        return;
    }
    let root_paths: HashSet<&str> = roots.iter().map(|id| crate::dedup::import_path_of_id(id)).collect();
    let root_modules: HashSet<String> = packages
        .iter()
        .filter(|p| root_paths.contains(p.pkg_path.as_str()))
        .map(|p| package_module_key(p))
        .collect();
    want.retain(|path| {
        if root_paths.contains(path.as_str()) {
            return true;
        }
        let Some(pkg) = packages.iter().find(|p| p.id == *path) else {
            return true;
        };
        in_local_module(pkg)
            || root_modules.contains(&package_module_key(pkg))
            || pkg.cgo_files.is_empty()
            // `go_files` holds the cgo files as well.
            || !pkg.go_files.iter().all(|f| api_is_free_of_c(f, pkg.cgo_files.contains(f)))
    });
}

/// Whether nothing outside the function bodies of the file at `path` depends on
/// cgo. False for a file that cannot be read or parsed.
fn api_is_free_of_c(path: &Path, imports_c: bool) -> bool {
    let check = |src: &[u8]| {
        // A file that does not import "C" can only name what cgo declares.
        let may_depend = imports_c || memchr::memmem::find(src, GENERATED.as_bytes()).is_some();
        !may_depend || source_api_is_free_of_c(src)
    };
    // The listing usually holds the bytes; they are left for the seed.
    let checked = guff_build::source_stash::peek(path, check);
    checked.unwrap_or_else(|| std::fs::read(path).is_ok_and(|src| check(&src)))
}

/// What the names cgo declares in `_cgo_gotypes.go` for C ones start with
/// (`_Ctype_int`, `_Cfunc_f`). cmd/cgo refuses them in the files it rewrites
/// (`validateIdents`), but the package's other files can use them.
const GENERATED: &str = "_C";

fn source_api_is_free_of_c(src: &[u8]) -> bool {
    let fset = FileSet::new();
    let Ok(file) = parse_file(&fset, "cgo.go", src, SKIP_FUNC_BODIES | SKIP_OBJECT_RESOLUTION) else {
        return false;
    };
    let mut free = true;
    walk::inspect(NodeRef::File(&file), |n| {
        if let Some(NodeRef::Ident(id)) = n {
            // Any `C`, not just `C.x`: a package's own `C` costs a query.
            free &= id.name != "C" && !id.name.starts_with(GENERATED);
        }
        free
    });
    free
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::Module;
    use std::path::PathBuf;

    fn free(body: &str) -> bool {
        source_api_is_free_of_c(format!("package p\n\n/*\n#define N 1\n*/\nimport \"C\"\n\n{body}\n").as_bytes())
    }

    #[test]
    fn c_inside_function_bodies_does_not_count() {
        for body in [
            "",
            "func F() int { return int(C.f()) }",
            "func (t T) m() { var x C.int; _ = x }\n\ntype T struct{}",
            "var F = func() int { return int(C.f()) }",
            "var F = map[string]func(){\"a\": func() { C.f() }}",
            "// F calls C.f.\nfunc F()",
            "const S = \"C.f\"",
        ] {
            assert!(free(body), "{body}");
        }
    }

    #[test]
    fn c_anywhere_else_does() {
        for body in [
            "func F(n C.int)",
            "func F() *C.struct_x { return nil }",
            "func (t T) m(C.int) {}\n\ntype T struct{}",
            "type T struct{ p *C.x }",
            "type T struct{ f func(C.int) }",
            "type t = C.int",
            "type T [C.N]int",
            "type T interface{ M() C.int }",
            "type T[P interface{ ~[]C.int }] struct{}",
            "const N = C.N",
            "var V = C.f(1)",
            "var V = []any{C.int(1)}",
            "var F = func(C.int) {}",
            "var V = int(func() C.int { return 1 }())",
            // A package's own `C` is not told apart: it costs a query.
            "type C struct{}",
            "type T struct{ N _Ctype_int }",
        ] {
            assert!(!free(body), "{body}");
        }
    }

    #[test]
    fn what_does_not_parse_is_asked_about() {
        assert!(!free("func F( {"));
        assert!(!api_is_free_of_c(Path::new("/nonexistent/x.go"), true));
    }

    #[test]
    fn only_dependencies_outside_the_users_modules_are_dropped() {
        let dir = std::env::temp_dir().join(format!("guff-cgo-api-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let [body, api, plain, named] = ["body.go", "api.go", "plain.go", "named.go"].map(|f| dir.join(f));
        std::fs::write(&plain, "package p\n\nfunc G() { var _ _Ctype_int }\n").unwrap();
        std::fs::write(&named, "package p\n\ntype H struct{ N _Ctype_int }\n").unwrap();
        std::fs::write(&body, "package p\n\nimport \"C\"\n\nfunc F() { C.f() }\n").unwrap();
        std::fs::write(&api, "package p\n\nimport \"C\"\n\ntype T C.int\n").unwrap();
        let pkg = |id: &str, module: Option<Module>, files: &[&PathBuf]| {
            Arc::new(Package {
                id: id.into(),
                pkg_path: id.into(),
                has_cgo: true,
                go_files: files.iter().map(|f| (*f).clone()).collect(),
                cgo_files: files.iter().filter(|f| ***f == body || ***f == api).map(|f| (*f).clone()).collect(),
                module,
                ..Package::default()
            })
        };
        let cached = |path: &str| {
            Some(Module { path: path.into(), dir: format!("/gomodcache/{path}@v1.0.0").into(), ..Module::default() })
        };
        let packages = [
            pkg("runtime/cgo", None, &[&body]),
            pkg("dep/body", cached("dep"), &[&body]),
            pkg("dep/api", cached("dep"), &[&api]),
            pkg("dep/mixed", cached("dep"), &[&body, &api]),
            // A vendored root and a package of its module, whose directory go
            // list does not say; then the same in GOPATH mode, without modules.
            pkg("ven/root", Some(Module { path: "ven".into(), ..Module::default() }), &[&body]),
            pkg("ven/lib", Some(Module { path: "ven".into(), ..Module::default() }), &[&body]),
            pkg("example.com/me/r/cmd", None, &[&body]),
            pkg("example.com/me/r/lib", None, &[&body]),
            pkg("dep/plain", cached("dep"), &[&plain, &body]),
            pkg("dep/named", cached("dep"), &[&named, &body]),
            pkg("dep/unknown", cached("dep"), &[]),
            pkg("main/lib", Some(Module { main: true, ..Module::default() }), &[&body]),
            pkg("replaced", Some(Module { dir: "/src/replaced".into(), ..Module::default() }), &[&body]),
        ];
        let all: Vec<String> = packages.iter().map(|p| p.id.clone()).chain(["not/listed".into()]).collect();
        let roots = ["ven/root [ven/root.test]".to_string(), "example.com/me/r/cmd".to_string()];

        let mut want = all.clone();
        drop_unneeded(&Config { deps_api_only: true, ..Config::default() }, &mut want, &roots, &packages);
        let kept = [
            "dep/api",
            "dep/mixed",
            "ven/root",
            "ven/lib",
            "example.com/me/r/cmd",
            "example.com/me/r/lib",
            "dep/named",
            "dep/unknown",
            "main/lib",
            "replaced",
            "not/listed",
        ];
        assert_eq!(want, kept);

        // `load` checks the bodies of every package.
        let mut want = all.clone();
        drop_unneeded(&Config::default(), &mut want, &roots, &packages);
        assert_eq!(want, all);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
