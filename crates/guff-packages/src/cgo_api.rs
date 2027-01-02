//! Which cgo packages a run needs cmd/cgo's output for.
//!
//! The listing names a cgo package's sources; the files the compiler sees
//! (`CompiledGoFiles`: `_cgo_gotypes.go`, `x.cgo1.go`) come from a second
//! `go list -compiled=true`. On a cold prometheus `./tsdb/...` that one
//! subprocess was a tenth of the wall time, for `runtime/cgo` and client_golang
//! (docs/PERF_TASKS_V9.md §V9-137, §V9-138).
//!
//! A dependency is only ever type-checked for its API, from a tree without
//! function bodies (`parse_dep_sources`), and its type errors are not reported.
//! Without cmd/cgo's output, a declaration there that mentions `C` or a name cgo
//! generates for it (`_Ctype_int`) has no type. That shows only if an importer
//! can get to the declaration: `net` on Linux has `type _C_int = C.int`, but
//! nothing it exports is made of one. So a package keeps its own sources when no
//! declaration reachable from an exported one mentions cgo's names. The check
//! below reads the very trees the seed is built from, so what it does not see
//! the seed does not see either.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use guff::ast::{Decl, Expr, FuncDecl, Spec, ValueSpec};
use guff::parser::{parse_file, SKIP_FUNC_BODIES, SKIP_OBJECT_RESOLUTION};
use guff::position::FileSet;
use guff::token::{is_exported, Token};
use guff::walk::{self, NodeRef};
use rayon::prelude::*;

use crate::config::Config;
use crate::golist::{golist_cache_enabled, guff_cache_dir};
use crate::immutable::{released_goroot, ReleasedGoroot};
use crate::package::Package;
use crate::seed_cache::immutable_seed_hash;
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
    let answers = Answers::open(cfg, packages);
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
            || !answers.api_is_free_of_c(pkg)
    });
}

/// The answers for packages whose files never change (the standard library, the
/// module cache), kept on disk: `net` alone is 90 files to parse, which a run
/// that finds everything else in the cache would notice.
struct Answers {
    dir: Option<PathBuf>,
    goroot: Option<ReleasedGoroot>,
}

impl Answers {
    /// Raise it when [`api_is_free_of_c`] changes.
    const VERSION: &str = "v1";

    fn open(cfg: &Config, packages: &[Arc<Package>]) -> Self {
        let dir = golist_cache_enabled(cfg).then(guff_cache_dir).flatten();
        let goroot = dir.as_ref().and_then(|_| released_goroot(packages.iter().map(|p| p.as_ref())));
        Self { dir: dir.map(|d| d.join("cgo_api").join(Self::VERSION)), goroot }
    }

    fn api_is_free_of_c(&self, pkg: &Package) -> bool {
        let file = self.dir.as_ref().and_then(|dir| {
            // The key has the paths of all files; which of them import "C" is in
            // their bytes.
            Some(dir.join(immutable_seed_hash(pkg, &pkg.go_files, self.goroot.as_ref())?))
        });
        match file.as_ref().and_then(|f| std::fs::read(f).ok()).as_deref() {
            Some(b"free") => return true,
            Some(b"cgo") => return false,
            _ => {}
        }
        // A file that cannot be read now may be there the next time.
        let Some(free) = api_is_free_of_c(pkg) else {
            return false;
        };
        if let Some(file) = file {
            let _ = file.parent().map(std::fs::create_dir_all);
            let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
            if std::fs::write(&tmp, if free { "free" } else { "cgo" }).is_ok() {
                let _ = std::fs::rename(&tmp, &file);
            }
        }
        free
    }
}

/// Whether nothing an importer of `pkg` can get to depends on cgo. False when a
/// file does not parse, `None` when one cannot be read.
fn api_is_free_of_c(pkg: &Package) -> Option<bool> {
    // `go_files` holds the cgo files as well. The files that can mention what
    // cgo declares come first: mostly they do so in function bodies alone, and
    // then the others need not be read.
    let mut decls = Vec::new();
    let mut rest: Vec<&PathBuf> = Vec::new();
    for path in &pkg.go_files {
        let imports_c = pkg.cgo_files.contains(path);
        let found = with_source(path, |src| {
            // A file that does not import "C" can only name what cgo declares.
            let may_depend = imports_c || memchr::memmem::find(src, GENERATED.as_bytes()).is_some();
            may_depend.then(|| declarations(src))
        })?;
        match found {
            Some(Some(found)) => decls.extend(found),
            Some(None) => return Some(false),
            None => rest.push(path),
        }
    }
    if !decls.iter().any(|d| d.mentions.iter().any(|n| is_cgo_name(n))) {
        return Some(true);
    }
    if decls.iter().any(|d| d.exported && d.mentions.contains("C")) {
        return Some(false);
    }
    // gochecksumtype looks for the variants of a sum type among all the types of
    // its package, and a type made of an unknown one passes for a variant.
    for path in &pkg.go_files {
        if with_source(path, |src| memchr::memmem::find(src, SUM_TYPE).is_some())? {
            return Some(false);
        }
    }
    let others: Option<Vec<Option<Vec<Declaration>>>> =
        rest.par_iter().map(|path| with_source(path, declarations)).collect();
    for found in others? {
        let Some(found) = found else {
            return Some(false);
        };
        decls.extend(found);
    }
    Some(exported_are_free_of_c(&decls))
}

/// Run `f` on the bytes of the file at `path`. The listing usually holds them;
/// they are left for the seed.
fn with_source<R>(path: &Path, f: impl Fn(&[u8]) -> R) -> Option<R> {
    guff_build::source_stash::peek(path, &f).or_else(|| std::fs::read(path).ok().map(|src| f(&src)))
}

/// What the names cgo declares in `_cgo_gotypes.go` for C ones start with
/// (`_Ctype_int`, `_Cfunc_f`). cmd/cgo refuses them in the files it rewrites
/// (`validateIdents`), but the package's other files can use them.
const GENERATED: &str = "_C";

/// The directive of gochecksumtype.
const SUM_TYPE: &[u8] = b"//sumtype:decl";

/// Any `C`, not just `C.x`: a package's own `C` costs a query.
fn is_cgo_name(name: &str) -> bool {
    name == "C" || name.starts_with(GENERATED)
}

/// A package-level declaration, without the function bodies in it.
struct Declaration {
    names: Vec<String>,
    /// An importer can name it.
    exported: bool,
    /// The type that leads to it, for a method (whoever gets to the type gets to
    /// its method set, unexported methods included) and for an alias, whose
    /// methods are those of the type it stands for.
    of_type: Option<String>,
    is_const: bool,
    /// Every identifier in it. What an identifier refers to is not resolved, so
    /// a field or parameter named like a declaration counts as a use of it.
    mentions: HashSet<String>,
}

/// The declarations of a file, or `None` when it does not parse.
fn declarations(src: &[u8]) -> Option<Vec<Declaration>> {
    let fset = FileSet::new();
    let file = parse_file(&fset, "cgo.go", src, SKIP_FUNC_BODIES | SKIP_OBJECT_RESOLUTION).ok()?;
    let mut out = Vec::new();
    for decl in &file.decls {
        match decl {
            Decl::BadDecl(_) => return None,
            Decl::FuncDecl(f) => out.push(func_declaration(f)),
            Decl::GenDecl(d) => {
                let is_const = d.tok == Some(Token::CONST);
                // A constant without a value repeats the previous one.
                let mut repeated: Option<&ValueSpec> = None;
                for spec in &d.specs {
                    let mut mentions = HashSet::new();
                    let mut of_type = None;
                    let names: Vec<String> = match spec {
                        Spec::ImportSpec(_) => continue,
                        Spec::TypeSpec(t) => {
                            mention(NodeRef::TypeSpec(t), &mut mentions);
                            if t.assign.is_valid() {
                                of_type = base_type(&t.ty);
                            }
                            vec![t.name.name.to_string()]
                        }
                        Spec::ValueSpec(v) => {
                            mention(NodeRef::ValueSpec(v), &mut mentions);
                            if !v.values.is_empty() || v.ty.is_some() {
                                repeated = Some(v);
                            } else if let (true, Some(r)) = (is_const, repeated) {
                                mention(NodeRef::ValueSpec(r), &mut mentions);
                            }
                            v.names.iter().map(|n| n.name.to_string()).collect()
                        }
                    };
                    let exported = names.iter().any(|n| is_exported(n));
                    out.push(Declaration { names, exported, of_type, is_const, mentions });
                }
            }
        }
    }
    Some(out)
}

fn func_declaration(f: &FuncDecl) -> Declaration {
    let mut mentions = HashSet::new();
    mention(NodeRef::FuncDecl(f), &mut mentions);
    let name = f.name.name.to_string();
    let Some(recv) = &f.recv else {
        let exported = is_exported(&name);
        return Declaration { names: vec![name], exported, of_type: None, is_const: false, mentions };
    };
    let of_type = recv.list.first().and_then(|r| r.ty.as_ref()).and_then(base_type);
    // A receiver that is not understood belongs to a type anyone may get to.
    let exported = of_type.is_none();
    Declaration { names: Vec::new(), exported, of_type, is_const: false, mentions }
}

/// `T` of the type `T`, `*T`, `(T)`, `T[P]` or `T[P, Q]`.
fn base_type(ty: &Expr) -> Option<String> {
    match ty {
        Expr::Ident(id) => Some(id.name.to_string()),
        Expr::ParenExpr(p) => base_type(&p.x),
        Expr::StarExpr(s) => base_type(&s.x),
        Expr::IndexExpr(i) => base_type(&i.x),
        Expr::IndexListExpr(i) => base_type(&i.x),
        _ => None,
    }
}

fn mention(node: NodeRef<'_>, into: &mut HashSet<String>) {
    walk::inspect(node, |n| {
        if let Some(NodeRef::Ident(id)) = n {
            if id.name != "_" && !into.contains(&*id.name) {
                into.insert(id.name.to_string());
            }
        }
        true
    });
}

/// Whether no declaration reachable from an exported one mentions a name that
/// cgo declares.
fn exported_are_free_of_c(decls: &[Declaration]) -> bool {
    let declared: HashSet<&str> = decls.iter().flat_map(|d| &d.names).map(String::as_str).collect();
    // By the names that lead to a declaration.
    let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
    // A constant of a type is one of its members to whoever lists the package's
    // scope (`exhaustive`), exported or not, so the names in it lead to it too.
    let mut consts: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, d) in decls.iter().enumerate() {
        for name in d.names.iter().chain(&d.of_type) {
            by_name.entry(name).or_default().push(i);
        }
        if d.is_const {
            for name in &d.mentions {
                consts.entry(name).or_default().push(i);
            }
        }
    }
    let mut reached = vec![false; decls.len()];
    let mut queue: Vec<usize> = (0..decls.len()).filter(|&i| decls[i].exported).collect();
    while let Some(i) = queue.pop() {
        if std::mem::replace(&mut reached[i], true) {
            continue;
        }
        for name in decls[i].names.iter().chain(&decls[i].mentions) {
            let name = name.as_str();
            // `net` declares its own `_C_int`; that one is followed instead.
            if name == "C" || (is_cgo_name(name) && !declared.contains(name)) {
                return false;
            }
            if !declared.contains(name) {
                continue;
            }
            let led_to = by_name.get(name).into_iter().chain(consts.get(name)).flatten();
            queue.extend(led_to.filter(|&&j| !reached[j]));
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::Module;
    use std::path::PathBuf;

    fn free(body: &str) -> bool {
        free_with(body, "")
    }

    /// The same for a cgo file and a file next to it that does not import "C".
    fn free_with(body: &str, other: &str) -> bool {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("guff-cgo-free-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (cgo, plain) = (dir.join("cgo.go"), dir.join("plain.go"));
        std::fs::write(&cgo, format!("package p\n\n/*\n#define N 1\n*/\nimport \"C\"\n\n{body}\n")).unwrap();
        std::fs::write(&plain, format!("package p\n\n{other}\n")).unwrap();
        let free = api_is_free_of_c(&Package {
            go_files: vec![cgo.clone(), plain],
            cgo_files: vec![cgo],
            ..Package::default()
        });
        let _ = std::fs::remove_dir_all(&dir);
        free.unwrap()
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
        assert!(!free_with("type t = C.int", "func f( {"));
        let gone = PathBuf::from("/nonexistent/x.go");
        let pkg = Package { go_files: vec![gone.clone()], cgo_files: vec![gone], ..Package::default() };
        assert_eq!(api_is_free_of_c(&pkg), None);
    }

    #[test]
    fn c_in_what_no_importer_gets_to_does_not_count() {
        for (body, other) in [
            ("type t = C.int", "type T struct{ N int }"),
            ("type t C.int\n\nfunc (t t) M() C.int { return 0 }", "func F(int)"),
            ("func f(n C.int) *C.char { return nil }", "func F() { f(1) }"),
            ("const n = C.N", "func F() int { return n }"),
            ("const n int = C.X", "const N int = 1"),
            ("var v = C.f()", "var V = func() int { return int(v) }"),
            ("var _ = C.f()", "var _ = 1\n\nfunc F(_ int) {}"),
            // The declarations `net` and `os/user` have on Linux.
            (
                "type (\n\t_C_int = C.int\n\t_C_char = C.char\n)\n\nconst _C_AF = C.AF\n\n\
                 func _C_f(p *_C_char) _C_int { return C.f(p) }",
                "type kind _C_int\n\nvar buf = kind(_C_AF)\n\nfunc (k kind) size() _C_int { return _C_int(k) }\n\n\
                 type User struct{ Name string }\n\nfunc Current() (*User, error) { return nil, nil }",
            ),
        ] {
            assert!(free_with(body, other), "{body} / {other}");
        }
    }

    #[test]
    fn c_that_an_exported_declaration_leads_to_does() {
        for (body, other) in [
            ("type t = C.int", "type T struct{ n t }"),
            ("type t = C.int", "type T struct{ t }"),
            ("type t = C.int", "func F() t { return 0 }"),
            ("type t = C.int", "func F(...[]map[string]t)"),
            ("type t = C.int", "func F[P interface{ ~[]t }]()"),
            ("type t = C.int", "type A = t"),
            ("type t = C.int", "type a = t\n\ntype b struct{ a a }\n\nvar V *b"),
            ("type t struct{ p *C.x }", "type T struct{ p *t }"),
            // Methods, exported or not, come with their type.
            ("type t int\n\nfunc (t) M() C.int { return 0 }", "var V t"),
            ("func (T) m() C.int { return 0 }", "type T int"),
            ("func (t *T[P]) m() C.int { return 0 }", "type T[P any] struct{}"),
            ("func (t *T[P, Q]) m() C.int { return 0 }", "type T[P, Q any] struct{}"),
            ("type t = *T\n\nfunc (t) M() C.int { return 0 }", "type T int"),
            ("type t = (T)\n\ntype u = t\n\nfunc (*u) M() C.int { return 0 }", "type T int"),
            // The type of a variable or constant comes from its value.
            ("func f() C.int { return 0 }", "var V = f()"),
            ("var v = C.f()", "var V = v"),
            ("const n = C.N", "const N = n + 1"),
            ("const n = C.N", "type T [n]int"),
            ("const (\n\tn = C.N + iota\n\tM\n)", ""),
            ("const (\n\tn = C.N + iota\n\tm\n)", "const M = m"),
            ("var v, V = C.f()", ""),
            // A member of an exported type, in the package's scope.
            ("const c T = C.N", "type T int"),
            ("const c = T(C.N)", "type T int"),
            ("const c = d + C.N", "type T int\n\nconst d T = 1"),
            // gochecksumtype goes through every type of the package.
            ("type t C.int", "//sumtype:decl\ntype T interface{ m() }"),
            // The package's own `_C…` names are followed, cgo's are not.
            ("type _C_int = C.int", "type T struct{ N _C_int }"),
            ("type _C_int = C.int", "type T struct{ N _Ctype_int }"),
            ("func (_Ctype_int) m() {}", "type T struct{ N _Ctype_int }"),
        ] {
            assert!(!free_with(body, other), "{body} / {other}");
        }
    }

    /// An answer is kept for a package of the standard library and not for one
    /// the user can edit, and is read back instead of the files.
    #[test]
    fn answers_are_kept_for_packages_that_never_change() {
        let root = std::env::temp_dir().join(format!("guff-cgo-answers-{}", std::process::id()));
        let goroot = Some(ReleasedGoroot { src: root.join("go/src"), identity: "go1.27".into() });
        let answers = Answers { dir: Some(root.join("cache")), goroot };
        let pkg = |dir: PathBuf, src: &str| {
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join("x.go");
            std::fs::write(&file, format!("package p\n\nimport \"C\"\n\n{src}\n")).unwrap();
            Package {
                dir,
                go_files: vec![file.clone()],
                cgo_files: vec![file],
                ..Package::default()
            }
        };
        let kept = || std::fs::read_dir(root.join("cache")).map_or(0, |d| d.count());
        let free = pkg(root.join("go/src/net"), "type t C.int");
        let cgo = pkg(root.join("go/src/plugin"), "type T C.int");
        for _ in 0..2 {
            assert!(answers.api_is_free_of_c(&free));
            assert!(!answers.api_is_free_of_c(&cgo));
            // The second time without the files.
            let _ = std::fs::remove_file(&free.go_files[0]);
        }
        assert_eq!(kept(), 2);
        // A file that cannot be read is asked about, and that is not kept.
        std::fs::remove_file(&cgo.go_files[0]).unwrap();
        std::fs::remove_dir_all(root.join("cache")).unwrap();
        assert!(!answers.api_is_free_of_c(&cgo));
        assert_eq!(kept(), 0);
        let editable = pkg(root.join("vendor/dep"), "type t C.int");
        assert!(answers.api_is_free_of_c(&editable));
        assert_eq!(kept(), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Linux's `net` and `os/user`, from the toolchain's own sources.
    #[test]
    #[ignore = "needs a Go toolchain"]
    fn linux_net_and_os_user_are_free() {
        let out = std::process::Command::new("go")
            .args(["list", "-json=Dir,GoFiles,CgoFiles", "net", "os/user", "runtime/cgo"])
            .envs([("GOOS", "linux"), ("GOARCH", "amd64"), ("CGO_ENABLED", "1")])
            .output()
            .unwrap();
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Listed {
            dir: PathBuf,
            go_files: Vec<PathBuf>,
            cgo_files: Vec<PathBuf>,
        }
        let mut seen = 0;
        for p in serde_json::Deserializer::from_slice(&out.stdout).into_iter::<Listed>() {
            let p = p.unwrap();
            let cgo_files: Vec<PathBuf> = p.cgo_files.iter().map(|f| p.dir.join(f)).collect();
            let go_files = p.go_files.iter().map(|f| p.dir.join(f)).chain(cgo_files.clone()).collect();
            assert!(!cgo_files.is_empty(), "{}", p.dir.display());
            let t = std::time::Instant::now();
            let free = api_is_free_of_c(&Package { go_files, cgo_files, ..Package::default() });
            assert_eq!(free, Some(true), "{}", p.dir.display());
            eprintln!("{}: {:?}", p.dir.display(), t.elapsed());
            seen += 1;
        }
        assert_eq!(seen, 3);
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
