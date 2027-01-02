//! The names of packages by import path: `ModuleResolver.loadPackageNames` of
//! `golang.org/x/tools/internal/imports`, without running the go command.
//!
//! Upstream asks `go list -m ...` for the modules. go.mod says the same when it
//! is up to date and nothing else has a say. Where that is not certain, a name
//! stays out of reach.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use guff::parser::{Mode as ParserMode, PACKAGE_CLAUSE_ONLY, SKIP_OBJECT_RESOLUTION};
use guff::FileSet;
use guff_build::ModFile;

use super::absent::{once, Memo};
use super::workspace::{working_workspace, Lookup, Workspace, C_LIKE};

/// The packages of a module and of those its go.mod requires. Where that is not
/// certain to tell all of the latter, a module nested in the former is looked
/// up in the tree although the build may use another version of it; the name is
/// hardly going to differ.
///
/// The module is that of the working directory where it is certain what upstream
/// makes of that one ([`names_for`]), and that of the file otherwise.
pub(crate) struct ModuleNames {
    pub(super) root: PathBuf,
    pub(super) path: String,
    pub(super) deps: Vec<Dependency>,
    pub(super) ctx: guff_build::Context,
    /// The paths of all the modules that upstream may know of, when go.mod and
    /// go.sum tell them: see [`module_paths`].
    pub(super) modules: Option<Vec<String>>,
    /// Which of the module cache may stand for each of those.
    pub(super) summed: Vec<Summed>,
    /// The module cache, if it is known where that is.
    pub(super) cache: Option<PathBuf>,
    /// The modules that a `replace` puts another module of the module cache in
    /// place of, and the directory of that one, below the cache.
    pub(super) replaced: Vec<(String, String)>,
    /// The workspace of the working directory, which then has the say over all
    /// of the above.
    pub(super) workspace: Option<Arc<Workspace>>,
}

/// Where the packages below an import path are.
pub(crate) struct Dependency {
    /// Empty for the vendor directory.
    pub(super) path: String,
    pub(super) dir: PathBuf,
    /// A `replace` with a directory. A module nested in it is none of its
    /// packages; the module cache holds no nested modules.
    pub(super) local: bool,
}

/// A module of the module cache that go.sum has the sum of.
pub(crate) struct Summed {
    /// The module in the build list, which `path` may replace.
    module: String,
    path: String,
    /// Empty for a directory that replaces it.
    version: String,
}

impl Summed {
    /// Where `findPackage` looks for `import_path` in it: by string prefix, so
    /// `example.com/ab/c` may be `b/c` of `example.com/a`. `None` where that is
    /// not known.
    fn package_dir(&self, cache: Option<&Path>, import_path: &str) -> Option<PathBuf> {
        let rest = import_path.strip_prefix(self.module.as_str())?.trim_start_matches('/');
        if self.version.is_empty() || rest.contains("..") {
            return None;
        }
        Some(guff_build::join_clean(&guff_golist::module_dir(cache?, &self.path, &self.version)?, Path::new(rest)))
    }
}

/// Whether each directory is there where `import_path` might be in one of
/// `summed`, for the key of what was found out with [`ModuleNames`].
pub(crate) fn summed_dirs(summed: &[Summed], cache: Option<&Path>, import_path: &str) -> Vec<bool> {
    let its = summed.iter().filter(|s| import_path.starts_with(&s.module));
    its.map(|s| s.package_dir(cache, import_path).is_some_and(|dir| dir.is_dir())).collect()
}

/// What [`summed_dirs`] takes, for the module at `root`.
pub(crate) fn summed_modules(root: &Path) -> (Vec<Summed>, Option<PathBuf>) {
    (module_paths(root, "").map(|(_, summed)| summed).unwrap_or_default(), mod_cache())
}

impl Dependency {
    pub(crate) fn package_dir(&self, import_path: &str) -> Option<PathBuf> {
        if self.path.is_empty() {
            return Some(self.dir.join(import_path));
        }
        guff_build::module_import_dir(&self.dir, &self.path, import_path)
    }
}

static ELSEWHERE: Memo<ModuleNames> = OnceLock::new();

/// To be called with [`super::forget`].
pub(super) fn forget() {
    super::absent::clear(&ELSEWHERE);
}

/// The names that the files in `dir` may use, and whether they are those that
/// upstream goes by. The go.mod of the file is no substitute for that of the
/// working directory, unless nobody else is there to ask (`alone`).
pub(super) fn names_for(dir: &Path, alone: bool) -> (Option<Arc<ModuleNames>>, bool) {
    if let Some(root) = other_working_module(dir) {
        let names = of_other_module(&root);
        if names.is_some() || !alone {
            let working = names.is_some();
            return (names, working);
        }
    }
    let working = in_working_module(dir);
    let names = ModuleNames::of(dir, working).map(Arc::new);
    let working = working || names.as_ref().is_some_and(|n| n.workspace.is_some());
    (names, working)
}

/// The root of the module of the working directory, for a `dir` outside it: in
/// a module nested in it, say. Upstream resolves names in the former wherever
/// the file is, and the go.mod of the latter has no say. `None` too where both
/// are in the workspace that does.
pub(crate) fn other_working_module(dir: &Path) -> Option<PathBuf> {
    let root = guff_build::find_module_root(&guff_build::getwd().ok()?)?;
    let its = guff_build::find_module_root(dir).and_then(|its| std::fs::canonicalize(its).ok());
    let differs = its != Some(std::fs::canonicalize(&root).ok()?);
    (differs && working_workspace(dir).is_none()).then_some(root)
}

/// The names in the module that [`other_working_module`] gives. `None` where
/// what the go command makes of it is not certain.
pub(crate) fn of_other_module(root: &Path) -> Option<Arc<ModuleNames>> {
    once(&ELSEWHERE, root, |root| {
        // One may be between the working directory and the root.
        let work = crate::context::go_work(&guff_build::getwd().ok()?);
        if !goes_by_go_mod() || work.is_some() {
            return None;
        }
        let names = ModuleNames::of(root, true)?;
        // Upstream leaves the imports as they are if the go command refuses.
        guff_golist::reads_go_mod(root, Path::new(&names.ctx.goroot))?;
        // What starts with the path of the module cache is in it to upstream,
        // and no module nested in another.
        let cache = super::search::module_cache()?;
        let in_cache = root.to_string_lossy().starts_with(&*cache.to_string_lossy());
        if is_out_of_date(root, &cache) {
            return None;
        }
        (!in_cache && (names.modules.is_some() || names.vendor().is_some())).then_some(names)
    })
}

impl ModuleNames {
    /// The vendor directory, if it takes the place of the other modules.
    fn vendor(&self) -> Option<&Path> {
        self.deps.iter().find(|d| d.path.is_empty()).map(|d| d.dir.as_path())
    }

    /// `working`: whether `dir` is [`in_working_module`].
    pub(super) fn of(dir: &Path, working: bool) -> Option<Self> {
        let root = guff_build::find_module_root(dir)?;
        let ctx = guff_build::default_context();
        if let Some(workspace) = working_workspace(dir) {
            let replaced = workspace.replaced.clone();
            let workspace = Some(workspace);
            return Some(Self { root, path: String::new(), deps: Vec::new(), ctx, modules: None, summed: Vec::new(), cache: None, replaced, workspace });
        }
        let go_mod = guff_build::parse_mod_file(&root.join("go.mod")).ok()?;
        let path = go_mod.module_path;
        let cache = if working { mod_cache() } else { None };
        let deps = if working { dependencies_with(&root, cache.as_deref()) } else { Vec::new() };
        let (modules, summed) = if working { module_paths(&root, &path) } else { None }.unzip();
        let summed = summed.unwrap_or_default();
        let replaced = go_mod.replaces.iter().filter(|r| !r.new_version.is_empty()).filter_map(|r| {
            let dir = guff_golist::module_dir(Path::new(""), &r.new_path, &r.new_version)?;
            Some((r.old_path.clone(), dir.to_string_lossy().replace('\\', "/")))
        });
        let replaced = replaced.collect();
        Some(Self { root, path, deps, ctx, modules, summed, cache, replaced, workspace: None })
    }

    /// Whether no module of the build list can hold `import_path`, so that
    /// upstream's `findPackage` finds nothing and the name is the one the path
    /// suggests.
    ///
    /// The build list may have other modules than [`module_paths`], but `go list
    /// -m` tells no directory for one, and upstream ignores it.
    pub(super) fn no_module_provides(&self, import_path: &str) -> bool {
        if let Some(workspace) = &self.workspace {
            return workspace.find(import_path) == Lookup::Nothing;
        }
        if let Some(vendor) = self.vendor() {
            // Then these two are all the modules there are.
            return !self.may_hold(&self.path, import_path) && !vendor.join(import_path).is_dir();
        }
        let Some(modules) = &self.modules else { return false };
        !modules.iter().any(|m| self.may_hold(m, import_path))
    }

    /// Whether `findPackage` may find `import_path` in `module`, one of the
    /// build list.
    fn may_hold(&self, module: &str, import_path: &str) -> bool {
        // By string prefix: `example.com/mx` may be `x` of `example.com/m`.
        let Some(rest) = import_path.strip_prefix(module) else { return false };
        let root = if module == self.path {
            &self.root
        } else {
            match self.deps.iter().find(|d| d.local && d.path == module) {
                Some(dep) => &dep.dir,
                None => return true,
            }
        };
        let dir = guff_build::join_clean(root, Path::new(rest.trim_start_matches('/')));
        // `dirIsNestedModule`.
        dir.is_dir() && dir.ancestors().find(|d| d.join("go.mod").is_file()) == Some(root.as_path())
    }

    pub(super) fn name_of(&self, import_path: &str) -> Option<String> {
        if let Some(workspace) = &self.workspace {
            return match workspace.find(import_path) {
                Lookup::Package(name) => Some(name),
                Lookup::Nothing | Lookup::Unclear => None,
            };
        }
        if let Some(modules) = &self.modules {
            return self.name_by_list(modules, import_path);
        }
        if let Some(name) = self.name_in_tree(import_path) {
            return Some(name);
        }
        if self.vendor().is_some() && self.may_hold(&self.path, import_path) {
            return None;
        }
        self.deps.iter().find_map(|dep| self.name_in(dep, import_path))
    }

    /// `findPackage`, where it is known which `modules` there may be: those with
    /// the most path elements first. `None` too where it might find a package
    /// in one whose directory is not known.
    fn name_by_list(&self, modules: &[String], import_path: &str) -> Option<String> {
        // By string prefix: `example.com/mx` may be `x` of `example.com/m`.
        let slashes = |path: &str| path.matches('/').count();
        let mut holders: Vec<&str> =
            modules.iter().map(String::as_str).filter(|m| import_path.starts_with(m)).collect();
        holders.sort_by_key(|m| std::cmp::Reverse(slashes(m)));
        for alike in holders.chunk_by(|a, b| slashes(a) == slashes(b)) {
            let mut found = Vec::new();
            for module in alike {
                let dep = self.deps.iter().find(|d| d.path == *module);
                let (root, in_tree) = match dep {
                    _ if *module == self.path => (&self.root, true),
                    Some(dep) => (&dep.dir, dep.local),
                    // Only go.sum tells of it, so it is not known whether it is
                    // in the build list, nor in which version.
                    None if self.may_be_in_cache(module, import_path) => return None,
                    None => continue,
                };
                let rest = import_path[module.len()..].trim_start_matches('/');
                if rest.contains("..") {
                    return None;
                }
                let dir = guff_build::join_clean(root, Path::new(rest));
                if !dir.is_dir() || in_tree && guff_build::find_module_root(&dir).as_ref() != Some(root) {
                    continue;
                }
                match self.package_in(&dir) {
                    Some(name) => found.push(name),
                    // `MatchFile` takes those for a package too.
                    None if has_c_like_files(&dir) => return None,
                    None => {}
                }
            }
            // Upstream has those of one length in no certain order.
            match found.len() {
                0 => {}
                1 => return found.pop()?,
                _ => return None,
            }
        }
        None
    }

    /// Whether any version of `module` that go.sum has a sum of has the package
    /// `import_path`. `go list -m` tells no directory for another version.
    fn may_be_in_cache(&self, module: &str, import_path: &str) -> bool {
        self.summed.iter().filter(|s| s.module == module).any(|s| {
            let Some(dir) = s.package_dir(self.cache.as_deref(), import_path) else { return true };
            self.package_in(&dir).is_some() || has_c_like_files(&dir)
        })
    }

    fn name_in_tree(&self, import_path: &str) -> Option<String> {
        let dir = guff_build::module_import_dir(&self.root, &self.path, import_path)?;
        let nested = guff_build::find_module_root(&dir)?;
        if nested != self.root {
            // None of the main module's, and there is but the vendor directory.
            if self.vendor().is_some() {
                return None;
            }
            let path = guff_build::parse_mod_file(&nested.join("go.mod")).ok()?.module_path;
            if guff_build::module_import_dir(&nested, &path, import_path)? != dir {
                return None;
            }
        }
        self.name_of_dir(&dir)
    }

    fn name_in(&self, dep: &Dependency, import_path: &str) -> Option<String> {
        let dir = dep.package_dir(import_path)?;
        if dep.local && guff_build::find_module_root(&dir)? != dep.dir {
            return None;
        }
        self.name_of_dir(&dir)
    }

    fn name_of_dir(&self, dir: &Path) -> Option<String> {
        self.package_in(dir)?
    }

    /// The `matchFile` loop of `findPackage`, and `packageDirToName`: `None`
    /// without a package, `Some(None)` with one that has no name.
    fn package_in(&self, dir: &Path) -> Option<Option<String>> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "go"))
            .collect();
        files.sort();
        let mut buildable = false;
        let mut name = None;
        for path in files {
            let (Some(base), Ok(src)) = (path.file_name().and_then(|n| n.to_str()), std::fs::read(&path))
            else {
                continue;
            };
            buildable = buildable || self.ctx.match_file(base, &src).unwrap_or(false);
            if name.is_none() && !base.ends_with("_test.go") {
                name = package_clause(&src).filter(|n| n != "documentation" && n != "main");
            }
            if buildable && name.is_some() {
                break;
            }
        }
        buildable.then_some(name)
    }
}

/// Whether a module that go.mod requires asks for a later version of another
/// one than go.mod does. The go command then refuses: "updates to go.mod
/// needed". One whose go.mod is not in the module cache is not looked into.
fn is_out_of_date(root: &Path, cache: &Path) -> bool {
    let Ok(go_mod) = guff_build::parse_mod_file(&root.join("go.mod")) else { return true };
    let required: HashMap<&str, &str> =
        go_mod.requires.iter().map(|r| (r.path.as_str(), r.version.as_str())).collect();
    go_mod.requires.iter().any(|req| {
        let its = match replacement(&go_mod, &req.path, &req.version) {
            Some(r) if r.new_version.is_empty() => {
                Some(guff_build::join_clean(root, Path::new(&r.new_path)).join("go.mod"))
            }
            Some(r) => downloaded_go_mod(cache, &r.new_path, &r.new_version),
            None => downloaded_go_mod(cache, &req.path, &req.version),
        };
        let Some(its) = its.and_then(|path| guff_build::parse_mod_file(&path).ok()) else { return false };
        its.requires.iter().any(|r| {
            required.get(r.path.as_str()).is_some_and(|v| guff_golist::compare_versions(&r.version, v).is_gt())
        })
    })
}

fn downloaded_go_mod(cache: &Path, path: &str, version: &str) -> Option<PathBuf> {
    let versions = cache.join("cache/download").join(guff_golist::escape_path(path)?).join("@v");
    Some(versions.join(format!("{}.mod", guff_golist::escape_path(version)?)))
}

fn has_c_like_files(dir: &Path) -> bool {
    let is_one = |name: PathBuf| name.extension().is_some_and(|e| C_LIKE.iter().any(|c| e == *c));
    std::fs::read_dir(dir).is_ok_and(|entries| entries.flatten().any(|e| is_one(e.path())))
}

fn package_clause(src: &[u8]) -> Option<String> {
    let fset = Arc::new(FileSet::new());
    let mode = ParserMode(PACKAGE_CLAUSE_ONLY.0 | SKIP_OBJECT_RESOLUTION.0);
    guff::parser_interface::parse_file(&fset, "", Some(src), mode).ok().map(|f| f.name.name)
}

/// Whether upstream finds the modules in the ordinary way: from the go.mod of
/// the working directory, unless a go.work is in effect.
fn goes_by_go_mod() -> bool {
    let env = go_env(&["GOFLAGS", "GOWORK", "GO111MODULE"]);
    let [flags, work, module_mode] = &env[..] else { return false };
    // `GOWORK=off` too: goimports looks for a vendor directory elsewhere then.
    !["-mod=", "-mod ", "-modfile"].iter().any(|f| flags.contains(f))
        && work.is_empty()
        && module_mode != "off"
}

/// Whether the module that upstream resolves names in, that of the working
/// directory, is the one `dir` is in, and it finds it in the ordinary way.
pub(crate) fn in_working_module(dir: &Path) -> bool {
    if !goes_by_go_mod() {
        return false;
    }
    // By the path the go command knows it by, which may lead through a symlink.
    let root = |dir: &Path| guff_build::find_module_root(dir).map(std::fs::canonicalize);
    match (root(Path::new(".")), root(dir)) {
        (None, None) => true,
        (Some(Ok(cwd)), Some(Ok(dir))) => cwd == dir,
        _ => false,
    }
}

/// The variables as `go env` has them: set, or written by `go env -w`.
fn go_env(names: &[&str]) -> Vec<String> {
    let file = crate::goimports::go_env_file()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_default();
    let written = |name: &str| {
        file.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('=')).unwrap_or("")
    };
    let value = |name: &&str| {
        std::env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| written(name).to_string())
    };
    names.iter().map(value).collect()
}

/// The modules besides that of `root` that `go list -m ...` lists there, the
/// ones with the most path elements first, or the vendor directory that takes
/// their place.
///
/// Missing are those that only the module graph brings in and those whose
/// directory or version is not certain, which may be all of them.
pub(crate) fn dependencies(root: &Path) -> Vec<Dependency> {
    dependencies_with(root, mod_cache().as_deref())
}

fn dependencies_with(root: &Path, cache: Option<&Path>) -> Vec<Dependency> {
    match cache {
        Some(cache) if crate::context::go_work(root).is_none() => dependencies_in(root, cache).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// The module cache, unless only `go env -w` has the GOPATH that it is in.
fn mod_cache() -> Option<PathBuf> {
    match &go_env(&["GOMODCACHE", "GOPATH"])[..] {
        [cache, _] if !cache.is_empty() => Some(PathBuf::from(cache)),
        [_, path] if !path.is_empty() && std::env::var_os("GOPATH").is_none_or(|v| v.is_empty()) => None,
        _ => Some(guff_golist::default_gomodcache()),
    }
}

fn dependencies_in(root: &Path, cache: &Path) -> Option<Vec<Dependency>> {
    let text = std::fs::read_to_string(root.join("go.mod")).ok()?;
    // Spellings that the parser does not read.
    let unread = |line: &str| {
        let line = line.split("//").next().unwrap_or("").trim_start();
        line.contains(['"', '`']) || line.starts_with("replace\t") || line.starts_with("require\t")
    };
    if text.lines().any(unread) {
        return None;
    }
    let go_mod = guff_build::parse_mod_contents(&text).ok()?;

    let vendor = root.join("vendor");
    if vendor.is_dir() {
        // goimports compares the version as if it were a semantic one, which
        // `1.27rc1` is not.
        let go = go_mod.go_version.as_deref()?;
        if !go.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            return None;
        }
        // Used since go1.14, by a module that says it is of that version.
        if guff_gover::compare(go, "1.14") >= 0 {
            let vendored = std::fs::read_to_string(vendor.join("modules.txt")).ok()?;
            return is_consistent(&go_mod, &vendored)
                .then(|| vec![Dependency { path: String::new(), dir: vendor, local: false }]);
        }
    }

    // A module that go.sum does not know is as good as not downloaded.
    let sums = std::fs::read_to_string(root.join("go.sum")).unwrap_or_default();
    let sums: HashSet<(&str, &str)> = sums
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((words.next()?, words.next()?))
        })
        .collect();
    // What the modules in the tree require. go.mod has to require as much, and
    // is out of date if it does not.
    let mut at_least: HashMap<String, Vec<String>> = HashMap::new();
    let mut deps = Vec::new();
    for req in &go_mod.requires {
        let (path, version) = match replacement(&go_mod, &req.path, &req.version) {
            Some(r) if r.new_version.is_empty() => {
                let dir = guff_build::join_clean(root, Path::new(&r.new_path));
                if let Ok(its) = guff_build::parse_mod_file(&dir.join("go.mod")) {
                    for req in its.requires {
                        at_least.entry(req.path).or_default().push(req.version);
                    }
                }
                deps.push((req, Dependency { path: req.path.clone(), dir, local: true }));
                continue;
            }
            Some(r) => (&r.new_path, &r.new_version),
            None => (&req.path, &req.version),
        };
        if sums.contains(&(path.as_str(), version.as_str())) {
            let dir = guff_golist::module_dir(cache, path, version)?;
            deps.push((req, Dependency { path: req.path.clone(), dir, local: false }));
        }
    }
    let mut deps: Vec<Dependency> = deps
        .into_iter()
        .filter(|(req, dep)| {
            dep.local
                || at_least.get(&req.path).is_none_or(|versions| {
                    versions.iter().all(|v| guff_golist::compare_versions(v, &req.version).is_le())
                })
        })
        .map(|(_, dep)| dep)
        .collect();
    deps.sort_by_key(|dep| std::cmp::Reverse(dep.path.matches('/').count()));
    Some(deps)
}

/// The main module and every other that `go list -m` may tell a directory of:
/// those with a directory in their place, and those in the module cache whose
/// contents go.sum has a sum of (it tells none without). `None` where go.mod is
/// spelled in a way the parser does not read, where a workspace or the vendor
/// directory decides instead, or where a directory replaces a module that go.mod
/// does not require (it may be in the build list all the same, and its
/// directory is then searched). With them, what may stand for each in the module
/// cache.
fn module_paths(root: &Path, main: &str) -> Option<(Vec<String>, Vec<Summed>)> {
    if crate::context::go_work(root).is_some() || root.join("vendor").is_dir() {
        return None;
    }
    let text = std::fs::read_to_string(root.join("go.mod")).ok()?;
    let unread = |line: &str| {
        let line = line.split("//").next().unwrap_or("").trim_start();
        line.contains(['"', '`']) || line.starts_with("replace\t") || line.starts_with("require\t")
    };
    if text.lines().any(unread) {
        return None;
    }
    let go_mod = guff_build::parse_mod_contents(&text).ok()?;
    // Nor for that version, as another module in the tree may ask for more.
    let known = |r: &guff_build::Replace| {
        go_mod.requires.iter().any(|req| {
            req.path == r.old_path
                && replacement(&go_mod, &req.path, &req.version).is_some_and(|its| std::ptr::eq(its, r))
        })
    };
    if go_mod.replaces.iter().any(|r| r.new_version.is_empty() && !known(r)) {
        return None;
    }
    let mut paths = vec![main.to_string()];
    let sums = std::fs::read_to_string(root.join("go.sum")).unwrap_or_default();
    let summed: HashSet<(&str, &str)> = sums
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((words.next()?, words.next()?))
        })
        .filter(|(_, version)| !version.ends_with("/go.mod"))
        .collect();
    let there = |r: &&guff_build::Replace| {
        r.new_version.is_empty() || summed.contains(&(r.new_path.as_str(), r.new_version.as_str()))
    };
    let of = |module: &str, path: &str, version: &str| Summed {
        module: module.to_string(),
        path: path.to_string(),
        version: version.to_string(),
    };
    let mut all: Vec<Summed> =
        go_mod.replaces.iter().filter(there).map(|r| of(&r.old_path, &r.new_path, &r.new_version)).collect();
    let used = |(path, version): &&(&str, &str)| replacement(&go_mod, path, version).is_none();
    all.extend(summed.iter().filter(used).map(|(path, version)| of(path, path, version)));
    all.sort_by(|a, b| (&a.module, &a.path, &a.version).cmp(&(&b.module, &b.path, &b.version)));
    paths.extend(all.iter().map(|s| s.module.clone()));
    paths.sort();
    paths.dedup();
    Some((paths, all))
}

fn replacement<'a>(go_mod: &'a ModFile, path: &str, version: &str) -> Option<&'a guff_build::Replace> {
    let find = |version: &str| {
        go_mod.replaces.iter().find(|r| r.old_path == path && r.old_version == version)
    };
    find(version).or_else(|| find(""))
}

/// Whether the go command accepts the vendor directory: `modules.txt` has every
/// module that go.mod requires, marked as such, in that version and with that
/// replacement.
fn is_consistent(go_mod: &ModFile, modules_txt: &str) -> bool {
    let mut explicit = HashSet::new();
    let mut lines = modules_txt.lines().peekable();
    while let Some(line) = lines.next() {
        if line.starts_with("# ") && lines.peek().is_some_and(|next| next.starts_with("## explicit")) {
            explicit.insert(line.split_whitespace().skip(1).collect::<Vec<_>>());
        }
    }
    go_mod.requires.iter().all(|req| {
        let mut words = vec![req.path.as_str(), req.version.as_str()];
        if let Some(r) = replacement(go_mod, &req.path, &req.version) {
            words.extend(["=>", &r.new_path]);
            words.extend(Some(r.new_version.as_str()).filter(|v| !v.is_empty()));
        }
        explicit.contains(&words)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const REQUIRES: &str = "
require (
	example.com/dep v1.0.0
	example.com/dep/sub v1.0.0
	example.com/Upper v1.0.0
	example.com/vee/v2 v2.0.0
	example.com/orig v1.0.0
	example.com/local v0.0.0
	example.com/absent v1.0.0
	example.com/nosum v1.0.0
)
";

    struct Tree(tempfile::TempDir);

    impl Tree {
        fn new() -> Self {
            let tree = Self(tempfile::tempdir().unwrap());
            for (file, name) in [
                ("dep@v1.0.0/weird", "strange"),
                ("dep@v1.0.0/cmd", "main"),
                ("dep@v1.0.0/sub", "outer"),
                ("dep/sub@v1.0.0", "inner"),
                ("!upper@v1.0.0/Loud", "loud"),
                ("vee/v2@v2.0.0", "vee"),
                ("orig@v1.0.0", "orig"),
                ("fork@v1.5.0", "forked"),
                ("nosum@v1.0.0", "nosum"),
            ] {
                tree.write(&format!("mod/example.com/{file}/a.go"), &format!("package {name}\n"));
            }
            tree.write("mod/example.com/dep@v1.0.0/doc/a.go", "package documentation\n");
            tree.write("mod/example.com/dep@v1.0.0/doc/b.go", "package real\n");
            tree.write("mod/example.com/dep@v1.0.0/excluded/a.go", "//go:build never\n\npackage excluded\n");
            tree.write("local/go.mod", "module example.com/local\n");
            tree.write("local/a.go", "package here\n");
            tree.write("local/nested/go.mod", "module example.com/nested\n");
            tree.write("local/nested/a.go", "package nested\n");
            tree.write("m/own/a.go", "package mine\n");
            let sums = ["dep v1.0.0", "dep/sub v1.0.0", "Upper v1.0.0", "vee/v2 v2.0.0", "orig v1.0.0", "fork v1.5.0", "absent v1.0.0", "nosum v1.0.0/go.mod"];
            tree.write("m/go.sum", &sums.map(|s| format!("example.com/{s} h1:x=\n")).concat());
            tree
        }

        fn root(&self) -> PathBuf {
            std::fs::canonicalize(self.0.path()).unwrap()
        }

        fn write(&self, name: &str, text: &str) {
            let path = self.0.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        /// The names in module `m` with this go.mod after its first line.
        fn names(&self, go_mod: &str) -> ModuleNames {
            self.write("m/go.mod", &format!("module example.com/m\n{go_mod}"));
            let root = self.root().join("m");
            let deps = dependencies_in(&root, &self.root().join("mod")).unwrap_or_default();
            let (modules, summed) = module_paths(&root, "example.com/m").unzip();
            let (summed, cache) = (summed.unwrap_or_default(), Some(self.root().join("mod")));
            ModuleNames { root, path: "example.com/m".into(), deps, ctx: guff_build::default_context(), modules, summed, cache, replaced: Vec::new(), workspace: None }
        }

        fn name(&self, go_mod: &str, import: &str) -> Option<String> {
            self.names(go_mod).name_of(&format!("example.com/{import}"))
        }
    }

    // What upstream reports was measured with golangci-lint 2.16.0, over a
    // module cache of this shape. Where it differs from go.mod, `None`.

    #[test]
    fn names_of_required_packages() {
        let tree = Tree::new();
        let names = tree.names(&format!(
            "\ngo 1.20\n{REQUIRES}\nreplace example.com/orig => example.com/fork v1.5.0\nreplace example.com/local => ../local\n"
        ));
        for (path, name) in [
            ("m/own", Some("mine")),
            ("dep/weird", Some("strange")),
            ("dep/excluded", None),
            ("dep/cmd", None),
            ("dep/doc", Some("real")),
            ("dep/none", None),
            // The module with the longer path.
            ("dep/sub", Some("inner")),
            ("Upper/Loud", Some("loud")),
            ("vee/v2", Some("vee")),
            ("orig", Some("forked")),
            ("local", Some("here")),
            ("local/nested", None),
            ("absent", None),
            ("nosum", None),
            ("depths", None),
        ] {
            assert_eq!(names.name_of(&format!("example.com/{path}")).as_deref(), name, "{path}");
        }
    }

    /// By string prefix, `ab/k` of `example.com` may be `b/k` of `example.com/a`,
    /// which only go.sum tells of.
    #[test]
    fn modules_that_only_go_sum_has() {
        const REPLACE: &str = "\nreplace example.com/a => example.com/fork v1.5.0\n";
        for (sums, file, replace, name) in [
            ("a v1.0.0", "a@v1.0.0/a.go", "", Some("real")),
            // Not downloaded, and without a file to build.
            ("a v1.0.0", "other@v1.0.0/a.go", "", Some("real")),
            ("a v1.0.0", "a@v1.0.0/b/k/README", "", Some("real")),
            // It has it, if it is in the build list.
            ("a v1.0.0", "a@v1.0.0/b/k/a.go", "", None),
            ("a v1.0.0", "a@v1.0.0/b/k/a.c", "", None),
            ("a v1.0.0\nexample.com/a v1.1.0", "a@v1.1.0/b/k/a.go", "", None),
            // Of a version without a sum.
            ("a v1.0.0", "a@v1.1.0/b/k/a.go", "", Some("real")),
            // The one in its place counts, and it does not.
            ("fork v1.5.0", "fork@v1.5.0/b/k/a.go", REPLACE, None),
            ("a v1.0.0\nexample.com/fork v1.5.0", "a@v1.0.0/b/k/a.go", REPLACE, Some("real")),
            // With more path elements, so looked at first.
            ("ab/k v1.0.0", "ab/k@v1.0.0/x/a.go", "", Some("real")),
            ("ab/k v1.0.0", "ab/k@v1.0.0/a.go", "", None),
        ] {
            let tree = Tree::new();
            tree.write("mod/example.com/ab@v1.0.0/k/a.go", "package real\n");
            tree.write(&format!("mod/example.com/{file}"), "package other\n");
            tree.write("m/go.sum", &format!("example.com/ab v1.0.0 h1:x=\nexample.com/{} h1:x=\n", sums.replace('\n', " h1:x=\n")));
            let go_mod = format!("\ngo 1.16\n\nrequire example.com/ab v1.0.0\n{replace}");
            assert_eq!(tree.name(&go_mod, "ab/k").as_deref(), name, "{sums} {file} {replace}");
        }
        // What is downloaded later is told apart.
        let tree = Tree::new();
        tree.write("m/go.sum", "example.com/a v1.0.0 h1:x=\n");
        let there = || {
            let names = tree.names("");
            summed_dirs(&names.summed, names.cache.as_deref(), "example.com/ab/k")
        };
        assert_eq!(there(), [false]);
        tree.write("mod/example.com/a@v1.0.0/b/k/a.go", "package other\n");
        assert_eq!(there(), [true]);
    }

    #[test]
    fn replace_goes_by_version() {
        let tree = Tree::new();
        let orig = |replaces: &str| tree.name(&format!("\ngo 1.20\n{REQUIRES}{replaces}"), "orig");
        let both = "replace (\n\texample.com/orig => example.com/dep v1.0.0\n\texample.com/orig v1.0.0 => example.com/fork v1.5.0\n)\n";
        assert_eq!(orig(both).as_deref(), Some("forked"));
        let other = "replace example.com/orig v1.1.0 => example.com/fork v1.5.0\n";
        assert_eq!(orig(other).as_deref(), Some("orig"));
    }

    #[test]
    fn go_mod_that_does_not_tell_leaves_names_unknown() {
        let tree = Tree::new();
        let go_mod = format!("\ngo 1.20\n{REQUIRES}");
        assert_eq!(tree.name(&go_mod, "dep/weird").as_deref(), Some("strange"));
        for replace in ["replace \"example.com/dep\" => ../local\n", "replace\texample.com/dep => ../local\n"] {
            assert_eq!(tree.name(&format!("{go_mod}{replace}"), "dep/weird"), None, "{replace}");
        }
        // A module in the tree requires a later version than go.mod has.
        let local = format!("{go_mod}replace example.com/local => ../local\n");
        for (version, name) in [("v1.0.0", Some("strange")), ("v1.0.1", None), ("v1.0.0-rc.1", Some("strange"))] {
            tree.write("local/go.mod", &format!("module example.com/local\n\nrequire example.com/dep {version}\n"));
            assert_eq!(tree.name(&local, "dep/weird").as_deref(), name, "{version}");
        }
    }

    #[test]
    fn vendor_directory_takes_the_place_of_the_modules() {
        let tree = Tree::new();
        let requires = "require (\n\texample.com/dep v1.0.0\n\texample.com/orig v1.0.0\n)\n\nreplace example.com/orig => example.com/fork v1.5.0\n";
        let go = |version: &str| format!("\n{version}\n{requires}");
        tree.write("m/vendor/example.com/dep/weird/a.go", "package vendored\n");
        let modules_txt = "# example.com/dep v1.0.0\n## explicit; go 1.20\nexample.com/dep/weird\n# example.com/orig v1.0.0 => example.com/fork v1.5.0\n## explicit\n# example.com/orig => example.com/fork v1.5.0\n";
        tree.write("m/vendor/modules.txt", modules_txt);
        assert_eq!(tree.name(&go("go 1.20"), "m/own").as_deref(), Some("mine"));
        assert_eq!(tree.name(&go("go 1.20"), "dep/weird").as_deref(), Some("vendored"));
        assert_eq!(tree.name(&go("go 1.20"), "orig"), None);
        assert_eq!(tree.name(&go("go 1.13"), "dep/weird").as_deref(), Some("strange"));
        for unclear in ["go 1.27rc1", ""] {
            assert_eq!(tree.name(&go(unclear), "dep/weird"), None, "{unclear}");
        }
        for (from, to) in [("dep v1.0.0", "dep v1.1.0"), ("## explicit; go 1.20\n", ""), ("fork v1.5.0\n## ", "fork v1.6.0\n## ")] {
            tree.write("m/vendor/modules.txt", &modules_txt.replace(from, to));
            assert_eq!(tree.name(&go("go 1.20"), "dep/weird"), None, "{to}");
        }
    }
}
