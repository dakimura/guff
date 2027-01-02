//! Import path → filesystem directory via workspace modules + requires + GOROOT.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use guff_build::{module_import_dir, Replace};

use crate::bail::{Bail, BailReason};
use crate::build_list::BuildListModule;
use crate::gosum::GoSum;
use crate::graph;
use crate::list::go_version_less;
use crate::modcache::{module_dir, ModCache};
use crate::vendor::VendorIndex;
use crate::workspace::{Workspace, WorkspaceModule};

/// Module that owns a resolved package directory.
#[derive(Debug, Clone)]
pub struct ResolvedModule {
    pub path: String,
    pub version: String,
    pub dir: PathBuf,
    pub go_mod: PathBuf,
    pub main: bool,
    pub indirect: bool,
    pub go_version: String,
    pub standard: bool,
    /// Package id as reported by `go list` (may be `vendor/...` for GOROOT).
    pub pkg_id: String,
    /// In a workspace: a module whose own `go.mod` had no bearing on the
    /// versions selected. With a `vendor/` outside one: a module its `go.mod`
    /// does not require.
    pub implicit: bool,
}

impl ResolvedModule {
    /// Whether a main module may import `import_path` from it: `package p
    /// imports q from implicitly required module` is `go list`'s to word.
    pub(crate) fn check_direct(&self, import_path: &str) -> Result<(), Bail> {
        if self.implicit {
            return Err(Bail::new(
                BailReason::UnresolvedImport,
                format!("{import_path} is in {}, which is implicitly required", self.path),
            ));
        }
        Ok(())
    }
}

/// A package directory and the module that owns it.
type Resolved = (PathBuf, ResolvedModule);

/// `modload`'s `importFromModules` for one listing, answering each import path
/// once.
///
/// The answer depends on nothing but the path and `from_standard`: the
/// workspace, GOROOT, GOMODCACHE and `vendor/` are read before the first
/// package is listed. A package graph names the same path once per importer —
/// about 19 times over in datadog-agent, whose `go.work` has 190 modules.
pub struct Resolver<'a> {
    cache: &'a ModCache,
    goroot: &'a Path,
    vendor: Option<&'a VendorIndex>,
    /// `mustHaveSums`: `None` in a workspace and with a `vendor/`.
    sums: Option<GoSum>,
    /// The build list, by module path.
    modules: FxHashMap<String, Module<'a>>,
    /// Whether a directory of `vendor/` that `modules.txt` does not name is a
    /// package all the same (before go1.23).
    unlisted_vendored: bool,
    /// Directories below a local module's root, by whether they hold a `go.mod`.
    has_go_mod: RefCell<FxHashMap<PathBuf, bool>>,
    /// The `go` line of the one main module; `None` in a workspace.
    main_go: Option<&'a str>,
    /// [`Self::local_go_version`]'s answers, by module directory.
    local_go: RefCell<FxHashMap<PathBuf, String>>,
    rejected: RefCell<FxHashSet<Rejected>>,
    /// Indexed by `from_standard`: GOROOT's importers see `GOROOT/src/vendor`.
    /// Failures are not kept; nearly all of them end the listing.
    resolved: [RefCell<FxHashMap<String, Rc<Resolved>>>; 2],
}

/// A directory of a local module an import could have come from and did not:
/// it is not there, has no Go file, or is behind another `go.mod`. A listing
/// holds for as long as that is so.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rejected {
    pub dir: PathBuf,
    pub module_dir: PathBuf,
}

impl Rejected {
    pub fn still_holds(&self) -> bool {
        !is_go_dir(&self.dir) || below(&self.module_dir, &self.dir).any(|d| d.join("go.mod").is_file())
    }
}

/// `dir` and what is above it, short of `module_dir`.
fn below<'d>(module_dir: &'d Path, dir: &'d Path) -> impl Iterator<Item = &'d Path> {
    dir.ancestors().take_while(move |d| *d != module_dir && d.starts_with(module_dir))
}

/// A module of the build list.
enum Module<'a> {
    Main(&'a WorkspaceModule),
    Required {
        version: String,
        indirect: bool,
        /// See [`ResolvedModule::implicit`].
        implicit: bool,
        /// With the directory its relative path starts from.
        replace: Option<(&'a Replace, &'a Path)>,
    },
}

impl<'a> Resolver<'a> {
    pub fn new(
        workspace: &'a Workspace,
        cache: &'a ModCache,
        goroot: &'a Path,
        vendor: Option<&'a VendorIndex>,
    ) -> Result<Self, Bail> {
        let sums = vendor.is_none().then(|| GoSum::of(workspace));
        let modules = build_list(workspace, cache, goroot, vendor, sums.as_ref())?;
        check_multiple_paths(&modules)?;
        Ok(Self {
            cache,
            goroot,
            vendor,
            sums,
            modules,
            unlisted_vendored: go_version_less(workspace.go_version.as_deref().unwrap_or("1.16"), "1.23"),
            main_go: match &workspace.modules[..] {
                [main] if !workspace.has_go_work() => main.mod_file.go_version.as_deref(),
                _ => None,
            },
            local_go: Default::default(),
            rejected: Default::default(),
            has_go_mod: Default::default(),
            resolved: Default::default(),
        })
    }

    /// The build list with the directories, `None` when the module cache cannot
    /// hold one of them by its name.
    pub(crate) fn into_modules(self) -> Option<Vec<BuildListModule>> {
        let cache = &self.cache.root;
        let located = self.modules.into_iter().map(|(path, module)| {
            let (dir, main, cached) = match module {
                Module::Main(m) => (m.dir.clone(), true, false),
                Module::Required { replace: Some((r, anchor)), .. } if r.new_version.is_empty() => {
                    (guff_build::join_clean(anchor, Path::new(&r.new_path)), false, false)
                }
                Module::Required { replace: Some((r, _)), .. } => {
                    (module_dir(cache, &r.new_path, &r.new_version)?, false, true)
                }
                Module::Required { version, replace: None, .. } => (module_dir(cache, &path, &version)?, false, true),
            };
            Some(BuildListModule { path, dir, main, cached })
        });
        located.collect()
    }

    pub fn resolve(&self, import_path: &str, from_standard: bool) -> Result<Rc<Resolved>, Bail> {
        let memo = &self.resolved[usize::from(from_standard)];
        if let Some(hit) = memo.borrow().get(import_path) {
            return Ok(Rc::clone(hit));
        }
        let resolved = Rc::new(self.import(import_path, from_standard)?);
        memo.borrow_mut().insert(import_path.to_string(), Rc::clone(&resolved));
        Ok(resolved)
    }

    /// What the answers so far rest on besides the packages themselves.
    pub fn into_rejected(self) -> Vec<Rejected> {
        let mut rejected: Vec<Rejected> = self.rejected.into_inner().into_iter().collect();
        rejected.sort();
        rejected
    }

    fn reject(&self, dir: &Path, module_dir: &Path) {
        self.rejected
            .borrow_mut()
            .insert(Rejected { dir: dir.to_path_buf(), module_dir: module_dir.to_path_buf() });
    }

    /// Resolves `import_path` to a package directory.
    ///
    /// `from_standard` is true when the importing package lives in GOROOT (so
    /// `GOROOT/src/vendor/` wins over every module, matching `go list`).
    ///
    /// With a `vendor/`, everything but the main modules' own packages comes
    /// from there (and GOMODCACHE is skipped), matching `-mod=vendor`.
    ///
    /// Every module that could hold the package is asked, not only the one
    /// with the longest path: that one may not have it, and two that do are an
    /// error. `go list` words that one, and the package no module has.
    fn import(&self, import_path: &str, from_standard: bool) -> Result<Resolved, Bail> {
        if import_path == "unsafe" || import_path == "C" {
            return Err(Bail::new(
                BailReason::UnresolvedImport,
                format!("{import_path} is handled by the caller"),
            ));
        }
        if !is_plain_import_path(import_path) {
            return Err(Bail::new(
                BailReason::UnresolvedImport,
                format!("{import_path:?} may be malformed"),
            ));
        }
        let is_std_path = is_standard_import_path(import_path);
        let has_goroot = !self.goroot.as_os_str().is_empty();

        // `stdVendor`: what GOROOT's packages import is GOROOT's own copy, even
        // when the module it was copied from is the main one.
        if from_standard && !is_std_path && has_goroot {
            let dir = self.goroot.join("src").join("vendor").join(import_path);
            if dir.is_dir() {
                return Ok((dir, self.standard(format!("vendor/{import_path}"))));
            }
        }

        let mut found: Vec<Resolved> = Vec::new();
        if is_std_path && has_goroot {
            let dir = self.goroot.join("src").join(import_path);
            if dir.is_dir() {
                found.push((dir, self.standard(import_path.to_string())));
            }
        }
        for prefix in path_prefixes(import_path) {
            match self.modules.get(prefix) {
                Some(Module::Main(wm)) => found.extend(self.in_main_module(import_path, wm)),
                Some(Module::Required { version, indirect, implicit, replace }) if self.vendor.is_none() => {
                    found.extend(self.in_required_module(import_path, prefix, version, *indirect, *implicit, *replace)?);
                }
                _ => {}
            }
        }
        if let Some(v) = self.vendor {
            let vendored = in_vendor(import_path, v, self.main_go.is_some())?;
            if vendored.is_none()
                && self.unlisted_vendored
                && !found.is_empty()
                && is_go_dir(&v.dir.join(import_path))
            {
                return Err(Bail::new(
                    BailReason::Vendor,
                    format!("{import_path} is in vendor/ and not in modules.txt"),
                ));
            }
            found.extend(vendored);
        }

        // Linting GOROOT itself: the main module is where the package is.
        if found.len() > 1 && found[0].1.standard && found[1..].iter().any(|f| f.0 == found[0].0) {
            found.remove(0);
        }
        // A directory without a Go file is no package. With one candidate that
        // needs no asking: listing it finds out.
        if found.len() > 1 {
            found.retain(|(dir, module)| {
                let holds = is_go_dir(dir);
                if !holds && module.version.is_empty() && !module.dir.as_os_str().is_empty() {
                    self.reject(dir, &module.dir);
                }
                holds
            });
        }
        if found.len() > 1 {
            let dirs: Vec<String> = found.iter().map(|(dir, _)| dir.display().to_string()).collect();
            return Err(Bail::new(
                BailReason::UnresolvedImport,
                format!("ambiguous import {import_path:?}: {}", dirs.join(", ")),
            ));
        }
        found.pop().ok_or_else(|| {
            Bail::new(
                BailReason::UnresolvedImport,
                format!("cannot find package {import_path:?}"),
            )
        })
    }

    fn standard(&self, pkg_id: String) -> ResolvedModule {
        ResolvedModule {
            path: String::new(),
            version: String::new(),
            dir: self.goroot.to_path_buf(),
            go_mod: PathBuf::new(),
            main: false,
            indirect: false,
            go_version: String::new(),
            standard: true,
            pkg_id,
            implicit: false,
        }
    }

    fn in_main_module(&self, import_path: &str, wm: &WorkspaceModule) -> Option<Resolved> {
        let dir = self.dir_in_module(import_path, &wm.mod_file.module_path, &wm.dir, true)?;
        Some((
            dir,
            ResolvedModule {
                path: wm.mod_file.module_path.clone(),
                version: String::new(),
                dir: wm.dir.clone(),
                go_mod: wm.dir.join("go.mod"),
                main: true,
                indirect: false,
                go_version: wm.mod_file.go_version.clone().unwrap_or_default(),
                standard: false,
                pkg_id: import_path.to_string(),
                implicit: false,
            },
        ))
    }

    fn in_required_module(
        &self,
        import_path: &str,
        mod_path: &str,
        version: &str,
        indirect: bool,
        implicit: bool,
        replace: Option<(&Replace, &Path)>,
    ) -> Result<Option<Resolved>, Bail> {
        let (mod_dir, version, is_local) = match replace {
            Some((r, anchor)) if r.new_version.is_empty() => {
                // `filepath.Join`, lexical: `go list` keeps the path as written.
                let local = guff_build::join_clean(anchor, Path::new(&r.new_path));
                std::fs::metadata(&local).map_err(|e| {
                    Bail::new(
                        BailReason::Io,
                        format!("replace {} => {}: {e}", r.old_path, r.new_path),
                    )
                })?;
                (local, "", true)
            }
            Some((r, _)) => (self.cached_module(&r.new_path, &r.new_version)?, r.new_version.as_str(), false),
            None => (self.cached_module(mod_path, version)?, version, false),
        };
        // Of every module that could hold it, as upstream: without the sum of
        // one, whether the package is in that one too is not known.
        let sums = self.sums.as_ref().filter(|_| !is_local);
        let actual = replace.map_or(mod_path, |(r, _)| r.new_path.as_str());
        if let Some(sums) = sums {
            sums.check_module(&self.cache.root, actual, version)?;
        }
        let Some(dir) = self.dir_in_module(import_path, mod_path, &mod_dir, is_local) else {
            return Ok(None);
        };
        if let Some(sums) = sums {
            // Asked only of the one that has the package.
            sums.check_go_mod(&self.cache.root, actual, version).or_else(|e| if is_go_dir(&dir) { Err(e) } else { Ok(()) })?;
        }
        if implicit && !is_local {
            graph::check_implicit(&mod_dir, &[mod_path, actual], toolchain_version(self.goroot).as_deref())?;
        }
        // Only a local module's is read: its packages are the ones checked for
        // whether they compile (`in_local_module`), and nothing else asks.
        let go_version = if is_local { self.local_go_version(&mod_dir)? } else { String::new() };
        Ok(Some((
            dir,
            ResolvedModule {
                path: mod_path.to_string(),
                version: version.to_string(),
                go_mod: mod_dir.join("go.mod"),
                dir: mod_dir,
                main: false,
                indirect,
                go_version,
                standard: false,
                pkg_id: import_path.to_string(),
                implicit,
            },
        )))
    }

    /// The `go` line of the module a `replace` keeps in `mod_dir`, empty when
    /// it has none.
    ///
    /// Bails where `go list` has an error to word: no `go.mod`, a version it
    /// does not take, one the main module would have to be raised to.
    fn local_go_version(&self, mod_dir: &Path) -> Result<String, Bail> {
        if let Some(known) = self.local_go.borrow().get(mod_dir) {
            return Ok(known.clone());
        }
        let go_mod = mod_dir.join("go.mod");
        let text = std::fs::read_to_string(&go_mod)
            .map_err(|e| Bail::new(BailReason::Io, format!("{}: {e}", go_mod.display())))?;
        let version = go_line(&text).map_err(|line| {
            Bail::new(BailReason::Io, format!("{}: `{line}` is `go list`'s to read", go_mod.display()))
        })?;
        // From go1.21 on the line is a requirement: on the main module's, which
        // has to be as high, and in a workspace on the toolchain itself.
        if guff_gover::compare(&version, "1.21") >= 0 {
            let toolchain = self.main_go.is_none().then(|| toolchain_version(self.goroot)).flatten();
            let highest = self.main_go.or(toolchain.as_deref());
            if highest.is_none_or(|highest| guff_gover::compare(&version, highest) > 0) {
                return Err(Bail::new(
                    BailReason::Io,
                    format!("{} requires go {version}", go_mod.display()),
                ));
            }
        }
        self.local_go.borrow_mut().insert(mod_dir.to_path_buf(), version.clone());
        Ok(version)
    }

    /// The directory a module was extracted to. One that was not is `go list`'s
    /// to download, whether or not it turns out to hold the package.
    fn cached_module(&self, path: &str, version: &str) -> Result<PathBuf, Bail> {
        let dir = module_dir(&self.cache.root, path, version).ok_or_else(|| {
            Bail::new(BailReason::UnresolvedImport, format!("cannot escape module path {path}"))
        })?;
        if !dir.is_dir() {
            return Err(Bail::new(
                BailReason::ModuleNotInCache,
                format!("{path}@{version} not in GOMODCACHE ({})", self.cache.root.display()),
            ));
        }
        Ok(dir)
    }

    /// `dirInModule`, but for whether the directory has a Go file in it.
    ///
    /// In a local tree a `go.mod` between the module's root and the package
    /// makes it another module's.
    fn dir_in_module(&self, import_path: &str, mod_path: &str, mod_dir: &Path, is_local: bool) -> Option<PathBuf> {
        let dir = module_import_dir(mod_dir, mod_path, import_path)?;
        let holds = dir.is_dir() && !(is_local && below(mod_dir, &dir).any(|d| self.has_go_mod(d)));
        if !holds && is_local {
            self.reject(&dir, mod_dir);
        }
        holds.then_some(dir)
    }

    fn has_go_mod(&self, dir: &Path) -> bool {
        if let Some(known) = self.has_go_mod.borrow().get(dir) {
            return *known;
        }
        let has = dir.join("go.mod").is_file();
        self.has_go_mod.borrow_mut().insert(dir.to_path_buf(), has);
        has
    }
}

/// The version of the Go in GOROOT, off its `VERSION` file, without the suffix
/// a distribution may add (`gover.FromToolchain`): `go1.27.5 (Red Hat …)`.
pub(crate) fn toolchain_version(goroot: &Path) -> Option<String> {
    let text = std::fs::read_to_string(goroot.join("VERSION")).ok()?;
    let version = text.lines().next()?.trim().strip_prefix("go")?.split([' ', '\t', '-']).next()?;
    guff_gover::is_valid(version).then(|| version.to_string())
}

/// The version of `go.mod`'s `go` line, empty without one. `Err` holds a line
/// that is repeated or whose version is not spelled the way `x/mod` takes it.
fn go_line(text: &str) -> Result<String, &str> {
    let mut version = String::new();
    for line in text.lines() {
        let mut words = line.split("//").next().unwrap_or("").split_whitespace();
        if words.next() != Some("go") {
            continue;
        }
        match (words.next(), words.next()) {
            (Some(v), None) if version.is_empty() && v.contains('.') && guff_gover::is_valid(v) => {
                version = v.to_string();
            }
            _ => return Err(line.trim()),
        }
    }
    Ok(version)
}

/// ImportPath stays the module path; Dir is under vendor/. Module.Dir/GoMod are
/// omitted by `go list`.
///
/// `one_module`: outside a workspace, a module that go.mod does not require is
/// not to be imported from directly.
fn in_vendor(import_path: &str, v: &VendorIndex, one_module: bool) -> Result<Option<Resolved>, Bail> {
    let Some(mod_meta) = v.module_for(import_path) else {
        return Ok(None);
    };
    let pkg_dir = v.dir.join(import_path);
    if !pkg_dir.is_dir() {
        return Err(Bail::new(
            BailReason::UnresolvedImport,
            format!(
                "vendored package {import_path} listed in modules.txt but missing under {}",
                pkg_dir.display()
            ),
        ));
    }
    Ok(Some((
        pkg_dir,
        ResolvedModule {
            path: mod_meta.path.clone(),
            version: mod_meta.version.clone(),
            dir: PathBuf::new(),
            go_mod: PathBuf::new(),
            main: false,
            indirect: false,
            go_version: mod_meta.go_version.clone(),
            standard: false,
            pkg_id: import_path.to_string(),
            implicit: one_module && !mod_meta.explicit,
        },
    )))
}

/// The main modules and what they require: in a workspace of each module the
/// version [`graph::select`] finds, and otherwise what the `go.mod` says. With
/// a `vendor/` the graph is `modules.txt`, and no package comes from the
/// modules in the list: [`check_multiple_paths`] is all they are for.
///
/// A `replace` without a `require` adds nothing: `go list` says `module m
/// provides package p and is replaced but not required`.
fn build_list<'a>(
    workspace: &'a Workspace,
    cache: &ModCache,
    goroot: &Path,
    vendor: Option<&VendorIndex>,
    sums: Option<&GoSum>,
) -> Result<FxHashMap<String, Module<'a>>, Bail> {
    // `directRequirements`: one main module that needs it itself is enough.
    let direct: FxHashSet<&str> = workspace
        .modules
        .iter()
        .flat_map(|wm| &wm.mod_file.requires)
        .filter(|req| !req.indirect)
        .map(|req| req.path.as_str())
        .collect();
    let of_build_list = |path: String, version: String, implicit: bool| {
        let replace = workspace.replacement(&path, &version);
        let indirect = !direct.contains(path.as_str());
        (path, Module::Required { version, indirect, implicit, replace })
    };
    let mut modules: FxHashMap<String, Module<'a>> = if workspace.has_go_work() && vendor.is_none() {
        let mut selection = graph::select(workspace, cache, toolchain_version(goroot).as_deref(), sums)?;
        std::mem::take(&mut selection.versions)
            .into_iter()
            .map(|(path, version)| {
                let implicit = !selection.is_loaded(&path, &version);
                of_build_list(path, version, implicit)
            })
            .collect()
    } else {
        if workspace.has_go_work() {
            graph::check_mains(workspace)?;
        }
        let mut selected: FxHashMap<&str, &str> = FxHashMap::default();
        let required = workspace.modules.iter().flat_map(|wm| &wm.mod_file.requires).map(|r| (&r.path, &r.version));
        let vendored = vendor.iter().flat_map(|v| &v.modules).filter(|m| m.provides).map(|m| (&m.path, &m.version));
        for (path, version) in required.chain(vendored) {
            let highest = selected.entry(path).or_insert(version);
            if version_cmp(version, highest).is_gt() {
                *highest = version;
            }
        }
        selected.into_iter().map(|(path, version)| of_build_list(path.into(), version.into(), false)).collect()
    };
    for wm in &workspace.modules {
        modules.insert(wm.mod_file.module_path.clone(), Module::Main(wm));
    }
    Ok(modules)
}

/// `checkMultiplePaths`: no module may stand for two, itself and another or
/// two others.
fn check_multiple_paths(modules: &FxHashMap<String, Module<'_>>) -> Result<(), Bail> {
    let mut sources: FxHashMap<(PathBuf, &str), &str> = FxHashMap::default();
    for (path, module) in modules {
        let Module::Required { replace: Some((r, anchor)), .. } = module else {
            continue;
        };
        let source = if r.new_version.is_empty() {
            guff_build::join_clean(anchor, Path::new(&r.new_path))
        } else {
            PathBuf::from(&r.new_path)
        };
        let itself = match modules.get(&r.new_path) {
            Some(Module::Required { version, replace: None, .. }) => *version == r.new_version && r.new_path != *path,
            _ => false,
        };
        if itself || sources.insert((source, &r.new_version), path).is_some() {
            return Err(Bail::new(
                BailReason::UnresolvedImport,
                format!("{} {} is used for two different module paths", r.new_path, r.new_version),
            ));
        }
    }
    Ok(())
}

/// `import_path` and everything above it, longest first.
fn path_prefixes(import_path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(import_path), |p| p.rfind('/').map(|i| &p[..i]))
}

/// Whether `module.CheckImportPath` has nothing against it. Some paths it takes
/// are refused here; `go list` has the last word.
fn is_plain_import_path(path: &str) -> bool {
    path.split('/').all(|elem| {
        !elem.is_empty()
            && !elem.ends_with('.')
            && elem.bytes().all(|c| c.is_ascii_alphanumeric() || b"-._~+".contains(&c))
    })
}

/// `search.IsStandardImportPath`.
fn is_standard_import_path(path: &str) -> bool {
    !path.split('/').next().is_some_and(|first| first.contains('.'))
}

/// `fsys.IsGoDir`: a `.go` file, whatever its build constraints say.
fn is_go_dir(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(".go") && e.path().is_file())
    })
}

/// `semver.Compare`, for the versions a `go.mod` holds.
pub fn version_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (a_core, a_pre) = parse_semver(a);
    let (b_core, b_pre) = parse_semver(b);
    a_core.cmp(&b_core).then_with(|| match (a_pre, b_pre) {
        (None, None) => std::cmp::Ordering::Equal,
        // A release is above its pre-releases.
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (Some(_), None) => std::cmp::Ordering::Less,
        (Some(a), Some(b)) => compare_prerelease(a, b),
    })
}

fn parse_semver(v: &str) -> ([u64; 3], Option<&str>) {
    let v = v.strip_prefix('v').unwrap_or(v);
    let v = v.split_once('+').map_or(v, |(v, _build)| v);
    let (core, pre) = v.split_once('-').map_or((v, None), |(core, pre)| (core, Some(pre)));
    let mut parts = core.split('.').map(|s| s.parse().unwrap_or(0));
    ([(); 3].map(|()| parts.next().unwrap_or(0)), pre)
}

/// Field by field: numbers by value and below words, words by their bytes, and
/// the shorter list first when it is the start of the other.
fn compare_prerelease(a: &str, b: &str) -> std::cmp::Ordering {
    // Digits alone, without leading zeros: the longer is the larger.
    let key = |s: &str| {
        let number = s.bytes().all(|c| c.is_ascii_digit());
        (!number, if number { s.len() } else { 0 }, s.to_string())
    };
    a.split('.').map(key).cmp(b.split('.').map(key))
}

#[cfg(test)]
mod tests {
    use super::{go_line, version_cmp};

    #[test]
    fn versions_are_ordered_like_semver() {
        // semver.org's own list, then what `go.mod` files hold.
        let ascending = [
            "v1.0.0-alpha",
            "v1.0.0-alpha.1",
            "v1.0.0-alpha.beta",
            "v1.0.0-beta",
            "v1.0.0-beta.2",
            "v1.0.0-beta.11",
            "v1.0.0-rc.1",
            "v1.0.0",
            "v1.0.1-0.20240101000000-aaaaaaaaaaaa",
            "v1.0.1-0.20250101000000-000000000000",
            "v1.0.1",
            "v1.2.0",
            "v1.10.0",
            "v2.0.0+incompatible",
        ];
        for (i, a) in ascending.iter().enumerate() {
            for (j, b) in ascending.iter().enumerate() {
                assert_eq!(version_cmp(a, b), i.cmp(&j), "{a} {b}");
            }
        }
        assert!(version_cmp("v2.0.0+incompatible", "v2.0.0").is_eq());
    }

    /// Which of these `go list` takes was measured with go1.27.5.
    #[test]
    fn go_line_is_read_or_left_to_go_list() {
        for (text, want) in [
            ("module x\n\ngo 1.20\n", "1.20"),
            ("module x\r\n\r\ngo 1.20.3\r\n", "1.20.3"),
            ("module x\n\ngo\t1.21rc1 // why\n", "1.21rc1"),
            ("module x\n// go 1.20\ntoolchain go1.27.5\n", ""),
        ] {
            assert_eq!(go_line(text).as_deref(), Ok(want), "{text:?}");
        }
        for text in ["go abc", "go 1", "go \"1.20\"", "go v1.20", "go 1.020", "go 1.20.x", "go (\n\t1.20\n)", "go 1.20\ngo 1.21"] {
            assert!(go_line(text).is_err(), "{text:?}");
        }
    }
}
