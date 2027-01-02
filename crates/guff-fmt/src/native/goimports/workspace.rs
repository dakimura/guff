//! Packages by import path where a go.work is in effect: `findPackage` of
//! `golang.org/x/tools/internal/imports` over the modules that `go list -m`
//! prints for the workspace of the working directory.
//!
//! The lister works out the build list ([`guff_golist::workspace_modules`]), so
//! unlike with a go.mod alone nothing is left open: a package is found where
//! upstream finds it, or upstream finds none either.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use super::absent::{is_unpacked, once, Memo};
use super::search::{module_cache, package_dir_to_name};

/// What an import path stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Lookup {
    /// The package that upstream finds, by its name.
    Package(String),
    /// Upstream finds none, or cannot tell its name: it goes by the path.
    Nothing,
    /// Upstream might find one of several.
    Unclear,
}

pub(crate) struct Workspace {
    /// The directory of go.work.
    pub(super) root: PathBuf,
    /// Those with the most path elements first, as `modsByModPath`.
    pub(super) modules: Vec<Module>,
    /// Whether a vendor directory, which is among the modules, takes the place
    /// of those that are not in the tree.
    pub(super) vendored: bool,
    /// Whether `go` hands over to another toolchain.
    pub(super) switches: bool,
    /// The modules with one of the module cache in their place, and the
    /// directory of that one, below the cache.
    pub(super) replaced: Vec<(String, String)>,
    cache: PathBuf,
    ctx: guff_build::Context,
    known: Mutex<HashMap<String, Lookup>>,
}

pub(crate) struct Module {
    /// Empty for the vendor directory.
    pub(super) path: String,
    pub(super) dir: PathBuf,
    /// Whether `dir` is in the module cache.
    pub(super) cached: bool,
}

static WORKSPACES: Memo<Workspace> = OnceLock::new();

/// To be called with [`super::forget`].
pub(super) fn forget() {
    super::absent::clear(&WORKSPACES);
}

/// Drops the names of packages, which a file that was written can have changed
/// by its package clause or build constraints. What go.work and the go.mod
/// files say stays.
pub(crate) fn forget_names() {
    let Some(all) = WORKSPACES.get() else { return };
    for workspace in all.lock().unwrap_or_else(|e| e.into_inner()).values() {
        if let Some(Some(workspace)) = workspace.get() {
            workspace.known.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    }
}

/// The workspace of the working directory, if `dir` is in it as well.
///
/// `None` where that is not certain, or there is no go.work.
pub(crate) fn working_workspace(dir: &Path) -> Option<Arc<Workspace>> {
    let cwd = guff_build::getwd().ok()?;
    let root = guff_golist::find_workspace_root(&cwd)?;
    let its = guff_golist::find_workspace_root(dir)?;
    if its != root && std::fs::canonicalize(&its).ok()? != std::fs::canonicalize(&root).ok()? {
        return None;
    }
    once(&WORKSPACES, &cwd, |cwd| {
        let goroot = guff_build::default_context().goroot;
        Workspace::load(cwd, Path::new(&goroot), &module_cache()?)
    })
}

/// `f`, with rayon's threads for itself.
///
/// The lister reads the go.mod files on rayon's threads. One of those that
/// format would take up another file while it waits for them, which then waits
/// for the workspace that this one is about to find.
fn off_the_pool<T: Send>(f: impl FnOnce() -> Option<T> + Send) -> Option<T> {
    let pool = rayon::ThreadPoolBuilder::new().build().ok()?;
    // Not from here: `install` too takes up other work in the meantime.
    std::thread::scope(|s| std::thread::Builder::new().spawn_scoped(s, || pool.install(f)).ok()?.join().ok()?)
}

impl Workspace {
    pub(super) fn load(cwd: &Path, goroot: &Path, cache: &Path) -> Option<Self> {
        let listed = off_the_pool(|| guff_golist::workspace_modules(cwd, goroot, cache))?;
        let mut modules: Vec<Module> =
            listed.modules.into_iter().map(|m| Module { path: m.path, dir: m.dir, cached: m.cached }).collect();
        let vendored = listed.vendor.is_some();
        modules.extend(listed.vendor.map(|dir| Module { path: String::new(), dir, cached: false }));
        modules.sort_by_key(|m| std::cmp::Reverse(slashes(&m.path)));
        let replaced = listed.replaces.iter().filter(|r| !r.new_version.is_empty()).filter_map(|r| {
            let dir = guff_golist::module_dir(Path::new(""), &r.new_path, &r.new_version)?;
            Some((r.old_path.clone(), dir.to_string_lossy().replace('\\', "/")))
        });
        Some(Self {
            root: listed.root,
            modules,
            vendored,
            switches: listed.switches,
            replaced: replaced.collect(),
            cache: cache.to_path_buf(),
            ctx: guff_build::default_context(),
            known: Mutex::default(),
        })
    }

    /// `loadPackageNames` for one path.
    pub(crate) fn find(&self, import_path: &str) -> Lookup {
        let known = || self.known.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(found) = known().get(import_path) {
            return found.clone();
        }
        let found = self.look_for(import_path);
        known().insert(import_path.to_string(), found.clone());
        found
    }

    fn look_for(&self, import_path: &str) -> Lookup {
        for alike in self.modules.chunk_by(|a, b| slashes(&a.path) == slashes(&b.path)) {
            let mut dirs = Vec::new();
            for module in alike {
                match self.package_dir(module, import_path) {
                    Some(Ok(dir)) => dirs.push(dir),
                    Some(Err(Unsure)) => return Lookup::Unclear,
                    None => {}
                }
            }
            // `modsByModPath` has those of one length in no certain order.
            match &dirs[..] {
                [] => {}
                [dir] => return package_dir_to_name(dir).map_or(Lookup::Nothing, Lookup::Package),
                _ => return Lookup::Unclear,
            }
        }
        Lookup::Nothing
    }

    /// The directory of `import_path` if it is a package of `module`.
    fn package_dir(&self, module: &Module, import_path: &str) -> Option<Result<PathBuf, Unsure>> {
        // By string prefix: `example.com/mx` may be `x` of `example.com/m`.
        let rest = import_path.strip_prefix(module.path.as_str())?;
        // `filepath.Join`, which a slash in front does not start over.
        let dir = guff_build::join_clean(&module.dir, Path::new(rest.trim_start_matches('/')));
        if module.cached {
            // `go list -m` has no directory for one that is not there in full.
            let name = module.dir.strip_prefix(&self.cache).ok()?.to_string_lossy().replace('\\', "/");
            if !module.dir.is_dir() || !is_unpacked(&self.cache, &name) {
                return None;
            }
        } else if !module.path.is_empty() && has_prefix(&dir, &module.dir) && !has_prefix(&dir, &self.cache) {
            // `dirIsNestedModule`.
            let nested = dir.ancestors().find(|d| d.join("go.mod").is_file());
            if nested.is_some_and(|nested| nested != module.dir) {
                return None;
            }
        }
        let mut other = false;
        for entry in std::fs::read_dir(&dir).ok()?.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.ends_with(".go") {
                let matches = |src: Vec<u8>| self.ctx.match_file(name, &src).unwrap_or(false);
                if std::fs::read(entry.path()).is_ok_and(matches) {
                    return Some(Ok(dir));
                }
            } else {
                // `MatchFile` takes C and assembly files for a package too.
                other |= Path::new(name).extension().is_some_and(|e| C_LIKE.iter().any(|c| e == *c));
            }
        }
        other.then_some(Err(Unsure))
    }
}

struct Unsure;

/// `strings.HasPrefix`, which `/mod-x` passes for `/mod`.
fn has_prefix(dir: &Path, of: &Path) -> bool {
    dir.as_os_str().as_encoded_bytes().starts_with(of.as_os_str().as_encoded_bytes())
}

/// `knownFileExt` in go/build, without `go`.
pub(super) const C_LIKE: &[&str] = &[
    "c", "cc", "cpp", "cxx", "m", "h", "hh", "hpp", "hxx", "f", "F", "for", "f90", "s", "S", "sx", "swig",
    "swigcxx", "syso",
];

fn slashes(path: &str) -> usize {
    path.matches('/').count()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A workspace in `m` and a module cache in `cache`. What upstream makes of
    /// the imports was measured with `imports.Process` of x/tools v0.53.0
    /// (golangci-lint 2.16.0) on trees of these shapes, where `Nothing` is an
    /// import that goes by its path.
    struct World(PathBuf, #[allow(dead_code)] tempfile::TempDir);

    impl World {
        /// `packages` are directories and the package in each.
        fn new(uses: &[&str], packages: &[(&str, &str)]) -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let world = Self(std::fs::canonicalize(tmp.path()).unwrap(), tmp);
            world.write("goroot/VERSION", "go1.27.5\n");
            world.write("m/go.work", &format!("go 1.22\n\nuse (\n\t{}\n)\n", uses.join("\n\t")));
            world.write("m/go.mod", "module e.com/m\n\ngo 1.22\n");
            for (dir, package) in packages {
                world.write(&format!("{dir}/a.go"), &format!("package {package}\n"));
            }
            world
        }

        fn write(&self, name: &str, text: &str) {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        fn requires(&self, module: &str, requires: &str) {
            let path = if module.is_empty() { "e.com/m".into() } else { format!("e.com/{module}") };
            self.write(&format!("m/{module}/go.mod"), &format!("module {path}\n\ngo 1.22\n\n{requires}\n"));
        }

        /// As the go command leaves it: the go.mod, and that it is all there.
        fn downloaded(&self, module: &str, version: &str) {
            let info = format!("cache/cache/download/{module}/@v/{version}");
            self.write(&format!("{info}.mod"), &format!("module {module}\n\ngo 1.22\n"));
            self.write(&format!("{info}.ziphash"), "h1:x=");
        }

        fn load(&self) -> Option<Workspace> {
            Workspace::load(&self.0.join("m"), &self.0.join("goroot"), &self.0.join("cache"))
        }

        fn check(&self, imports: &[(&str, Lookup)]) {
            let workspace = self.load().expect("a workspace");
            for (path, want) in imports {
                assert_eq!(workspace.find(path), *want, "{path}");
            }
        }
    }

    fn package(name: &str) -> Lookup {
        Lookup::Package(name.into())
    }

    #[test]
    fn modules_of_the_tree() {
        let world = World::new(&[".", "./o"], &[("m/q", "real"), ("m/o/k", "real"), ("m/nest/k", "real"), ("m/cmd", "main")]);
        world.requires("o", "");
        world.write("m/nest/go.mod", "module e.com/m/nest\n");
        world.check(&[
            ("e.com/m/q", package("real")),
            ("e.com/o/k", package("real")),
            // Of another module, whatever its place suggests.
            ("e.com/m/o/k", Lookup::Nothing),
            // Of one that go.work does not use.
            ("e.com/m/nest/k", Lookup::Nothing),
            ("e.com/m/none", Lookup::Nothing),
            ("e.com/m/cmd", Lookup::Nothing),
        ]);
    }

    #[test]
    fn the_highest_version_that_a_module_requires() {
        let packages = [
            ("cache/e.com/d@v1.0.0/k", "real"),
            ("cache/e.com/d@v1.0.0/old", "real"),
            ("cache/e.com/d@v1.1.0/k", "newer"),
        ];
        let world = World::new(&[".", "./o"], &packages);
        world.requires("", "require e.com/d v1.0.0");
        world.requires("o", "require e.com/d v1.1.0");
        world.downloaded("e.com/d", "v1.0.0");
        world.downloaded("e.com/d", "v1.1.0");
        world.check(&[("e.com/d/k", package("newer")), ("e.com/d/old", Lookup::Nothing)]);
    }

    #[test]
    fn a_module_that_is_not_there_in_full() {
        let world = World::new(&["."], &[("cache/e.com/d@v1.0.0/k", "real")]);
        world.requires("", "require e.com/d v1.0.0");
        world.downloaded("e.com/d", "v1.0.0");
        world.check(&[("e.com/d/k", package("real"))]);
        std::fs::remove_file(world.0.join("cache/cache/download/e.com/d/@v/v1.0.0.ziphash")).unwrap();
        world.check(&[("e.com/d/k", Lookup::Nothing)]);
        // Not even its go.mod, which `go list` would have to download.
        std::fs::remove_file(world.0.join("cache/cache/download/e.com/d/@v/v1.0.0.mod")).unwrap();
        assert!(world.load().is_none());
    }

    #[test]
    fn paths_go_by_string_prefix() {
        let packages = [("m/x", "real"), ("m/x/y", "real"), ("cache/e.com/mx@v1.0.0", "other"), ("cache/e.com/mx@v1.0.0/z", "real")];
        let world = World::new(&["."], &packages);
        world.check(&[("e.com/mx/y", package("real")), ("e.com/m/x/y", package("real"))]);
        world.requires("", "require e.com/mx v1.0.0");
        world.downloaded("e.com/mx", "v1.0.0");
        world.check(&[
            // Both have it, and upstream takes either first.
            ("e.com/mx", Lookup::Unclear),
            ("e.com/mx/y", package("real")),
            ("e.com/mx/z", package("real")),
        ]);
    }

    #[test]
    fn replaced_modules() {
        let world = World::new(&["."], &[("m/loc/k", "real"), ("cache/e.com/fork@v1.5.0/k", "forked")]);
        world.requires("", "require (\n\te.com/a v1.0.0\n\te.com/b v1.0.0\n)\n\nreplace e.com/a => ./loc");
        world.write("m/loc/go.mod", "module e.com/a\n");
        world.write("m/go.work", "go 1.22\n\nuse .\n\nreplace e.com/b => e.com/fork v1.5.0\n");
        world.downloaded("e.com/fork", "v1.5.0");
        world.check(&[("e.com/a/k", package("real")), ("e.com/b/k", package("forked")), ("e.com/m/loc/k", Lookup::Nothing)]);
        assert_eq!(world.load().unwrap().replaced, [("e.com/b".to_string(), "e.com/fork@v1.5.0".to_string())]);
    }

    #[test]
    fn the_vendor_directory_of_a_workspace() {
        let packages = [("m/vendor/e.com/d/k", "real"), ("m/vendorz", "real"), ("cache/e.com/d@v1.0.0/l", "real")];
        let world = World::new(&["."], &packages);
        world.requires("", "require e.com/d v1.0.0");
        world.downloaded("e.com/d", "v1.0.0");
        // One that is there and not in use has goimports look in it all the same.
        assert!(world.load().is_none());
        world.write("m/vendor/modules.txt", "## workspace\n# e.com/d v1.0.0\n## explicit; go 1.22\ne.com/d/k\n");
        world.check(&[("e.com/d/k", package("real")), ("e.com/d/l", Lookup::Nothing), ("z", Lookup::Nothing)]);
        assert!(world.load().unwrap().vendored);
    }

    #[test]
    fn what_the_go_command_objects_to() {
        let world = World::new(&[".", "./o"], &[("m/q", "real")]);
        world.requires("o", "replace e.com/a => ../x");
        assert!(world.load().is_some());
        world.requires("", "replace e.com/a => ../x");
        assert!(world.load().is_none(), "conflicting replacements");
        world.write("m/go.work", "go 1.22\n\nuse ./gone\n");
        assert!(world.load().is_none());
    }

    #[test]
    fn a_path_that_two_modules_have() {
        let world = World::new(&[".", "./o", "./o2"], &[("m/o/k", "real")]);
        world.requires("o", "");
        world.write("m/o2/go.mod", "module e.com/o2\n");
        world.check(&[("e.com/o/k", package("real"))]);
        world.write("m/o2/go.mod", "module e.com/o\n");
        assert!(world.load().is_none());
        let replaced = |version: &str| {
            world.write("m/go.work", &format!("go 1.22\n\nuse (\n\t.\n\t./o\n)\n\nreplace e.com/o{version} => ./o2\n"));
            world.load()
        };
        assert!(replaced("").is_none());
        assert!(replaced(" v1.0.0").is_some());
    }

    /// `go list -m ...` leaves them out.
    #[test]
    fn modules_with_vendor_in_their_path() {
        let packages = [("m/o/k", "real"), ("cache/e.com/vendor/d@v1.0.0/k", "real"), ("cache/e.com/vendor@v1.0.0/k", "real")];
        let world = World::new(&[".", "./o"], &packages);
        world.write("m/o/go.mod", "module e.com/vendor/o\n");
        world.requires("", "require (\n\te.com/vendor v1.0.0\n\te.com/vendor/d v1.0.0\n)");
        world.downloaded("e.com/vendor/d", "v1.0.0");
        world.downloaded("e.com/vendor", "v1.0.0");
        world.check(&[
            ("e.com/vendor/o/k", Lookup::Nothing),
            ("e.com/vendor/d/k", Lookup::Nothing),
            ("e.com/vendor/k", package("real")),
        ]);
    }

    /// `dirInModuleCache` and `dirIsNestedModule` go by string prefix too.
    #[test]
    fn directories_go_by_string_prefix() {
        let world = World::new(&[".", "../cacheo", "./o"], &[("cacheo/nest/k", "real"), ("m/q", "real")]);
        world.write("cacheo/go.mod", "module e.com/c\n");
        world.write("cacheo/nest/go.mod", "module e.com/zz\n");
        world.requires("o", "");
        world.check(&[("e.com/c/nest/k", package("real")), ("e.com/o/../q", package("real"))]);
    }

    /// The thread that waits for the lister must not format another file in the
    /// meantime: that one would wait for the same workspace, for good.
    #[test]
    fn a_thread_that_waits_takes_up_nothing_else() {
        use rayon::prelude::*;
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        use std::time::Duration;

        struct Run {
            waiting: usize,
            waits: AtomicBool,
            strayed: AtomicBool,
        }
        // There is always another file, and a thread that is free for either.
        fn format<'s>(s: &rayon::Scope<'s>, run: &'s Run) {
            if !run.waits.load(SeqCst) {
                return;
            }
            if rayon::current_thread_index() == Some(run.waiting) {
                run.strayed.store(true, SeqCst);
            }
            s.spawn(|s| format(s, run));
            std::thread::sleep(Duration::from_micros(50));
        }
        let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
        let strays = || {
            let waiting = rayon::current_thread_index().unwrap();
            let run = Run { waiting, waits: AtomicBool::new(true), strayed: AtomicBool::new(false) };
            rayon::scope(|s| {
                s.spawn(|s| format(s, &run));
                let lister = || (0..512).into_par_iter().for_each(|_| std::thread::sleep(Duration::from_micros(100)));
                off_the_pool(|| Some(lister())).unwrap();
                run.waits.store(false, SeqCst);
            });
            run.strayed.into_inner()
        };
        // Once does not always tell.
        assert!((0..10).all(|_| !pool.install(strays)));
    }

    #[test]
    fn a_directory_without_go_files() {
        let world = World::new(&["."], &[]);
        world.write("m/s/a.s", "\n");
        world.write("m/t/README.md", "\n");
        world.check(&[("e.com/m/s", Lookup::Unclear), ("e.com/m/t", Lookup::Nothing)]);
    }
}
