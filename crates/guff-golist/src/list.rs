//! Walk the package graph from patterns using `guff-build` + module resolution.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};

use guff_build::{find_module_root, Context, ModFile};
use rustc_hash::{FxHashMap, FxHashSet};
use rayon::prelude::*;

use crate::bail::{Bail, BailReason};
use crate::modcache::ModCache;
use crate::modmeta::{self, ModMetaKey, ModMetaSession};
use crate::resolve::{Rejected, ResolvedModule, Resolver};
use crate::vendor::load_vendor_index;
use crate::workspace::{load_workspace, Workspace};

/// Input for [`list_packages`] (mirrors the subset of `packages.Config` we need).
#[derive(Debug, Clone)]
pub struct ListConfig {
    pub dir: PathBuf,
    pub build_tags: Vec<String>,
    pub tests: bool,
    pub need_deps: bool,
    /// Override GOMODCACHE (tests). `None` → env default.
    pub gomodcache: Option<PathBuf>,
    /// Override GOROOT (tests). `None` → `Context` default.
    pub goroot: Option<PathBuf>,
    /// `-mod=<mode>` (`run.modules-download-mode`). Only listed where it
    /// means what this lister already does — see [`check_mod_flag`].
    pub mod_flag: Option<String>,
    /// golangci-lint's load asks for export data, so `go list -export`
    /// compiles each root and its compile errors become package errors
    /// (`missing function body`, see `funcbody`), and resolves the
    /// `//go:embed` patterns of the files that are not tests.
    pub upstream_export_data: bool,
}

impl Default for ListConfig {
    fn default() -> Self {
        Self {
            dir: guff_build::getwd().unwrap_or_default(),
            build_tags: Vec::new(),
            tests: false,
            need_deps: true,
            gomodcache: None,
            goroot: None,
            mod_flag: None,
            upstream_export_data: false,
        }
    }
}

/// Native-lister package metadata (converted to `packages.Package` by the caller).
#[derive(Debug, Clone)]
pub struct ListPackage {
    pub id: String,
    pub name: String,
    pub pkg_path: String,
    pub dir: PathBuf,
    pub go_files: Vec<PathBuf>,
    pub compiled_go_files: Vec<PathBuf>,
    pub ignored_files: Vec<PathBuf>,
    /// Direct imports: (source import path, resolved package id).
    pub imports: Vec<(String, String)>,
    /// Transitive dependency import paths (sorted), excluding self.
    pub deps: Vec<String>,
    pub module: Option<ListModule>,
    pub standard: bool,
    pub dep_only: bool,
    /// Package under test (`ForTest` in `go list` JSON). Empty when not a test variant.
    pub for_test: String,
    /// True when the package has `CgoFiles` (needs `go list -compiled` for real CompiledGoFiles).
    pub has_cgo: bool,
    /// See [`guff_build::Package::uses_swig`]. Told of the plain package without
    /// Go files; one with some may come from [`crate::modmeta`], which has no
    /// record of it.
    pub uses_swig: bool,
    /// `CgoFiles`, absolute; also at the end of the package's own `go_files`.
    pub cgo_files: Vec<PathBuf>,
    /// `EmbedPatterns`: the sorted `//go:embed` patterns of this variant.
    pub embed_patterns: Vec<String>,
    /// `EmbedFiles`: what they resolved to, relative to `dir` and slash-separated.
    pub embed_files: Vec<String>,
    /// `Error` in the `go list -e` JSON. golangci-lint renders these as its
    /// `typecheck` pseudo linter, so they are findings, not diagnostics.
    pub errors: Vec<ListError>,
}

/// A package-level `go list` error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListError {
    /// `file:line:col`, relativized the way `base.ShortPath` does.
    pub pos: String,
    pub msg: String,
    /// Set by `cmd/go`'s build action (`checkDirectives`) rather than by the
    /// loader. Such an error only exists when every dependency built, so it is
    /// withdrawn when one of them failed (see `withdraw_build_errors`).
    pub from_build: bool,
}

#[derive(Debug, Clone)]
pub struct ListModule {
    pub path: String,
    pub version: String,
    pub main: bool,
    pub indirect: bool,
    pub dir: PathBuf,
    pub go_mod: PathBuf,
    pub go_version: String,
}

#[derive(Debug, Clone, Default)]
pub struct ListResponse {
    pub roots: Vec<String>,
    pub packages: Vec<ListPackage>,
    pub compiler: String,
    pub arch: String,
    /// Directories that would change the listing by becoming packages.
    pub rejected: Vec<Rejected>,
}

/// Lists packages for `patterns`, or [`Bail`] when the request is out of scope.
pub fn list_packages(cfg: &ListConfig, patterns: &[String]) -> Result<ListResponse, Bail> {
    check_bail_preconditions(cfg, patterns)?;

    let src_dir = abs_dir(&cfg.dir)?;
    let module_root = find_module_root(&src_dir).ok_or_else(|| {
        Bail::new(
            BailReason::NoGoMod,
            format!("no go.mod above {}", src_dir.display()),
        )
    })?;

    let workspace = load_workspace(&src_dir, &module_root)?;
    workspace.check_replaces()?;
    let active = workspace.module_containing(&src_dir).ok_or_else(|| {
        Bail::new(
            BailReason::GoWork,
            format!(
                "{} is not inside any go.work use module",
                src_dir.display()
            ),
        )
    })?;
    // Patterns / package identity are relative to the active (containing) module.
    let module_root = active.dir.clone();
    let mod_file = active.mod_file.clone();

    let vendor = load_vendor_index(&workspace)?;
    check_mod_flag(cfg.mod_flag.as_deref(), &workspace.root, vendor.is_some())?;

    // Version / exclude gates apply to the active module (the one we list from).
    // Other workspace modules are only used for path resolution.
    check_mod_file(&mod_file)?;
    if workspace.modules.iter().any(|m| m.mod_file.ignores.unsupported) {
        return Err(Bail::new(BailReason::Io, "an `ignore` entry of go.mod only `go list` reads"));
    }

    let cache = match &cfg.gomodcache {
        Some(p) => ModCache::with_root(p.clone()),
        None => ModCache::from_env(),
    };

    let mut ctxt = Context::default();
    if let Some(root) = &cfg.goroot {
        ctxt.goroot = root.to_string_lossy().into_owned();
        // Release tags — and the goexperiment baseline, which moves with
        // the release — belong to the toolchain at that GOROOT.
        if let Some(n) = guff_build::goroot_release(&ctxt.goroot) {
            ctxt.release_tags = guff_build::release_tags_for_version(n);
            ctxt.tool_tags = guff_build::default_tool_tags(&ctxt.goarch, &ctxt.goos, n);
        }
    }
    for tag in &cfg.build_tags {
        if !ctxt.build_tags.iter().any(|t| t == tag) {
            ctxt.build_tags.push(tag.clone());
        }
    }
    let goroot = PathBuf::from(&ctxt.goroot);
    let goroot_ver = modmeta::goroot_version(&goroot);
    // Without a version to go by, whether the files are read is `go`'s to say.
    let local = crate::resolve::toolchain_version(&goroot)
        .ok_or_else(|| Bail::new(BailReason::Toolchain, format!("no version in {}", goroot.display())))?;
    let go_env = crate::goenv::GoEnv::load(&goroot);
    crate::modcheck::check(&workspace, &go_env, &local, guff_build::host_platform())?;
    if let Some(vendor) = &vendor {
        vendor.check_consistency(&workspace, &local)?;
    }
    check_mod_godebugs(&goroot, &goroot_ver, &workspace)?;
    let linker_deps = linker_deps(&ctxt.goos, &ctxt.goarch, ctxt.cgo_enabled);
    let godebug = GodebugCheck {
        goroot: &goroot,
        goroot_version: &goroot_ver,
        table: std::sync::OnceLock::new(),
    };
    let modmeta_session = ModMetaSession::new();
    let resolver = Resolver::new(&workspace, &cache, &goroot, vendor.as_ref())?;

    let (root_dirs, named_dirs) = expand_patterns(
        &ctxt,
        &src_dir,
        &module_root,
        &mod_file,
        &workspace,
        patterns,
    )?;

    let mut response = ListResponse {
        compiler: "gc".into(),
        arch: ctxt.goarch.clone(),
        ..ListResponse::default()
    };

    let mut seen: FxHashSet<String> = FxHashSet::default();
    let mut queue: VecDeque<(String, PathBuf, ResolvedModule, bool)> = VecDeque::new();
    let mut packages: FxHashMap<String, ListPackage> = FxHashMap::default();
    let mut direct_imports: FxHashMap<String, Vec<String>> = FxHashMap::default();

    for dir in &root_dirs {
        if workspace.modules.iter().any(|m| dir.starts_with(m.dir.join("vendor"))) {
            return Err(Bail::new(
                BailReason::UnsupportedPattern,
                format!("{} goes by the path it is vendored under", dir.display()),
            ));
        }
        let (pkg_path, module) = package_identity(dir, &workspace)?;
        // Being in the main module does not make it the only one to have it.
        if resolver.resolve(&pkg_path, false)?.0 != *dir {
            return Err(Bail::new(
                BailReason::UnresolvedImport,
                format!("{pkg_path} is not only in {}", dir.display()),
            ));
        }
        if !seen.insert(pkg_path.clone()) {
            continue;
        }
        queue.push_back((pkg_path, dir.clone(), module, true));
    }

    // Process the BFS queue in parallel batches: import_dir is syscall-bound
    // and independent across packages already in the queue.
    //
    // `GUFF_DEBUG_CACHE=2` reports the shape of this loop (`native list bfs`):
    // how many levels, how wide each was, and how the wall splits between the
    // parallel scan and the serial fan-out. Without it "load_graph is 0.54s"
    // says nothing about whether the barrier between levels costs anything.
    let bfs_debug = matches!(
        std::env::var("GUFF_DEBUG_CACHE").ok().as_deref(),
        Some(v) if v.trim().parse::<u8>().unwrap_or(1).max(1) >= 2
    );
    let mut bfs_levels: Vec<(usize, u128, u128)> = Vec::new();
    // What `...` reached and found no buildable file in: no root, but `go list`
    // has it as a dependency of what imports it. `None`: see [`is_excluded`].
    let mut left_out: FxHashMap<String, Option<ListPackage>> = FxHashMap::default();
    while !queue.is_empty() {
        let batch: Vec<(String, PathBuf, ResolvedModule, bool)> = queue.drain(..).collect();
        let level_width = batch.len();
        let scan_start = bfs_debug.then(std::time::Instant::now);
        let scanned: Vec<_> = batch
            .par_iter()
            .map(|(pkg_path, dir, module, is_root)| {
                let key = ModMetaKey {
                    module_path: &module.path,
                    module_version: &module.version,
                    module_dir: &module.dir,
                    pkg_path,
                    goos: &ctxt.goos,
                    goarch: &ctxt.goarch,
                    build_tags: &ctxt.build_tags,
                    tool_tags: &ctxt.tool_tags,
                    cgo_enabled: ctxt.cgo_enabled,
                    compiler: &ctxt.compiler,
                    standard: module.standard,
                    goroot_version: &goroot_ver,
                };
                // Test files are only attached to `P [P.test]` for pattern roots.
                let include_tests = cfg.tests && *is_root;
                let result = if *is_root && !cfg.tests {
                    // `go list` without `-test` reads the test files all the
                    // same: one that is broken is the package's error, and a
                    // directory with nothing else is a package without
                    // GoFiles (caddy's `caddytest/integration`).
                    ctxt.scan_dir(dir, true).map(without_tests)
                } else {
                    modmeta_session.import_dir(&ctxt, dir, &key, include_tests)
                };
                // Only roots are compiled where it shows: a dependency's
                // compile error is compiler text on the importer's
                // `could not import`, which guff does not phrase.
                let body_scan = if cfg.upstream_export_data && *is_root {
                    result
                        .as_ref()
                        .ok()
                        .and_then(|p| crate::funcbody::scan_package(&ctxt, p))
                } else {
                    None
                };
                (pkg_path.clone(), dir.clone(), module.clone(), *is_root, result, body_scan)
            })
            .collect();
        let scan_nanos = scan_start.map(|s| s.elapsed().as_nanos()).unwrap_or(0);
        let serial_start = bfs_debug.then(std::time::Instant::now);

        for (pkg_path, dir, module, is_root, build_result, body_scan) in scanned {
            let build_pkg = match build_result {
                Ok(p) => p,
                Err(e) => {
                    // `./...` walk is a cheap `.go` name gate; dirs with no
                    // buildable files (build tags / empty) are not roots.
                    // A directory named outright is: `go list -e` lists it
                    // with the error, which only `go list` words.
                    if is_root && named_dirs.contains(&dir) {
                        return Err(Bail::new(
                            BailReason::NoGoFilesInNamedDir,
                            format!("{}: {e}", dir.display()),
                        ));
                    }
                    // `MatchDirs` leaves out only what has no Go file. Any
                    // other error (`found packages a and b`) is reported on
                    // the package, or on what imports it.
                    let guff_build::BuildError::NoGo(e) = e else {
                        return Err(Bail::new(
                            BailReason::PackageError,
                            format!("{}: {e}", dir.display()),
                        ));
                    };
                    if is_root {
                        let pkg = is_excluded(&e).then(|| excluded_package(pkg_path.clone(), &module, e));
                        left_out.insert(pkg_path, pkg);
                        continue;
                    }
                    // A dependency's test files were passed over. With one
                    // that is not excluded it is a package without an error,
                    // which only fails to build. (Unless it is a command:
                    // `is a program, not an importable package`.)
                    match ctxt.scan_dir(&dir, true) {
                        Ok(p)
                            if p.name != "main"
                                && headers_are_plain(&p.dir, &p.ignored_go_files) =>
                        {
                            without_tests(p)
                        }
                        Err(guff_build::BuildError::NoGo(e))
                            if is_excluded(&e) && headers_are_plain(&e.dir, &e.ignored_go_files) =>
                        {
                            direct_imports.insert(pkg_path.clone(), Vec::new());
                            packages.insert(pkg_path.clone(), excluded_package(pkg_path, &module, e));
                            continue;
                        }
                        _ => return Err(imported_without_files(&pkg_path)),
                    }
                }
            };

            if !build_pkg.invalid_go_files.is_empty() {
                return Err(Bail::new(
                    BailReason::PackageError,
                    format!("{}: {}", dir.display(), build_pkg.invalid_go_files.join(" ")),
                ));
            }

            // ... rest of package processing continues below via helper
            process_listed_package(
                cfg,
                &src_dir,
                &resolver,
                &mut response,
                &mut seen,
                &mut queue,
                &mut packages,
                &mut direct_imports,
                pkg_path,
                module,
                is_root,
                build_pkg,
                &linker_deps,
                &godebug,
                body_scan.as_ref(),
            )?;
        }
        if bfs_debug {
            bfs_levels.push((
                level_width,
                scan_nanos,
                serial_start.map(|s| s.elapsed().as_nanos()).unwrap_or(0),
            ));
        }
    }
    if bfs_debug {
        let scan: u128 = bfs_levels.iter().map(|l| l.1).sum();
        let serial: u128 = bfs_levels.iter().map(|l| l.2).sum();
        let widest = bfs_levels.iter().map(|l| l.0).max().unwrap_or(0);
        let narrow = bfs_levels.iter().filter(|l| l.0 < 4).count();
        let narrow_wall: u128 = bfs_levels
            .iter()
            .filter(|l| l.0 < 4)
            .map(|l| l.1 + l.2)
            .sum();
        eprintln!(
            "guff:     native list bfs: {} levels (widest {}, {} narrower than 4 holding {:.2}s); \
             scan {:.2}s parallel + fan-out {:.2}s serial",
            bfs_levels.len(),
            widest,
            narrow,
            narrow_wall as f64 / 1e9,
            scan as f64 / 1e9,
            serial as f64 / 1e9,
        );
    }

    if !left_out.is_empty() {
        let imported: FxHashSet<String> =
            direct_imports.values().flatten().filter(|id| left_out.contains_key(*id)).cloned().collect();
        for id in imported {
            let Some(pkg) = left_out.remove(&id).flatten().filter(|p| files_are_plain(&p.ignored_files)) else {
                return Err(imported_without_files(&id));
            };
            direct_imports.insert(id.clone(), Vec::new());
            packages.insert(id, pkg);
        }
    }

    if let Some((importer, path)) = refused_import(&packages) {
        return Err(Bail::new(
            BailReason::PackageError,
            format!("{importer} may not import {path}"),
        ));
    }

    // Packages that import the package-under-test (or another for-test variant)
    // must be recompiled as `Q [P.test]` — matching cmd/go list -test.
    let fortest_start = bfs_debug.then(std::time::Instant::now);
    if cfg.tests {
        emit_fortest_dep_variants(&mut packages, &mut direct_imports);
    }
    let fortest_nanos = fortest_start.map(|s| s.elapsed().as_nanos()).unwrap_or(0);

    // Fill transitive deps from the direct-import graph. Each package walks the
    // graph independently and reads nothing but `direct_imports`, so the walks
    // run in parallel; the serial version was 0.09s of the lister's 0.41s on
    // prometheus `./...` — the largest single-threaded stretch left in it.
    let deps_start = bfs_debug.then(std::time::Instant::now);
    let ids: Vec<String> = packages.keys().cloned().collect();
    let computed = transitive_deps(&ids, &direct_imports);
    // An import cycle is an error only `cmd/go` can phrase: which package
    // carries it and the `ImportStack` it prints depend on the order its
    // loader walked the graph (`reusePackage` in load/pkg.go, and
    // `recompileForTest`'s BFS for the `in test` form). Rather than replay that
    // walk, hand the whole request to `go list`, whose `Error` is then rendered
    // by golist.rs exactly as x/tools does. A cycle never builds, so this costs
    // nothing on code that does.
    if let Some(id) = ids
        .iter()
        .zip(&computed)
        .find_map(|(id, (_, cyclic))| cyclic.then_some(id))
    {
        return Err(Bail::new(
            BailReason::ImportCycle,
            format!("{id} reaches itself through its imports"),
        ));
    }
    for (id, (deps, _)) in ids.into_iter().zip(computed) {
        if let Some(pkg) = packages.get_mut(&id) {
            pkg.deps = deps;
        }
    }
    let deps_nanos = deps_start.map(|s| s.elapsed().as_nanos()).unwrap_or(0);
    withdraw_build_errors(&mut packages, cfg.upstream_export_data);

    let finish_start = bfs_debug.then(std::time::Instant::now);
    let mut pkgs: Vec<ListPackage> = packages.into_values().collect();
    pkgs.sort_by(|a, b| a.id.cmp(&b.id));
    response.roots.sort();
    response.packages = pkgs;
    response.rejected = resolver.into_rejected();
    modmeta_session.flush();
    if bfs_debug {
        eprintln!(
            "guff:     native list post: fortest {:.2}s + transitive deps {:.2}s + sort/flush {:.2}s",
            fortest_nanos as f64 / 1e9,
            deps_nanos as f64 / 1e9,
            finish_start.map(|s| s.elapsed().as_nanos()).unwrap_or(0) as f64 / 1e9,
        );
    }
    Ok(response)
}

/// Whether file names and build constraints are all there is to it. Of a file
/// that only cgo being off leaves out, `go list` looks at more: a malformed
/// `#cgo` line is its error, and nothing can import a `package main`.
fn is_excluded(e: &guff_build::NoGoError) -> bool {
    !e.ignored_go_files.is_empty() && e.name.is_empty()
}

/// [`files_are_plain`] for the files called `names` in `dir`.
fn headers_are_plain(dir: &Path, names: &[String]) -> bool {
    files_are_plain(&abs_join(dir, names))
}

/// Whether nothing is wrong with the package clause and the imports of these
/// excluded files. `cmd/go`'s module index reads them before it looks at any
/// constraint, and an error there is the package's (`expected 'package', found
/// 'EOF'`), in place of `build constraints exclude all Go files`.
fn files_are_plain(files: &[PathBuf]) -> bool {
    files
        .iter()
        .all(|f| std::fs::read(f).is_ok_and(|content| guff_build::go_source::header_is_plain(&content)))
}

/// A package all of whose files are excluded, as `go list -e` lists it where
/// something imports it. `setLoadPackageDataError` gives a `NoGoError` no
/// position: the import is not what is at fault.
fn excluded_package(pkg_path: String, module: &ResolvedModule, e: guff_build::NoGoError) -> ListPackage {
    ListPackage {
        id: pkg_path.clone(),
        name: String::new(),
        pkg_path,
        go_files: Vec::new(),
        compiled_go_files: Vec::new(),
        ignored_files: abs_join(&e.dir, &e.ignored_go_files),
        imports: Vec::new(),
        deps: Vec::new(),
        module: (!module.standard).then(|| to_list_module(module)),
        standard: module.standard,
        dep_only: true,
        for_test: String::new(),
        has_cgo: false,
        uses_swig: false,
        cgo_files: Vec::new(),
        embed_patterns: Vec::new(),
        embed_files: Vec::new(),
        errors: vec![ListError {
            pos: String::new(),
            msg: format!("build constraints exclude all Go files in {}", e.dir.display()),
            from_build: false,
        }],
        dir: e.dir,
    }
}

/// An import `cmd/go` refuses although the package is there, and who has it:
/// what `loadImport` (load/pkg.go) checks after loading a package
/// (`disallowInternal`, `disallowVendor`, `is a program, not an importable
/// package`). Which error a package ends up with depends on the order of its
/// imports and on the other errors in it, so it is left to `go list` to word.
///
/// To be called before [`emit_fortest_dep_variants`]: up to there `for_test` is
/// the directory's own package, which is what imports for the external test.
fn refused_import(packages: &FxHashMap<String, ListPackage>) -> Option<(String, String)> {
    packages
        .par_iter()
        // GOROOT's own imports are in order. Without a file, but with imports:
        // the testmain, which may import `testing/internal/testdeps`.
        .filter(|(_, pkg)| !pkg.standard && !pkg.go_files.is_empty())
        .find_map_any(|(id, pkg)| {
            let importer = if pkg.for_test.is_empty() { &pkg.pkg_path } else { &pkg.for_test };
            let (path, _) = pkg.imports.iter().find(|(path, dep)| {
                // Only GOROOT writes such an import another way.
                path.starts_with("vendor/")
                    || path.contains("/vendor/")
                    || packages.get(dep).is_some_and(|dep| {
                        (dep.name == "main" && dep.dir != pkg.dir)
                            || !may_import_internal(importer, &pkg.dir, dep)
                    })
            })?;
            Some((id.clone(), path.clone()))
        })
}

/// `disallowInternal`, for an importer outside the standard library.
fn may_import_internal(importer: &str, importer_dir: &Path, dep: &ListPackage) -> bool {
    let Some(at) = find_internal(&dep.pkg_path) else {
        return true;
    };
    // A package that did not load has its own error, and that one counts.
    if dep.errors.iter().any(|e| !e.from_build) {
        return true;
    }
    if !dep.standard {
        let parent = dep.pkg_path[..at].trim_end_matches('/');
        return parent.is_empty() || path_prefix_match(importer, parent);
    }
    // The standard library has no module: the directories decide. The rules for
    // `crypto/internal/fips140` are about importers in GOROOT.
    let depth = dep.pkg_path[at..].split('/').count();
    let Some(parent) = dep.dir.ancestors().nth(depth) else {
        return true;
    };
    importer_dir.starts_with(parent)
        || match (importer_dir.canonicalize(), parent.canonicalize()) {
            (Ok(dir), Ok(parent)) => dir.starts_with(parent),
            _ => false,
        }
}

/// Where the last `internal` element of an import path starts (`findInternal`).
fn find_internal(path: &str) -> Option<usize> {
    if path.ends_with("/internal") {
        return Some(path.len() - "internal".len());
    }
    if let Some(i) = path.rfind("/internal/") {
        return Some(i + 1);
    }
    (path == "internal" || path.starts_with("internal/")).then_some(0)
}

/// For `go list` to word: `no required module provides package p`, `no Go
/// files in p`, or what [`is_excluded`] does not cover.
fn imported_without_files(pkg_path: &str) -> Bail {
    Bail::new(
        BailReason::PackageError,
        format!("{pkg_path} is imported and has no buildable Go file"),
    )
}

/// `pkg` as `go list` without `-test` has it.
fn without_tests(mut pkg: guff_build::Package) -> guff_build::Package {
    for name in pkg.test_go_files.drain(..).chain(pkg.xtest_go_files.drain(..)) {
        guff_build::source_stash::discard(&pkg.dir.join(name));
    }
    pkg.test_imports.clear();
    pkg.xtest_imports.clear();
    pkg.test_embed_patterns.clear();
    pkg.xtest_embed_patterns.clear();
    pkg.test_debug_directives.clear();
    pkg.xtest_debug_directives.clear();
    pkg
}

/// `LinkerDeps` in cmd/go's load/pkg.go: the packages the linker adds to
/// every command it links, for the GOOS/GOARCH the listing is for. `Err`
/// carries `externalLinkingReason`'s answer when the target must link
/// externally but cgo is off — cmd/go makes that the package's `Error`.
///
/// Only the reasons a plain `go list` can hit are modelled. `-race`, `-msan`,
/// `-asan`, `-cover`, `-buildmode`, `-linkshared` and `-ldflags` are build
/// flags, which the native lister refuses up front (`UnsupportedBuildFlags`),
/// in `GOFLAGS` too ([`crate::goenv::check`]).
fn linker_deps(goos: &str, goarch: &str, cgo_enabled: bool) -> Result<Vec<&'static str>, String> {
    let mut deps = vec!["runtime"];
    // `platform.MustLinkExternal(goos, goarch, false)`.
    let must_link_external =
        (goos == "android" && goarch != "arm64") || (goos == "ios" && goarch == "arm64");
    // A default-PIE target without internal PIE linking
    // (`platform.DefaultPIE` && !`platform.InternalLinkPIESupported`).
    let default_pie = matches!(goos, "android" | "ios" | "windows" | "darwin");
    let internal_pie = matches!(
        format!("{goos}/{goarch}").as_str(),
        "android/arm64"
            | "darwin/amd64"
            | "darwin/arm64"
            | "linux/amd64"
            | "linux/arm64"
            | "linux/loong64"
            | "linux/ppc64"
            | "linux/ppc64le"
            | "linux/s390x"
            | "windows/386"
            | "windows/amd64"
            | "windows/arm64"
    );
    let reason = if must_link_external {
        Some(format!("{goos}/{goarch}"))
    } else if default_pie && !internal_pie {
        Some("default PIE binary".to_string())
    } else {
        None
    };
    if let Some(what) = reason {
        if !cgo_enabled {
            return Err(what);
        }
        deps.push("runtime/cgo");
    }
    // Soft float on ARM.
    if goarch == "arm" {
        deps.push("math");
    }
    Ok(deps)
}

#[allow(clippy::too_many_arguments)]
fn process_listed_package(
    cfg: &ListConfig,
    src_dir: &Path,
    resolver: &Resolver<'_>,
    response: &mut ListResponse,
    mut seen: &mut FxHashSet<String>,
    mut queue: &mut VecDeque<(String, PathBuf, ResolvedModule, bool)>,
    mut packages: &mut FxHashMap<String, ListPackage>,
    direct_imports: &mut FxHashMap<String, Vec<String>>,
    pkg_path: String,
    module: ResolvedModule,
    is_root: bool,
    build_pkg: guff_build::Package,
    linker_deps: &Result<Vec<&'static str>, String>,
    godebug: &GodebugCheck<'_>,
    body_scan: Option<&crate::funcbody::PackageScan>,
) -> Result<(), Bail> {
        use crate::funcbody::Variant;
        let body_error = |files: &[String], variant: Variant, desc: &str| {
            body_scan?.error(files, variant, &short_path(&build_pkg.dir, src_dir), desc)
        };
        let go_files = abs_join(&build_pkg.dir, &build_pkg.go_files);
        let cgo_files = abs_join(&build_pkg.dir, &build_pkg.cgo_files);
        // Match go list's Package.GoFiles which merges CgoFiles into GoFiles.
        let mut go_files_with_cgo = go_files.clone();
        go_files_with_cgo.extend(cgo_files.iter().cloned());
        let has_cgo = !build_pkg.cgo_files.is_empty();
        // Plain package stays production-only. Test files go on `P [P.test]`.
        let compiled = go_files_with_cgo.clone();
        let ignored = abs_join(&build_pkg.dir, &build_pkg.ignored_go_files);
        // Imports already extracted during import_dir (header scan) — do not
        // re-read sources.
        let imports = &build_pkg.imports;

        let mut import_list: Vec<(String, String)> = Vec::new();
        let mut direct_ids: Vec<String> = Vec::new();
        for import_path in imports {
            if import_path == "C" {
                // Pure-cgo packages still appear in Imports; skip like go/packages.
                continue;
            }
            if import_path == "unsafe" {
                import_list.push((import_path.clone(), "unsafe".into()));
                direct_ids.push("unsafe".into());
                ensure_unsafe(&mut packages, &mut seen);
                continue;
            }
            let dep = resolver.resolve(import_path, module.standard)?;
            if module.main {
                dep.1.check_direct(import_path)?;
            }
            let dep_id = dep.1.pkg_id.clone();
            import_list.push((import_path.clone(), dep_id.clone()));
            direct_ids.push(dep_id.clone());

            if (is_root || cfg.need_deps) && !seen.contains(&dep_id) {
                if seen.insert(dep_id.clone()) {
                    queue.push_back((dep_id, dep.0.clone(), dep.1.clone(), false));
                }
            }
        }
        import_list.sort_by(|a, b| a.0.cmp(&b.0));
        import_list.dedup_by(|a, b| a.0 == b.0);
        // cgo translation imports "runtime/cgo" and "syscall" from the
        // generated `_cgo_gotypes.go` (cmd/go `load.PackagesAndErrors`:
        // `addImport`, with `cgoExclude` / `cgoSyscallExclude`). go list
        // synthesizes Deps entries for both (Imports only under `-compiled`).
        // Without `syscall` a cgo package that does not reach it some other
        // way was ill-typed (`undefined: syscall`) and every typed linter
        // skipped it.
        //
        // Every implicit import below reaches Deps only, and `P [P.test]`
        // inherits them: cmd/go builds `ptest.Internal.Imports` as the test
        // imports followed by `p.Internal.Imports`, which already holds them.
        let mut implicit: Vec<&str> = Vec::new();
        if has_cgo {
            if !(module.standard && pkg_path == "runtime/cgo") {
                implicit.push("runtime/cgo");
            }
            if !(module.standard
                && matches!(
                    pkg_path.as_str(),
                    "runtime/cgo" | "runtime/race" | "runtime/msan" | "runtime/asan"
                ))
            {
                implicit.push("syscall");
            }
        }
        // The linker's implicit dependencies of a command (`p.Name == "main"`
        // in `load.PackagesAndErrors`, `addImport(dep, false)` for each of
        // `LinkerDeps`): `runtime` always, plus `runtime/cgo` / `math` when
        // the target needs them. A `package main` that imports nothing — or
        // nothing that reaches `runtime` — had a Deps list missing the whole
        // runtime closure. The `P [P.test]` copy keeps them (`ForceLibrary`
        // only stops cmd/go from adding them again), so they ride along with
        // `implicit_ids` below; the external test package is not `main`.
        if build_pkg.name == "main" {
            match linker_deps {
                Ok(deps) => implicit.extend(deps.iter().copied()),
                // `go list -e` sets this as the package's Error and lists no
                // Deps for it; the message is cmd/go's to render.
                Err(what) => {
                    return Err(Bail::new(
                        BailReason::ExternalLinkWithoutCgo,
                        format!("{pkg_path}: {what} requires external (cgo) linking, but cgo is not enabled"),
                    ))
                }
            }
        }
        let mut implicit_ids: Vec<String> = Vec::new();
        for dep in implicit {
            if let Ok(resolved) = resolver.resolve(dep, false) {
                let dep_id = resolved.1.pkg_id.clone();
                if implicit_ids.contains(&dep_id) {
                    continue;
                }
                // Deps only — do not add to import_list / Imports map.
                implicit_ids.push(dep_id.clone());
                if (is_root || cfg.need_deps) && seen.insert(dep_id.clone()) {
                    queue.push_back((dep_id, resolved.0.clone(), resolved.1.clone(), false));
                }
            }
        }
        direct_ids.extend(implicit_ids.iter().cloned());
        direct_ids.sort();
        direct_ids.dedup();
        direct_imports.insert(pkg_path.clone(), direct_ids);

        let list_mod = if module.standard {
            None
        } else {
            Some(to_list_module(&module))
        };

        // `//go:embed` resolution, which is where `go list -e` gets the error
        // golangci-lint reports as `typecheck`. The three variants each resolve
        // their own pattern set, and `ptest` inherits the production error when
        // there is one (`if ptest.Error == nil { ptest.Error = ptestErr }`).
        //
        // Without `-export`, and with no embed field in `-json=`, `go list`
        // sets `PackageOpts.SuppressEmbedFiles`: the production patterns are
        // not resolved, so they have no files and no error. The test variants'
        // are resolved below whatever the options (`TestPackagesAndErrors`).
        let (prod_patterns, mut prod_files, mut prod_embed_error) =
            resolve_embeds(&build_pkg.dir, &build_pkg.embed_patterns, src_dir);
        if !cfg.upstream_export_data {
            prod_files.clear();
            prod_embed_error = None;
        }
        // Of the loader's checks the last one: it stands where no other does.
        let prod_load_error = prod_embed_error.or_else(|| {
            let (language, files) = build_pkg.misplaced_sources.as_ref().filter(|_| !module.standard)?;
            Some(ListError {
                pos: String::new(),
                msg: format!(
                    "{language} source files not allowed when not using cgo or SWIG: {}",
                    files.join(" ")
                ),
                from_build: false,
            })
        });
        // An invalid `//go:debug` fails the *build* action, which `go list`
        // only reaches for a package that loaded cleanly (`if p.Error != nil
        // { return nil, p.Error }` comes first). Each test variant is built
        // on its own, so it gets its own error rather than this one.
        let prod_error = prod_load_error.clone().or_else(|| {
            godebug.error(
                GodebugCheck::checks(is_root, &module),
                &build_pkg.debug_directives,
                &build_pkg.dir,
                src_dir,
                &pkg_path,
            )
        })
        .or_else(|| body_error(&build_pkg.go_files, Variant::Internal, &pkg_path));

        packages.insert(
            pkg_path.clone(),
            ListPackage {
                id: pkg_path.clone(),
                name: build_pkg.name.clone(),
                pkg_path: pkg_path.clone(),
                dir: build_pkg.dir.clone(),
                go_files: go_files_with_cgo.clone(),
                compiled_go_files: compiled,
                ignored_files: ignored.clone(),
                imports: import_list,
                deps: Vec::new(), // filled below
                module: list_mod.clone(),
                standard: module.standard,
                dep_only: !is_root,
                for_test: String::new(),
                has_cgo,
                uses_swig: build_pkg.uses_swig,
                cgo_files: cgo_files.clone(),
                embed_patterns: prod_patterns.clone(),
                embed_files: prod_files.clone(),
                errors: prod_error.clone().into_iter().collect(),
            },
        );

        // `-test` variants matching `cmd/go list -test` / go/packages IDs:
        //   P [P.test]       — internal tests (prod + *_test.go, same package)
        //   P_test [P.test]  — external tests (package P_test)
        //   P.test           — synthetic testmain (stub; no generated source)
        if cfg.tests && is_root {
            let has_internal = !build_pkg.test_go_files.is_empty();
            let has_external = !build_pkg.xtest_go_files.is_empty();
            if has_internal || has_external {
                let test_bin = format!("{pkg_path}.test");
                let internal_id = format!("{pkg_path} [{test_bin}]");
                let mut variant_ids_for_testmain: Vec<String> = Vec::new();
                // cmd/go builds `P [P.test]` when there are internal test
                // files *or the package is a command* (`len(p.TestGoFiles) >
                // 0 || p.Name == "main"` in `TestPackagesFor`): a `package
                // main` with only `package main_test` files — or a directory
                // of those alone — still gets one, and testmain links it in
                // place of plain `P`.
                let has_ptest = has_internal || build_pkg.name == "main";

                if has_ptest {
                    // The test files join `GoFiles`, and go/packages puts
                    // `CgoFiles` after those: an error without a position is
                    // shown on the first file.
                    let mut internal_files = go_files.clone();
                    internal_files.extend(abs_join(&build_pkg.dir, &build_pkg.test_go_files));
                    internal_files.extend(cgo_files.iter().cloned());
                    let mut internal_imps = build_pkg.imports.clone();
                    for imp in &build_pkg.test_imports {
                        if !internal_imps.iter().any(|i| i == imp) {
                            internal_imps.push(imp.clone());
                        }
                    }
                    let (pairs, directs) = resolve_import_paths(
                        &internal_imps,
                        resolver,
                        module.standard,
                        cfg.need_deps,
                        &mut packages,
                        &mut seen,
                        &mut queue,
                        None,
                    )?;
                    let (_, test_files, test_error) = resolve_embeds(
                        &build_pkg.dir,
                        &build_pkg.test_embed_patterns,
                        src_dir,
                    );
                    let mut ptest_files = prod_files.clone();
                    ptest_files.extend(test_files);
                    let mut directs = directs;
                    directs.extend(implicit_ids.iter().cloned());
                    directs.sort();
                    directs.dedup();
                    direct_imports.insert(internal_id.clone(), directs);
                    packages.insert(
                        internal_id.clone(),
                        ListPackage {
                            id: internal_id.clone(),
                            name: build_pkg.name.clone(),
                            pkg_path: pkg_path.clone(),
                            dir: build_pkg.dir.clone(),
                            go_files: internal_files.clone(),
                            compiled_go_files: internal_files,
                            // `go list -test` reports the *same*
                            // IgnoredGoFiles on `P [P.test]` as on `P` — the
                            // build constraints that excluded a file do not
                            // change because test files joined the package.
                            // Emptying it here hid every analyzer that asks
                            // whether the package has source it cannot see:
                            // modernize's `atomictypes` refuses to rewrite a
                            // package-level var or a field when it does, and
                            // any package with tests looked to guff as though
                            // it had nothing excluded.
                            //
                            // The external test package is different, and
                            // stays empty: `go list` reports no
                            // IgnoredGoFiles for `P_test [P.test]`.
                            ignored_files: ignored.clone(),
                            imports: pairs,
                            deps: Vec::new(),
                            module: list_mod.clone(),
                            standard: module.standard,
                            dep_only: false,
                            for_test: pkg_path.clone(),
                            has_cgo,
                            uses_swig: false,
                            cgo_files: cgo_files.clone(),
                            // `*ptest = *p` copies EmbedPatterns verbatim; only
                            // the file list gains the test patterns' output.
                            embed_patterns: prod_patterns.clone(),
                            embed_files: ptest_files,
                            // `ptest.Internal.Build.Directives` is the
                            // production list followed by `TestDirectives`.
                            errors: prod_load_error
                                .clone()
                                .or(test_error)
                                .or_else(|| {
                                    let mut dirs = build_pkg.debug_directives.clone();
                                    dirs.extend(build_pkg.test_debug_directives.iter().cloned());
                                    godebug.error(true, &dirs, &build_pkg.dir, src_dir, &internal_id)
                                })
                                .or_else(|| {
                                    let mut files = build_pkg.go_files.clone();
                                    files.extend(build_pkg.test_go_files.iter().cloned());
                                    body_error(&files, Variant::Internal, &internal_id)
                                })
                                .into_iter()
                                .collect(),
                        },
                    );
                    response.roots.push(internal_id.clone());
                    // testmain imports `ptest` only when it has files
                    // (`len(ptest.GoFiles)+len(ptest.CgoFiles) > 0`).
                    if has_internal || !go_files_with_cgo.is_empty() {
                        variant_ids_for_testmain.push(internal_id.clone());
                    }
                }

                if has_external {
                    let xtest_id = format!("{pkg_path}_test [{test_bin}]");
                    let xtest_files = abs_join(&build_pkg.dir, &build_pkg.xtest_go_files);
                    // Import of P resolves to the internal test variant when
                    // present (same as cmd/go); otherwise the plain package.
                    let p_target = if has_ptest {
                        internal_id.clone()
                    } else {
                        pkg_path.clone()
                    };
                    let rewrite = [(pkg_path.as_str(), p_target.as_str())];
                    let (mut pairs, mut directs) = resolve_import_paths(
                        &build_pkg.xtest_imports,
                        resolver,
                        false,
                        cfg.need_deps,
                        &mut packages,
                        &mut seen,
                        &mut queue,
                        Some(&rewrite),
                    )?;
                    // No implicit import of the package under test: `go list
                    // -test` gives `P_test [P.test]` exactly the imports its
                    // sources name. Adding `P` when they did not made
                    // `GUFF_NATIVE_LIST=verify` differ on every such package
                    // (and on every test-only one, whose `P` has no files).
                    pairs.sort_by(|a, b| a.0.cmp(&b.0));
                    pairs.dedup_by(|a, b| a.0 == b.0);
                    directs.sort();
                    directs.dedup();
                    let (_, xtest_embed_files, xtest_error) = resolve_embeds(
                        &build_pkg.dir,
                        &build_pkg.xtest_embed_patterns,
                        src_dir,
                    );
                    direct_imports.insert(xtest_id.clone(), directs);
                    packages.insert(
                        xtest_id.clone(),
                        ListPackage {
                            id: xtest_id.clone(),
                            name: format!("{}_test", build_pkg.name),
                            pkg_path: format!("{pkg_path}_test"),
                            dir: build_pkg.dir.clone(),
                            go_files: xtest_files.clone(),
                            compiled_go_files: xtest_files,
                            ignored_files: Vec::new(),
                            imports: pairs,
                            deps: Vec::new(),
                            module: list_mod.clone(),
                            standard: false,
                            dep_only: false,
                            for_test: pkg_path.clone(),
                            has_cgo: false,
                            uses_swig: false,
                            cgo_files: Vec::new(),
                            // `pxtest` is built fresh: no EmbedPatterns, only
                            // XTestEmbedFiles and its own error.
                            embed_patterns: Vec::new(),
                            embed_files: xtest_embed_files,
                            errors: xtest_error
                                .or_else(|| {
                                    godebug.error(
                                        true,
                                        &build_pkg.xtest_debug_directives,
                                        &build_pkg.dir,
                                        src_dir,
                                        &xtest_id,
                                    )
                                })
                                .or_else(|| {
                                    body_error(
                                        &build_pkg.xtest_go_files,
                                        Variant::External,
                                        &xtest_id,
                                    )
                                })
                                .into_iter()
                                .collect(),
                        },
                    );
                    response.roots.push(xtest_id.clone());
                    variant_ids_for_testmain.push(xtest_id);
                }

                // Synthetic testmain. cmd/go emits a generated file under
                // GOCACHE; we stub an empty package so roots match. Analysis
                // skips empty compiled_go_files; verify ignores file diffs.
                if seen.insert(test_bin.clone()) {
                    let mut tm_imports: Vec<(String, String)> = Vec::new();
                    let mut tm_direct: Vec<String> = Vec::new();
                    for vid in &variant_ids_for_testmain {
                        // testmain imports variants by their IDs.
                        tm_imports.push((vid.clone(), vid.clone()));
                        tm_direct.push(vid.clone());
                    }
                    // xtest-only: testmain also imports the plain package —
                    // but only when it has files (`len(ptest.GoFiles) +
                    // len(ptest.CgoFiles) > 0` in cmd/go's TestPackagesFor).
                    // A directory of `package P_test` files alone links no `P`.
                    if !has_ptest && !go_files_with_cgo.is_empty() {
                        tm_imports.push((pkg_path.clone(), pkg_path.clone()));
                        tm_direct.push(pkg_path.clone());
                    }
                    // `TestMainDeps` plus the linker's implicit deps of the
                    // test binary (`LinkerDeps(ld, p)` in load/test.go, for
                    // every package under test, `main` or not). They join
                    // pmain's Deps, never its Imports.
                    let tm_linker: &[&str] = match linker_deps {
                        Ok(deps) => deps,
                        Err(what) => {
                            return Err(Bail::new(
                                BailReason::ExternalLinkWithoutCgo,
                                format!("{test_bin}: {what} requires external (cgo) linking, but cgo is not enabled"),
                            ))
                        }
                    };
                    for dep in tm_linker {
                        if let Ok(resolved) = resolver.resolve(dep, false) {
                            let dep_id = resolved.1.pkg_id.clone();
                            tm_direct.push(dep_id.clone());
                            if cfg.need_deps && seen.insert(dep_id.clone()) {
                                queue.push_back((dep_id, resolved.0.clone(), resolved.1.clone(), false));
                            }
                        }
                    }
                    for std in ["testing", "os", "reflect", "testing/internal/testdeps"] {
                        if let Ok(resolved) = resolver.resolve(std, false) {
                            let dep_id = resolved.1.pkg_id.clone();
                            tm_imports.push((std.to_string(), dep_id.clone()));
                            tm_direct.push(dep_id.clone());
                            if cfg.need_deps && seen.insert(dep_id.clone()) {
                                queue.push_back((dep_id, resolved.0.clone(), resolved.1.clone(), false));
                            }
                        }
                    }
                    tm_imports.sort_by(|a, b| a.0.cmp(&b.0));
                    tm_direct.sort();
                    tm_direct.dedup();
                    direct_imports.insert(test_bin.clone(), tm_direct);
                    packages.insert(
                        test_bin.clone(),
                        ListPackage {
                            id: test_bin.clone(),
                            name: "main".into(),
                            pkg_path: test_bin.clone(),
                            dir: build_pkg.dir.clone(),
                            go_files: Vec::new(),
                            compiled_go_files: Vec::new(),
                            ignored_files: Vec::new(),
                            imports: tm_imports,
                            deps: Vec::new(),
                            module: list_mod,
                            standard: false,
                            dep_only: false,
                            for_test: String::new(),
                            has_cgo: false,
                            uses_swig: false,
                            cgo_files: Vec::new(),
                            embed_patterns: Vec::new(),
                            embed_files: Vec::new(),
                            errors: Vec::new(),
                        },
                    );
                    response.roots.push(test_bin);
                }
            }
        }

        if is_root {
            response.roots.push(pkg_path);
        }
        Ok(())
}

/// Emit `Q [P.test]` for dependencies that import the package under test.
///
/// cmd/go recompiles any non-stdlib package in the test binary's link set that
/// imports `P` (or another for-test variant) so it sees `P [P.test]`. Those
/// packages are DepOnly and carry `ForTest=P`.
///
/// Most packages under test are imported by nothing their test binary links,
/// so each `P` starts from its importers: the packages that reach `P` through
/// their imports are walked first, and the walk down from the tests stays
/// inside that set. It misses nothing, because every package on a path from
/// the tests to an importer of `P` reaches `P` as well. (Standard packages are
/// left out of the graph: they are never recompiled, and import only each
/// other.) One `P` never reads what another one adds, so they run in parallel.
fn emit_fortest_dep_variants(
    packages: &mut FxHashMap<String, ListPackage>,
    direct_imports: &mut FxHashMap<String, Vec<String>>,
) {
    // Primary test packages: ForTest set, not DepOnly (P [P.test] / P_test [P.test]).
    let mut by_fortest: FxHashMap<&str, Vec<&str>> = FxHashMap::default();
    for pkg in packages.values() {
        if !pkg.for_test.is_empty() && !pkg.dep_only {
            by_fortest.entry(&pkg.for_test).or_default().push(&pkg.id);
        }
    }
    // Only when an internal test variant exists does cmd/go recompile
    // dependents against `P [P.test]`. Xtest-only links plain `P`.
    by_fortest.retain(|p, _| packages.contains_key(&format!("{p} [{p}.test]")));
    if by_fortest.is_empty() {
        return;
    }

    let graph = RecompileGraph::new(packages, direct_imports, by_fortest.keys().copied());
    let by_fortest: Vec<(&str, Vec<&str>)> = by_fortest.into_iter().collect();
    let rebuilt: Vec<Vec<(ListPackage, Vec<String>)>> = by_fortest
        .par_iter()
        .map_init(
            || vec![Mark::Unseen; graph.names.len()],
            |marks, (p, primary_ids)| {
                fortest_packages(p, primary_ids, &graph, marks, packages, direct_imports)
            },
        )
        .collect();
    for (pkg, directs) in rebuilt.into_iter().flatten() {
        direct_imports.insert(pkg.id.clone(), directs);
        packages.insert(pkg.id.clone(), pkg);
    }
}

/// The packages `cmd/go` may recompile for a test binary (non-stdlib, not
/// themselves a test variant) and the packages under test, with the imports
/// between them. The testmains are in it too, and harmless: nothing links one.
/// They are not left out by name, because a directory may be called `x.test`.
struct RecompileGraph<'a> {
    names: Vec<&'a str>,
    index: FxHashMap<&'a str, u32>,
    /// Who imports a node, by import path or by resolved id.
    importers: Vec<Vec<u32>>,
    /// What a node links directly.
    directs: Vec<Vec<u32>>,
}

/// How far the walks for one package under test got with a node.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Unseen,
    /// Reaches the package under test.
    Importer,
    /// ... and is linked into its test binary.
    Linked,
}

impl<'a> RecompileGraph<'a> {
    fn new(
        packages: &'a FxHashMap<String, ListPackage>,
        direct_imports: &'a FxHashMap<String, Vec<String>>,
        under_test: impl Iterator<Item = &'a str>,
    ) -> Self {
        let mut names: Vec<&str> = packages
            .iter()
            .filter(|(id, pkg)| !pkg.standard && !id.contains(' '))
            .map(|(id, _)| id.as_str())
            .collect();
        let recompilable = names.len();
        let mut index: FxHashMap<&str, u32> =
            names.iter().enumerate().map(|(i, id)| (*id, i as u32)).collect();
        for p in under_test {
            index.entry(p).or_insert_with(|| {
                names.push(p);
                names.len() as u32 - 1
            });
        }

        let mut importers: Vec<Vec<u32>> = vec![Vec::new(); names.len()];
        let mut directs: Vec<Vec<u32>> = vec![Vec::new(); names.len()];
        for (q, id) in names[..recompilable].iter().enumerate() {
            for (src, dep) in &packages[*id].imports {
                let by_path = index.get(src.as_str());
                let by_id = index.get(plain_package_id(dep));
                for target in by_path.into_iter().chain(by_id.filter(|t| Some(*t) != by_path)) {
                    importers[*target as usize].push(q as u32);
                }
            }
            directs[q] = direct_imports
                .get(*id)
                .into_iter()
                .flatten()
                .filter_map(|dep| index.get(plain_package_id(dep)).copied())
                .collect();
        }
        Self { names, index, importers, directs }
    }
}

/// The packages of `P`'s test binary whose imports change: the test packages
/// themselves and a new `Q [P.test]` for every importer of `P` it links, each
/// with its rebuilt direct imports. `marks` is all `Unseen` on entry and exit.
fn fortest_packages(
    p: &str,
    primary_ids: &[&str],
    graph: &RecompileGraph,
    marks: &mut [Mark],
    packages: &FxHashMap<String, ListPackage>,
    direct_imports: &FxHashMap<String, Vec<String>>,
) -> Vec<(ListPackage, Vec<String>)> {
    let test_bin = format!("{p}.test");
    let under_test = graph.index[p];

    // Everything that reaches `P`, `P` included.
    let mut reaching: Vec<u32> = vec![under_test];
    marks[under_test as usize] = Mark::Importer;
    let mut next = 0;
    while let Some(&node) = reaching.get(next) {
        next += 1;
        for &q in &graph.importers[node as usize] {
            if marks[q as usize] == Mark::Unseen {
                marks[q as usize] = Mark::Importer;
                reaching.push(q);
            }
        }
    }

    // The part of it the test packages and the testmain link.
    let mut linked: Vec<u32> = Vec::new();
    if reaching.len() > 1 {
        let link = |node: u32, marks: &mut [Mark], linked: &mut Vec<u32>| {
            if marks[node as usize] == Mark::Importer {
                marks[node as usize] = Mark::Linked;
                linked.push(node);
            }
        };
        for id in primary_ids.iter().copied().chain([test_bin.as_str()]) {
            for dep in direct_imports.get(id).into_iter().flatten() {
                // A dep with a variant's id is another of `primary_ids`, and
                // is not in the graph: `P_test [P.test]` is not a package
                // that lives in a directory `P_test`.
                if let Some(&node) = graph.index.get(dep.as_str()) {
                    link(node, marks, &mut linked);
                }
            }
        }
        let mut next = 0;
        while let Some(&node) = linked.get(next) {
            next += 1;
            for &dep in &graph.directs[node as usize] {
                link(dep, marks, &mut linked);
            }
        }
    }
    for node in reaching {
        marks[node as usize] = Mark::Unseen;
    }

    // plain import path → variant id for this test binary
    let mut var_map: FxHashMap<&str, String> = FxHashMap::default();
    var_map.insert(p, format!("{p} [{test_bin}]"));
    for &node in linked.iter().filter(|n| **n != under_test) {
        let q = graph.names[node as usize];
        var_map.insert(q, format!("{q} [{test_bin}]"));
    }

    let rebuild = |id: &str, mut pkg: ListPackage| {
        let implicit = implicit_directs(direct_imports.get(id), &pkg.imports);
        remap_imports_with_var_map(&mut pkg.imports, &var_map);
        let mut directs: Vec<String> = pkg.imports.iter().map(|(_, id)| id.clone()).collect();
        directs.extend(implicit);
        (pkg, directs)
    };
    let mut out: Vec<(ListPackage, Vec<String>)> =
        primary_ids.iter().map(|id| rebuild(id, packages[*id].clone())).collect();
    for (q, q_var) in &var_map {
        // `P`'s own variant is a primary, and so is the `P_test [P.test]` that
        // a dependency named `P_test` would be given.
        if packages.contains_key(q_var) {
            continue;
        }
        let mut pkg = packages[*q].clone();
        pkg.id = q_var.clone();
        pkg.pkg_path = q.to_string();
        pkg.for_test = p.to_string();
        pkg.dep_only = true;
        // It is built once more, and fails under its own name.
        for e in pkg.errors.iter_mut().filter(|e| e.from_build) {
            if let Some(rest) = e.msg.strip_prefix(&format!("# {q}\n")) {
                e.msg = format!("# {q_var}\n{rest}");
            }
        }
        out.push(rebuild(q, pkg));
    }
    out
}

/// The direct deps of a package that no import names: cgo's `runtime/cgo` /
/// `syscall` and the linker's deps of a command. They are Deps-only, so a
/// rebuild of the direct list from `imports` has to carry them over — the
/// `[P.test]` remap used to drop them, and `P [P.test]` of a cgo package or
/// of a `package main` lost `syscall` / the `runtime` closure. They are
/// standard-library packages, so the remap itself never applies to them.
fn implicit_directs(directs: Option<&Vec<String>>, imports: &[(String, String)]) -> Vec<String> {
    let Some(directs) = directs else {
        return Vec::new();
    };
    directs
        .iter()
        .filter(|d| !imports.iter().any(|(_, id)| id == *d))
        .cloned()
        .collect()
}

fn plain_package_id(id: &str) -> &str {
    id.split_once(' ').map_or(id, |(plain, _)| plain)
}

fn remap_imports_with_var_map(
    imports: &mut Vec<(String, String)>,
    var_map: &FxHashMap<&str, String>,
) {
    for (src, id) in imports.iter_mut() {
        if let Some(v) = var_map.get(src.as_str()) {
            *id = v.clone();
            continue;
        }
        if let Some(v) = var_map.get(plain_package_id(id)) {
            *id = v.clone();
        }
    }
}

/// `-mod=<mode>` is listed natively only where it changes nothing: `vendor`
/// when this lister already resolves from `vendor/`, and `readonly` where
/// there is no `vendor/` directory (cmd/go's default there). `-mod=mod` may
/// rewrite go.mod, and in a workspace is an error; `-mod=vendor` without a
/// vendor index and `-mod=readonly` next to one pick a different copy of the
/// dependencies (or fail) — `go list` answers those. `root` is the directory
/// of `go.work`, or of the one module.
fn check_mod_flag(mod_flag: Option<&str>, root: &Path, vendored: bool) -> Result<(), Bail> {
    let same_as_default = match mod_flag {
        None => true,
        Some("vendor") => vendored,
        Some("readonly") => !vendored && !root.join("vendor").exists(),
        Some(_) => false,
    };
    if same_as_default {
        Ok(())
    } else {
        Err(Bail::new(
            BailReason::UnsupportedBuildFlags,
            format!("-mod={} differs from the default here", mod_flag.unwrap_or("")),
        ))
    }
}

fn check_bail_preconditions(cfg: &ListConfig, patterns: &[String]) -> Result<(), Bail> {
    let _ = cfg;
    for pattern in patterns {
        if !pattern_supported(pattern) {
            return Err(Bail::new(
                BailReason::UnsupportedPattern,
                format!("unsupported pattern {pattern:?}"),
            ));
        }
    }
    Ok(())
}

fn pattern_supported(pattern: &str) -> bool {
    // `go list a.go b.go` (`load.GoFilesPackage`): named files make one
    // synthesized `command-line-arguments` package from exactly those files
    // (build constraints ignored, `_test.go` turned into its test variant),
    // and mixing them with a directory is `named files must be .go files`.
    // Nothing here builds such a package — `resolve_pattern_dir` would take
    // `./a.go` for a directory, list nothing and lint nothing — so `go list`
    // answers. Its suffix check is `strings.HasSuffix(arg, ".go")`, the same
    // one used here, so a directory named `x.go` bails too, as it should.
    if pattern.ends_with(".go") {
        return false;
    }
    if pattern.is_empty() || pattern == "." || pattern == "./..." || pattern == "..." {
        return true;
    }
    if pattern.starts_with("./") || Path::new(verbatim_stripped(pattern)).is_absolute() {
        return true;
    }
    // Main-module import paths are checked later once go.mod is known; here we
    // only reject clearly-unsupported forms (std patterns like "std", "cmd",
    // "all", and bare non-path tokens with spaces).
    if pattern.contains(' ') || pattern == "all" || pattern == "std" || pattern == "cmd" {
        return false;
    }
    true
}

/// `modload`'s `godebug` checks, which run before any package is loaded:
/// one bad entry makes `go list` exit 1 with `go: error loading go.mod:` (or
/// `go.work:`), and golangci-lint's whole run fails with exit 3.
///
/// Nothing is phrased here. A rejected entry — or one this cannot judge,
/// because the toolchain's table did not read — bails, and `go list`
/// produces the error itself.
///
/// In workspace mode `CheckGodebug` runs on `go.work`'s entries only, but
/// every `use`d module's `go.mod` is still parsed, so its entries must at
/// least be well-formed.
fn check_mod_godebugs(goroot: &Path, goroot_ver: &str, workspace: &Workspace) -> Result<(), Bail> {
    let module_entries = || workspace.modules.iter().flat_map(|m| m.mod_file.godebugs.iter());
    if workspace.godebugs.is_empty() && module_entries().next().is_none() {
        return Ok(());
    }
    let bail = |entry: &str| Err(Bail::new(BailReason::InvalidGodebug, format!("godebug {entry}")));
    if let Some(entry) = module_entries().find(|e| crate::godebug::mod_entry_syntax(e).is_none()) {
        return bail(entry);
    }
    let table = crate::godebug::GodebugTable::load(goroot, goroot_ver);
    match workspace
        .godebugs
        .iter()
        .find(|e| table.as_ref().is_none_or(|t| !t.accepts_mod_entry(e)))
    {
        None => Ok(()),
        Some(entry) => bail(entry),
    }
}

fn check_mod_file(mod_file: &ModFile) -> Result<(), Bail> {
    // `exclude` / `retract` do not block listing: requires already reflect the
    // selected versions, and go list succeeds with them present.
    let _ = (mod_file.has_exclude, mod_file.has_retract);
    let ver = mod_file.go_version.as_deref().unwrap_or("1.16");
    if go_version_less(ver, "1.17") {
        return Err(Bail::new(
            BailReason::GoVersionTooOld,
            format!("go {ver} < 1.17"),
        ));
    }
    Ok(())
}

/// Compares Go minor versions like `1.22` / `1.22.3`.
pub(crate) fn go_version_less(a: &str, b: &str) -> bool {
    parse_go_minor(a) < parse_go_minor(b)
}

fn parse_go_minor(v: &str) -> (u32, u32) {
    let mut parts = v.trim().split('.');
    let major = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let minor = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    (major, minor)
}

fn package_identity(dir: &Path, workspace: &Workspace) -> Result<(String, ResolvedModule), Bail> {
    let wm = workspace.module_containing(dir).ok_or_else(|| {
        Bail::new(
            BailReason::UnsupportedPattern,
            format!("{} is outside all workspace modules", dir.display()),
        )
    })?;
    let rel = dir.strip_prefix(&wm.dir).map_err(|_| {
        Bail::new(
            BailReason::UnsupportedPattern,
            format!("{} is outside module root", dir.display()),
        )
    })?;
    let rel = rel.to_string_lossy().replace('\\', "/");
    let pkg_path = if rel.is_empty() {
        wm.mod_file.module_path.clone()
    } else {
        format!("{}/{}", wm.mod_file.module_path, rel.trim_matches('/'))
    };
    Ok((
        pkg_path.clone(),
        ResolvedModule {
            path: wm.mod_file.module_path.clone(),
            version: String::new(),
            dir: wm.dir.clone(),
            go_mod: wm.dir.join("go.mod"),
            main: true,
            indirect: false,
            go_version: wm.mod_file.go_version.clone().unwrap_or_default(),
            standard: false,
            pkg_id: pkg_path,
            implicit: false,
        },
    ))
}

fn to_list_module(m: &ResolvedModule) -> ListModule {
    ListModule {
        path: m.path.clone(),
        version: m.version.clone(),
        main: m.main,
        indirect: m.indirect,
        dir: m.dir.clone(),
        go_mod: m.go_mod.clone(),
        go_version: m.go_version.clone(),
    }
}

fn ensure_unsafe(packages: &mut FxHashMap<String, ListPackage>, seen: &mut FxHashSet<String>) {
    if !seen.insert("unsafe".into()) {
        return;
    }
    packages.insert(
        "unsafe".into(),
        ListPackage {
            id: "unsafe".into(),
            name: "unsafe".into(),
            pkg_path: "unsafe".into(),
            dir: PathBuf::new(),
            go_files: Vec::new(),
            compiled_go_files: Vec::new(),
            ignored_files: Vec::new(),
            imports: Vec::new(),
            deps: Vec::new(),
            module: None,
            standard: true,
            dep_only: true,
            for_test: String::new(),
            has_cgo: false,
            uses_swig: false,
            cgo_files: Vec::new(),
            embed_patterns: Vec::new(),
            embed_files: Vec::new(),
            errors: Vec::new(),
        },
    );
}

/// Resolve import paths, optionally rewriting source→id pairs.
///
/// `rewrite` maps source import path → already-known package id (used so
/// external tests import `P [P.test]` instead of plain `P`).
fn resolve_import_paths(
    imports: &[String],
    resolver: &Resolver<'_>,
    from_stdlib: bool,
    need_deps: bool,
    packages: &mut FxHashMap<String, ListPackage>,
    seen: &mut FxHashSet<String>,
    queue: &mut VecDeque<(String, PathBuf, ResolvedModule, bool)>,
    rewrite: Option<&[(&str, &str)]>,
) -> Result<(Vec<(String, String)>, Vec<String>), Bail> {
    let mut import_list: Vec<(String, String)> = Vec::new();
    let mut direct_ids: Vec<String> = Vec::new();
    for import_path in imports {
        if import_path == "C" {
            continue;
        }
        if let Some(pairs) = rewrite {
            if let Some((_, target)) = pairs.iter().find(|(src, _)| *src == import_path) {
                import_list.push((import_path.clone(), (*target).to_string()));
                direct_ids.push((*target).to_string());
                continue;
            }
        }
        if import_path == "unsafe" {
            import_list.push((import_path.clone(), "unsafe".into()));
            direct_ids.push("unsafe".into());
            ensure_unsafe(packages, seen);
            continue;
        }
        let resolved = resolver.resolve(import_path, from_stdlib)?;
        // The files of a root, which is a main module's.
        resolved.1.check_direct(import_path)?;
        let dep_id = resolved.1.pkg_id.clone();
        import_list.push((import_path.clone(), dep_id.clone()));
        direct_ids.push(dep_id.clone());
        if need_deps && seen.insert(dep_id.clone()) {
            queue.push_back((dep_id, resolved.0.clone(), resolved.1.clone(), false));
        }
    }
    import_list.sort_by(|a, b| a.0.cmp(&b.0));
    import_list.dedup_by(|a, b| a.0 == b.0);
    direct_ids.sort();
    direct_ids.dedup();
    Ok((import_list, direct_ids))
}

fn expand_patterns(
    ctxt: &Context,
    src_dir: &Path,
    module_root: &Path,
    mod_file: &ModFile,
    workspace: &Workspace,
    patterns: &[String],
) -> Result<(Vec<PathBuf>, FxHashSet<PathBuf>), Bail> {
    // Directories named without `...`: one with no buildable file is still
    // a root of `go list`, unlike one a walk reached.
    let mut named = FxHashSet::default();
    let patterns = if patterns.is_empty() {
        vec![".".to_string()]
    } else {
        patterns.to_vec()
    };
    let mut dirs = Vec::new();
    for pattern in &patterns {
        // `./...` is relative to the working directory, like any `./` pattern:
        // run from `backend/svc`, it is that directory's packages, not the
        // module's. Only the bare `...` means everything in the main module.
        if pattern == "./..." {
            walk_packages(ctxt, src_dir, workspace, &mut dirs)?;
            continue;
        }
        if pattern == "..." {
            walk_packages(ctxt, module_root, workspace, &mut dirs)?;
            continue;
        }
        if let Some(prefix) = pattern.strip_suffix("/...") {
            let dir = resolve_pattern_dir(src_dir, module_root, mod_file, prefix)?;
            check_in_main_module(&dir, workspace)?;
            // The walk's rule for names holds for where it starts too, as the
            // pattern spells it: `./_x/...` is nothing, `./...` in `_x` is not.
            let start = guff_build::clean_path(Path::new(prefix));
            if start.file_name().and_then(|s| s.to_str()).is_some_and(is_unmatched_dir_name) {
                continue;
            }
            walk_packages(ctxt, &dir, workspace, &mut dirs)?;
            continue;
        }
        let dir = resolve_pattern_dir(src_dir, module_root, mod_file, pattern)?;
        check_in_main_module(&dir, workspace)?;
        named.insert(dir.clone());
        dirs.push(dir);
    }
    dirs.sort();
    dirs.dedup();
    if dirs.is_empty() {
        return Err(Bail::new(
            BailReason::UnsupportedPattern,
            "no packages matched patterns",
        ));
    }
    Ok((dirs, named))
}

/// A canonicalized Windows path carries the `\\?\` verbatim prefix
/// (slash form after separator normalization: `//?/`). Neither Rust's
/// `is_absolute` nor Go's pattern handling treats the slash form as
/// absolute, so strip the prefix before either sees the pattern.
fn verbatim_stripped(pattern: &str) -> &str {
    pattern
        .strip_prefix(r"\\?\")
        .or_else(|| pattern.strip_prefix("//?/"))
        .or_else(|| pattern.strip_prefix("/?/"))
        .unwrap_or(pattern)
}

fn resolve_pattern_dir(
    src_dir: &Path,
    module_root: &Path,
    mod_file: &ModFile,
    pattern: &str,
) -> Result<PathBuf, Bail> {
    let pattern = verbatim_stripped(pattern);
    if pattern == "." || pattern.is_empty() {
        return Ok(src_dir.to_path_buf());
    }
    let p = Path::new(pattern);
    if pattern.starts_with('.') || p.is_absolute() {
        let dir = if p.is_absolute() {
            p.to_path_buf()
        } else {
            src_dir.join(p)
        };
        // `filepath.Join(base.Cwd(), pattern)`: lexical, no symlink resolved
        // (see `guff_build::wd`).
        let dir = guff_build::clean_path(&dir);
        return match std::fs::metadata(&dir) {
            Ok(_) => Ok(dir),
            Err(e) => Err(Bail::new(BailReason::Io, format!("pattern {pattern}: {e}"))),
        };
    }
    if path_prefix_match(pattern, &mod_file.module_path) {
        if let Some(dir) = module_import_dir_checked(module_root, &mod_file.module_path, pattern) {
            return Ok(dir);
        }
    }
    Err(Bail::new(
        BailReason::UnsupportedPattern,
        format!("pattern {pattern:?} is outside the main module"),
    ))
}

fn module_import_dir_checked(root: &Path, module_path: &str, import_path: &str) -> Option<PathBuf> {
    let dir = guff_build::module_import_dir(root, module_path, import_path)?;
    dir.is_dir().then_some(dir)
}

fn path_prefix_match(import_path: &str, module_path: &str) -> bool {
    import_path == module_path
        || (import_path.starts_with(module_path)
            && import_path.as_bytes().get(module_path.len()) == Some(&b'/'))
}

/// Refuse a directory whose nearest `go.mod` is not a main module's: `go list`
/// says `main module (m) does not contain package m/nested`, or for a pattern
/// `directory prefix nested does not contain main module`.
fn check_in_main_module(dir: &Path, workspace: &Workspace) -> Result<(), Bail> {
    let own = workspace.module_containing(dir).map(|m| m.dir.as_path());
    let nested = dir
        .ancestors()
        .take_while(|d| Some(*d) != own)
        .find(|d| own.is_none() || d.join("go.mod").is_file());
    match nested {
        None => Ok(()),
        Some(_) => Err(Bail::new(
            BailReason::UnsupportedPattern,
            format!("{} is outside the main modules", dir.display()),
        )),
    }
}

/// `search.MatchDirs`: `...` does not descend into a directory with this name.
fn is_unmatched_dir_name(name: &str) -> bool {
    name.starts_with('.') || name.starts_with('_') || name == "testdata"
}

fn walk_packages(
    ctxt: &Context,
    root: &Path,
    workspace: &Workspace,
    out: &mut Vec<PathBuf>,
) -> Result<(), Bail> {
    let _ = ctxt; // build tags applied later in import_dir
    let module = workspace.module_containing(root);
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if let Some(name) = dir.file_name().and_then(|s| s.to_str()) {
            // `go list`'s own rule (`search.MatchPackages`): a directory whose
            // base name starts with `.` or `_`, or is named `testdata`, is not
            // matched by `...`. The `_` half was missing here and in
            // `offline::walk_packages`, so `examples/_templates` — a package
            // `go list ./examples/_templates/` resolves happily when named, and
            // `./...` never reaches — was linted, with nothing upstream to
            // compare against (pyroscope, 3 goconst findings).
            //
            // Not `node_modules`: `go list` has no rule for it, and go.mod's
            // `ignore` directive is there for those who want one.
            if (name == "vendor" || is_unmatched_dir_name(name)) && dir != root {
                continue;
            }
        }
        if let Some(m) = module {
            if dir.strip_prefix(&m.dir).is_ok_and(|rel| m.mod_file.ignores.should_ignore(rel)) {
                continue;
            }
        }
        // Nested modules (their own go.mod) are outside `./...` of the parent,
        // matching `go list` — and often live in go.work as sibling `use`s.
        if dir != root && dir.join("go.mod").is_file() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        // Cheap gate: any `.go` name. Full import_dir (build tags / NoGo) runs
        // once in the main loop — do not scan every directory twice.
        let mut has_go_file = false;
        for entry in entries.flatten() {
            // `fsys.WalkDir` in `modload.matchPackages` does not follow a
            // symlinked directory below the walk root (it warns `ignoring
            // symlink` and moves on), so `./...` never reaches a package
            // through one. `DirEntry::file_type` is the link itself;
            // `Path::is_dir` would follow it.
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push(entry.path());
            } else {
                has_go_file |= entry.file_name().to_string_lossy().ends_with(".go");
            }
        }
        if has_go_file {
            out.push(dir);
        }
    }
    Ok(())
}

fn abs_join(dir: &Path, files: &[String]) -> Vec<PathBuf> {
    files.iter().map(|f| dir.join(f)).collect()
}

fn abs_dir(dir: &Path) -> Result<PathBuf, Bail> {
    // `os.Getwd` / `filepath.Abs`, not `canonicalize`: `go list` reports
    // paths under the logical working directory (see `guff_build::wd`).
    if dir.as_os_str().is_empty() {
        return guff_build::getwd().map_err(|e| Bail::new(BailReason::Io, e.to_string()));
    }
    guff_build::abs_path(dir).map_err(|e| Bail::new(BailReason::Io, e.to_string()))
}

/// For each of `ids`, its transitive imports, sorted, and whether it is among
/// them itself (an import cycle through it, a self-import included).
///
/// The walks run over numbers handed out in name order, so the set of visited
/// ones is a bitmap that reads back sorted.
fn transitive_deps(
    ids: &[String],
    direct: &FxHashMap<String, Vec<String>>,
) -> Vec<(Vec<String>, bool)> {
    let mut names: Vec<&str> = direct
        .iter()
        .flat_map(|(id, deps)| std::iter::once(id).chain(deps))
        .map(String::as_str)
        .filter(|name| *name != "C")
        .collect::<FxHashSet<&str>>()
        .into_iter()
        .collect();
    names.par_sort_unstable();
    let index: FxHashMap<&str, u32> =
        names.iter().enumerate().map(|(i, name)| (*name, i as u32)).collect();
    let edges: Vec<Vec<u32>> = names
        .par_iter()
        .map(|name| {
            let deps = direct.get(*name).into_iter().flatten();
            deps.filter_map(|dep| index.get(dep.as_str()).copied()).collect()
        })
        .collect();

    ids.par_iter()
        .map_init(
            || (vec![0u64; names.len().div_ceil(64)], Vec::<u32>::new()),
            |(seen, stack), id| {
                let Some(&start) = index.get(id.as_str()) else {
                    return (Vec::new(), false);
                };
                let mut cyclic = false;
                let mut count = 0;
                stack.extend(&edges[start as usize]);
                while let Some(dep) = stack.pop() {
                    if dep == start {
                        cyclic = true;
                        continue;
                    }
                    let (word, bit) = (dep as usize / 64, 1u64 << (dep % 64));
                    if seen[word] & bit != 0 {
                        continue;
                    }
                    seen[word] |= bit;
                    count += 1;
                    stack.extend(&edges[dep as usize]);
                }
                let mut out = Vec::with_capacity(count);
                for (word, bits) in seen.iter_mut().enumerate() {
                    while *bits != 0 {
                        out.push(names[word * 64 + bits.trailing_zeros() as usize].to_string());
                        *bits &= *bits - 1;
                    }
                }
                (out, cyclic)
            },
        )
        .collect()
}

/// The `//go:debug` check of `cmd/go`'s build action, with its table read
/// from GOROOT the first time a package has a directive to check.
struct GodebugCheck<'a> {
    goroot: &'a Path,
    goroot_version: &'a str,
    table: std::sync::OnceLock<Option<crate::godebug::GodebugTable>>,
}

impl GodebugCheck<'_> {
    /// Whether a package's directives are checked: pattern roots, and the
    /// dependencies that live in a module without a version (the main module,
    /// a workspace module, a directory `replace`).
    ///
    /// `cmd/go` checks every package it builds, and golangci-lint shows a
    /// dependency's failure on the root that imports it (`could not import P
    /// (-: # P\n…)`, `guff_lint::typecheck`). A versioned or standard package
    /// is left out because its scan may come from the module-metadata cache,
    /// which does not record directives — checking it would report on a cold
    /// run and go quiet on the next. Standard packages carry no `//go:debug`
    /// (go1.27.1), so only a versioned module whose directive the toolchain
    /// refuses is missed.
    fn checks(is_root: bool, module: &ResolvedModule) -> bool {
        is_root || (!module.standard && module.version.is_empty())
    }

    /// The package error for `directives`, if any (`check` from
    /// [`Self::checks`]).
    fn error(
        &self,
        check: bool,
        directives: &[guff_build::Directive],
        dir: &Path,
        src_dir: &Path,
        desc: &str,
    ) -> Option<ListError> {
        if !check || directives.is_empty() {
            return None;
        }
        let table = self
            .table
            .get_or_init(|| crate::godebug::GodebugTable::load(self.goroot, self.goroot_version))
            .as_ref()?;
        // `reportCmd` rewrites the package directory with `base.ShortPath`,
        // which turns the listing directory itself into `.`.
        let msg = table.check_directives(directives, &short_path(dir, src_dir), desc)?;
        // No position: golangci-lint anchors it to line 1 of the first file.
        Some(ListError {
            pos: String::new(),
            msg,
            from_build: true,
        })
    }
}

/// Drop the build errors of the packages whose build is
/// [not reached](crate::build_errors::unreached).
fn withdraw_build_errors(packages: &mut FxHashMap<String, ListPackage>, export: bool) {
    if !packages
        .values()
        .any(|p| p.errors.iter().any(|e| e.from_build))
    {
        return;
    }
    let failed: FxHashSet<String> = packages
        .values()
        // What is imported and has only test files fails to build: `no non-test
        // Go files in p`. Only `-export` builds it. SWIG makes Go files.
        .filter(|p| !p.errors.is_empty() || (export && p.go_files.is_empty() && !p.uses_swig && p.id != "unsafe"))
        .map(|p| p.id.clone())
        .collect();
    for pkg in packages.values_mut() {
        if pkg.errors.iter().any(|e| e.from_build)
            && crate::build_errors::unreached(pkg.deps.iter().map(String::as_str), &failed)
        {
            pkg.errors.retain(|e| !e.from_build);
        }
    }
}

/// `resolveEmbed` plus the position `cmd/go` attaches to its error.
///
/// Returns `(EmbedPatterns, EmbedFiles, Error)`. The error's position is the
/// *first* recorded occurrence of the failing pattern —
/// `setPos(EmbedPatternPos[pattern])` reads `posList[0]` — with the filename
/// put through `base.ShortPath`, which is why `go list` prints `ui/web.go:31:12`
/// and not the absolute path.
fn resolve_embeds(
    dir: &Path,
    patterns: &[guff_build::EmbedPattern],
    src_dir: &Path,
) -> (Vec<String>, Vec<String>, Option<ListError>) {
    if patterns.is_empty() {
        return (Vec::new(), Vec::new(), None);
    }
    let names: Vec<String> = patterns.iter().map(|p| p.pattern.clone()).collect();
    match crate::embed::resolve_embed(dir, &names) {
        Ok(files) => (names, files, None),
        Err(e) => {
            let pos = patterns
                .iter()
                .find(|p| p.pattern == e.pattern)
                .map(|p| {
                    format!(
                        "{}:{}:{}",
                        short_path(&dir.join(&p.file), src_dir),
                        p.line,
                        p.column
                    )
                })
                .unwrap_or_default();
            (
                names,
                Vec::new(),
                Some(ListError {
                    pos,
                    msg: e.text(),
                    from_build: false,
                }),
            )
        }
    }
}

/// `base.ShortPath`: the path relative to the listing directory when that is
/// shorter, else the path itself.
pub fn short_path(path: &Path, base: &Path) -> String {
    let full = path.to_string_lossy().into_owned();
    let Some(rel) = relative_to(path, base) else {
        return full;
    };
    if rel.len() < full.len() {
        rel
    } else {
        full
    }
}

/// `filepath.Rel` for two absolute paths, slash-separated.
fn relative_to(path: &Path, base: &Path) -> Option<String> {
    // A canonicalized Windows path carries the `\\?\` verbatim prefix
    // while a working directory does not; the prefixes compare unequal as
    // components and the walk below would never find a common prefix.
    let strip_verbatim = |p: &Path| -> PathBuf {
        let s = p.to_string_lossy();
        match s.strip_prefix(r"\\?\") {
            Some(rest) => PathBuf::from(rest),
            None => p.to_path_buf(),
        }
    };
    let path = strip_verbatim(path);
    let base = strip_verbatim(base);
    let mut p = path.components().peekable();
    let mut b = base.components().peekable();
    while let (Some(x), Some(y)) = (p.peek(), b.peek()) {
        if x != y {
            break;
        }
        p.next();
        b.next();
    }
    let up = b.count();
    let rest: Vec<String> = p.map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    let mut parts: Vec<String> = std::iter::repeat_n("..".to_string(), up).collect();
    parts.extend(rest);
    if parts.is_empty() {
        return Some(".".to_string());
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod linker_deps_tests {
    use super::linker_deps;

    /// Each row measured with `go list -e -deps -json ./m` on go1.27.1 for a
    /// `package main` that imports nothing (GOOS/GOARCH/CGO_ENABLED in env).
    #[test]
    fn follows_cmd_go_per_target() {
        assert_eq!(linker_deps("darwin", "arm64", true), Ok(vec!["runtime"]));
        assert_eq!(linker_deps("darwin", "arm64", false), Ok(vec!["runtime"]));
        assert_eq!(linker_deps("linux", "amd64", false), Ok(vec!["runtime"]));
        assert_eq!(linker_deps("windows", "amd64", false), Ok(vec!["runtime"]));
        assert_eq!(linker_deps("linux", "arm", false), Ok(vec!["runtime", "math"]));
        assert_eq!(
            linker_deps("android", "amd64", true),
            Ok(vec!["runtime", "runtime/cgo"])
        );
        assert_eq!(
            linker_deps("ios", "arm64", true),
            Ok(vec!["runtime", "runtime/cgo"])
        );
        // `go list -e` reports "android/amd64 requires external (cgo)
        // linking, but cgo is not enabled" as the package's Error.
        assert_eq!(
            linker_deps("android", "amd64", false),
            Err("android/amd64".to_string())
        );
        // android/arm64 links internally (PIE supported internally).
        assert_eq!(linker_deps("android", "arm64", false), Ok(vec!["runtime"]));
    }
}

#[cfg(test)]
mod mod_flag_tests {
    use super::check_mod_flag;

    #[test]
    fn only_the_mode_cmd_go_would_pick_anyway_is_listed_natively() {
        let root = std::env::temp_dir().join(format!("guff-mod-flag-{}", std::process::id()));
        let bare = root.join("bare");
        let with_vendor = root.join("with-vendor");
        std::fs::create_dir_all(&bare).unwrap();
        std::fs::create_dir_all(with_vendor.join("vendor")).unwrap();

        assert!(check_mod_flag(None, &bare, false).is_ok());
        // Default without vendor/ is readonly; with a vendor index, vendor.
        assert!(check_mod_flag(Some("readonly"), &bare, false).is_ok());
        assert!(check_mod_flag(Some("vendor"), &with_vendor, true).is_ok());
        // Anything that picks another copy, may write go.mod, or fails.
        assert!(check_mod_flag(Some("readonly"), &with_vendor, true).is_err());
        // A vendor/ dir that yielded no index (e.g. outside the active module).
        assert!(check_mod_flag(Some("readonly"), &with_vendor, false).is_err());
        assert!(check_mod_flag(Some("vendor"), &bare, false).is_err());
        assert!(check_mod_flag(Some("mod"), &bare, false).is_err());
        assert!(check_mod_flag(Some("mod"), &with_vendor, true).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }
}
