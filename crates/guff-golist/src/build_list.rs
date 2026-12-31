//! The modules of a workspace, as `go list -m -e ...` has them, for those who
//! look for packages by themselves (goimports).

use std::path::{Path, PathBuf};

use guff_build::Replace;

use crate::goenv::{self, GoEnv};
use crate::modcache::ModCache;
use crate::modcheck::asks_for_newer;
use crate::resolve::{toolchain_version, Resolver};
use crate::vendor::load_vendor_index;
use crate::workspace::{find_workspace_root, load_workspace};

/// What [`workspace_modules`] finds.
#[derive(Debug, Clone)]
pub struct WorkspaceModules {
    /// The directory of `go.work`.
    pub root: PathBuf,
    /// The build list. With a `vendor/` only the main modules.
    pub modules: Vec<BuildListModule>,
    /// The `vendor/` that takes the place of the module cache.
    pub vendor: Option<PathBuf>,
    /// Whether the `go` at `goroot` hands over to a newer one.
    pub switches: bool,
    /// Those of `go.work` and of every main module.
    pub replaces: Vec<Replace>,
}

/// A module and where its packages are.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BuildListModule {
    pub path: String,
    pub dir: PathBuf,
    pub main: bool,
    /// Whether `dir` is where the module cache has it, rather than a main
    /// module's or one that a `replace` names. It need not have been
    /// downloaded.
    pub cached: bool,
}

/// The modules of the workspace that `dir` is in, without running `go`.
///
/// `None` without a `go.work`, and wherever `go list` may see it otherwise or
/// has something to object to. `goroot` is that of the `go` on the PATH and
/// `cache` its GOMODCACHE.
pub fn workspace_modules(dir: &Path, goroot: &Path, cache: &Path) -> Option<WorkspaceModules> {
    find_workspace_root(dir)?;
    // `findWorkspaceFile` stops there.
    if dir.starts_with(goroot) {
        return None;
    }
    let env = GoEnv::load(goroot);
    // Whoever sets `-mod` or a `GOWORK` of their own has goimports look elsewhere.
    if goenv::check(&env, dir).ok()?.is_some() || !env.get("GOWORK").is_empty() {
        return None;
    }
    let workspace = load_workspace(dir, dir).ok()?;
    workspace.check_replaces().ok()?;
    let local = toolchain_version(goroot)?;
    crate::modcheck::check(&workspace, &env, &local, guff_build::host_platform()).ok()?;
    let switches = asks_for_newer(&workspace, &local)?;
    let vendor = load_vendor_index(&workspace).ok()?;
    if let Some(vendor) = &vendor {
        vendor.check_consistency(&workspace, &local).ok()?;
    } else if workspace.root.join("vendor").is_dir() {
        // goimports goes by its being there.
        return None;
    }
    let cache = ModCache::with_root(cache);
    let mut modules = Resolver::new(&workspace, &cache, goroot, vendor.as_ref()).ok()?.into_modules()?;
    if vendor.is_some() {
        modules.retain(|m| m.main);
    } else {
        // `pkgpattern.MatchPattern`: `...` stands for no path with a `vendor`
        // in it, other than at its end.
        modules.retain(|m| !m.path.rsplit('/').skip(1).any(|elem| elem == "vendor"));
    }
    modules.sort();
    let replaces = workspace.modules.iter().flat_map(|m| &m.mod_file.replaces);
    let replaces = replaces.chain(&workspace.replaces).cloned().collect();
    Some(WorkspaceModules { root: workspace.root.clone(), modules, vendor: vendor.map(|v| v.dir), switches, replaces })
}
