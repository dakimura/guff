//! Names that no package has: a proof that upstream's search
//! (`ProcessEnvSource.ResolveReferences`) comes back with nothing.
//!
//! A name that looks like a package nobody imports is often no package at all
//! but a variable of a package imported with a dot, or one of another file
//! that `add_globals` passes over. Upstream then searches GOROOT, the tree and
//! all of the module cache for it, finds nothing, and leaves the name alone.
//!
//! It takes a directory for a candidate only if the end of its import path
//! suggests a missing name (`matchesPath`) and its package clause is that
//! name. So where no directory that may have such an import path has that
//! package clause, or those that do lack one of the symbols, there is none.
//! Distances do not matter, and import paths need only be known well enough to
//! miss no candidate: where in doubt, a directory counts under each of the
//! paths it might have.
//!
//! The directories of the module cache are many (180,000 on a developer's
//! machine), but those of a module never change. They are listed once and
//! kept in the cache of guff ([`Index`]).

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use super::names::ModuleNames;
use super::search::{has_all, load_exports, matches_path, module_cache, package_dir_to_name, skipped};

/// Whether no package that upstream's search reaches is called `name` and has
/// all of `symbols`.
///
/// `all` are all the names that are missing; a directory whose path suggests
/// any of them is a candidate for each. `false` when that is not certain.
pub(super) fn is_absent(names: &ModuleNames, all: &[&str], name: &str, symbols: &BTreeSet<String>) -> bool {
    has_package(names, module_cache().as_deref(), all, name, symbols) == Some(false)
}

/// A directory whose package has a name that is missing.
struct Named {
    dir: PathBuf,
    /// The import paths it may have. None for one of GOROOT.
    paths: Vec<String>,
}

fn has_package(
    names: &ModuleNames,
    cache: Option<&Path>,
    all: &[&str],
    name: &str,
    symbols: &BTreeSet<String>,
) -> Option<bool> {
    let has_symbols = |dir: &Path| load_exports(names, dir, true).is_some_and(|e| has_all(&e, symbols));
    // `canonicalize` puts the directory that the build list has for the import
    // path in the place of one, whatever that package is called.
    let gives_symbols = |named: &Named| {
        has_symbols(&named.dir)
            || named.paths.iter().any(|path| {
                dirs_of(names, cache, path).is_none_or(|dirs| dirs.iter().any(|dir| has_symbols(dir)))
            })
    };
    let vendor = is_vendored(names)?;
    if modindex_has(cache?, name)? {
        return Some(true);
    }
    // The vendor directory is below the root.
    let locals: Vec<(&str, &Path)> = match &names.workspace {
        // The vendor directory is one of them.
        Some(w) => w.modules.iter().filter(|m| !m.cached).map(|m| (m.path.as_str(), m.dir.as_path())).collect(),
        None => {
            let locals = names.deps.iter().filter(|d| d.local).map(|d| (d.path.as_str(), d.dir.as_path()));
            std::iter::once((names.path.as_str(), names.root.as_path())).chain(locals).collect()
        }
    };
    let vendor_dir = match &names.workspace {
        Some(w) => w.root.join("vendor"),
        None => names.root.join("vendor"),
    };
    let vendor_dir = vendor_dir.to_string_lossy().replace('\\', "/");
    let mut candidates = Vec::new();
    for (path, dir) in locals {
        let below = once(&LISTS, dir, list)?;
        let shown = dir.to_string_lossy().replace('\\', "/");
        // `findModuleByDir` goes by string prefix, so `/m/vendor_k` is package
        // `k` of the vendor directory `/m/vendor`.
        let of_vendor = |below: &str| format!("{shown}{below}").strip_prefix(&vendor_dir)?.get(1..).map(str::to_string);
        candidates.extend(
            below
                .lines()
                .filter_map(|below| {
                    let of_vendor = if vendor { of_vendor(below) } else { None };
                    let suggested = all.iter().any(|r| {
                        suggests(r, path, below)
                            || suggests(r, &shown, below)
                            || of_vendor.as_deref().is_some_and(|path| matches_path(r, path))
                    });
                    // Its place alone, for a module nested in a replacement.
                    let place = below.trim_matches('/').to_string();
                    let paths = || [Some(import_path(path, below)), Some(place), of_vendor].into_iter().flatten().collect();
                    suggested.then(|| Named { dir: join(dir, below), paths: paths() })
                }),
        );
    }
    if with_name(candidates, name).iter().any(gives_symbols) {
        return Some(true);
    }

    let goroot = Path::new(&names.ctx.goroot).join("src");
    if !goroot.is_absolute() {
        return None;
    }
    let std = once(&INDEXES, &goroot, Index::goroot)?;
    // With a vendor directory, goimports does not walk the module cache.
    let cache = if vendor { None } else { Some(once(&INDEXES, cache?, Index::module_cache)?) };
    for index in std::iter::once(&std).chain(&cache) {
        if all.iter().any(|r| index.named(r, name).iter().any(gives_symbols)) {
            return Some(true);
        }
    }
    let Some(cache) = cache else { return Some(false) };
    // A module that replaces another has the import paths of that one, as do
    // those whose directory starts with its own ([`set_paths`]).
    let mut replacing = Vec::new();
    for (path, dir) in &names.replaced {
        for module in cache.modules_from(dir) {
            let rest = module.dir.get(dir.len() + 1..).unwrap_or_default();
            let path = if rest.is_empty() { path.clone() } else { format!("{path}/{rest}") };
            let below = cache.below(module).lines().filter(|b| all.iter().any(|r| suggests(r, &path, b)));
            replacing.extend(below.map(|b| Named {
                dir: join(&cache.root.join(&module.dir), b),
                paths: vec![import_path(&path, b)],
            }));
        }
    }
    Some(with_name(replacing, name).iter().any(gives_symbols))
}

/// Whether the module has a vendor directory in use. `None` where the
/// directories that upstream walks, or whether it gets to walk any, are not
/// certain: once the go command fails it leaves the imports as they are.
fn is_vendored(names: &ModuleNames) -> Option<bool> {
    let (vendor, switches) = if let Some(workspace) = &names.workspace {
        (workspace.vendored, workspace.switches)
    } else {
        let vendor = names.deps.iter().any(|d| d.path.is_empty());
        if !vendor && names.modules.is_none() {
            return None;
        }
        (vendor, guff_golist::reads_go_mod(&names.root, Path::new(&names.ctx.goroot))?)
    };
    // The GOROOT searched is then the other toolchain's, in the module cache.
    (!vendor || !switches).then_some(vendor)
}

/// Whether the index of the module cache that x/tools keeps (gopls makes it)
/// has a package `name`, `false` without one. Upstream asks it as well, and
/// it goes by the name alone, whatever the path. `None` if it cannot be read.
fn modindex_has(cache: &Path, name: &str) -> Option<bool> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    // `os.UserCacheDir`, or `os.TempDir`.
    let user = if cfg!(target_os = "macos") {
        var("HOME").map(|d| d.join("Library/Caches"))
    } else if cfg!(windows) {
        var("LocalAppData")
    } else {
        var("XDG_CACHE_HOME").or_else(|| Some(var("HOME")?.join(".cache")))
    };
    modindex_in(&user.unwrap_or_else(std::env::temp_dir).join("goimports"), cache, name)
}

fn modindex_in(dir: &Path, cache: &Path, name: &str) -> Option<bool> {
    // `filepath.Abs` of an absolute path, which is `filepath.Clean`.
    if !cache.is_absolute() {
        return None;
    }
    let cache = crate::runner::go_clean(&cache.to_string_lossy());
    let link = dir.join(format!("index-name-0-{}", crate::content_hash(cache.as_bytes())));
    let payload = match std::fs::read_to_string(link) {
        Ok(file) => dir.join(file),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(false),
        Err(_) => return None,
    };
    // Each written once, under a name of its own.
    static READ: Memo<HashSet<String>> = OnceLock::new();
    let packages = once(&READ, &payload, |payload| {
        let mut file = std::io::BufReader::new(std::fs::File::open(payload).ok()?);
        let mut packages = HashSet::new();
        let mut line = Vec::new();
        while { line.clear(); file.read_until(b'\n', &mut line).ok()? } > 0 {
            // `:name,path,dir,version`, before the package's symbols.
            if let Some(entry) = line.strip_prefix(b":") {
                let name = entry.split(|&b| b == b',').next().unwrap_or_default();
                packages.insert(String::from_utf8_lossy(name).into_owned());
            }
        }
        Some(packages)
    })?;
    Some(packages.contains(name))
}

/// What was found out about paths, `None` where that failed.
pub(super) type Memo<T> = OnceLock<Mutex<HashMap<PathBuf, Arc<OnceLock<Option<Arc<T>>>>>>>;

/// `make` of `path`, once until [`forget`]. Others that ask meanwhile wait.
pub(super) fn once<T>(memo: &Memo<T>, path: &Path, make: impl FnOnce(&Path) -> Option<T>) -> Option<Arc<T>> {
    let made = {
        let mut all = memo.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        all.entry(path.to_path_buf()).or_default().clone()
    };
    made.get_or_init(|| make(path).map(Arc::new)).clone()
}

static LISTS: Memo<String> = OnceLock::new();
static INDEXES: Memo<Index> = OnceLock::new();

/// Drops what is known about directories. To be called when files are about
/// to be formatted: `guff watch` does so again and again, and what is in the
/// tree and in the module cache changes in between.
pub(crate) fn forget() {
    clear(&LISTS);
    clear(&INDEXES);
    super::names::forget();
    super::search::forget();
    super::workspace::forget();
}

pub(super) fn clear<T>(memo: &Memo<T>) {
    if let Some(all) = memo.get() {
        all.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

/// Whether an import of `path`, whose name is not known, may go by one of
/// `wanted`: by the name that the path suggests, which upstream falls back to,
/// or by that of a package in any directory where it may look for it.
pub(super) fn may_be_called(names: &ModuleNames, path: &str, wanted: &[&str]) -> bool {
    may_be_called_in(names, module_cache().as_deref(), path, wanted)
}

fn may_be_called_in(names: &ModuleNames, cache: Option<&Path>, path: &str, wanted: &[&str]) -> bool {
    if wanted.contains(&super::fix::import_path_to_assumed_name(path).as_str()) {
        return true;
    }
    let Some(dirs) = dirs_of(names, cache, path) else { return true };
    dirs.iter().filter_map(|dir| package_dir_to_name(dir)).any(|name| wanted.contains(&name.as_str()))
}

/// Where `findPackage` may look for `path`, with every version of a module in
/// the module cache for the one in the build list.
fn dirs_of(names: &ModuleNames, cache: Option<&Path>, path: &str) -> Option<Vec<PathBuf>> {
    is_vendored(names)?;
    if names.workspace.is_some() {
        // It is known where they are looked for, if not which is found.
        return None;
    }
    let vendor = names.deps.iter().find(|d| d.path.is_empty());
    // By string prefix, as `findPackage`.
    let in_module = |module: &str, dir: &Path| Some(join(dir, path.strip_prefix(module)?));
    let mut dirs: Vec<PathBuf> = in_module(&names.path, &names.root).into_iter().collect();
    dirs.extend(names.deps.iter().filter(|d| d.local).filter_map(|d| in_module(&d.path, &d.dir)));
    if let Some(vendor) = vendor {
        dirs.push(join(&vendor.dir, path));
        return Some(dirs);
    }
    let cache = once(&INDEXES, cache?, Index::module_cache)?;
    let modules = cache.modules.iter().map(|m| (m.paths[0].as_str(), m.dir.as_str()));
    let replacing = names.replaced.iter().map(|(path, dir)| (path.as_str(), dir.as_str()));
    dirs.extend(modules.chain(replacing).filter_map(|(module, dir)| in_module(module, &cache.root.join(dir))));
    Some(dirs)
}

/// `matchesPath` for the directory `below` (`/a/b`, or `/` alone) of what has
/// the import path `path`. It looks at the last two elements only.
fn suggests(ident: &str, path: &str, below: &str) -> bool {
    if is_deep(below) {
        return matches_path(ident, below);
    }
    matches_path(ident, &import_path(path, below))
}

fn import_path(path: &str, below: &str) -> String {
    format!("{path}{}", below.trim_end_matches('/'))
}

/// Whether `below` alone has the two elements.
fn is_deep(below: &str) -> bool {
    below.bytes().filter(|&b| b == b'/').nth(1).is_some()
}

fn join(dir: &Path, below: &str) -> PathBuf {
    match below.trim_matches('/') {
        "" => dir.to_path_buf(),
        below => dir.join(below),
    }
}

/// Those of `dirs` whose package is called `name`.
fn with_name(dirs: Vec<Named>, name: &str) -> Vec<Named> {
    let named = on_threads(&dirs, |d| package_dir_to_name(&d.dir).as_deref() == Some(name));
    dirs.into_iter().zip(named).filter_map(|(dir, named)| named.then_some(dir)).collect()
}

/// `f` of each of `items`, in their order.
///
/// On threads of its own: one of rayon's would take up another file while it
/// waits here, and that may wait for what this one is about to find.
fn on_threads<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(items.len().div_ceil(8));
    if threads <= 1 {
        return items.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let work = || {
        let mut out = Vec::new();
        while let Some((i, item)) = {
            let i = next.fetch_add(1, Ordering::Relaxed);
            items.get(i).map(|item| (i, item))
        } {
            out.push((i, f(item)));
        }
        out
    };
    let mut out: Vec<(usize, R)> = std::thread::scope(|s| {
        // Fewer if the system has no more.
        let others: Vec<_> =
            (1..threads).map_while(|_| std::thread::Builder::new().spawn_scoped(s, work).ok()).collect();
        let mut out = work();
        out.extend(others.into_iter().flat_map(|t| t.join().expect("no panic")));
        out
    });
    out.sort_by_key(|(i, _)| *i);
    out.into_iter().map(|(_, r)| r).collect()
}

/// Why the directories below another are not known.
enum Unlisted {
    Symlink,
    Unreadable,
}

/// The directories with `.go` files that `gopathwalk` reaches from `root`, one
/// a line: `/` for itself, `/a/b` for others.
fn list(root: &Path) -> Option<String> {
    let mut out = String::new();
    list_below(root, "", &mut Some(Vec::new()), &mut out).ok()?;
    Some(out)
}

/// `followed` are the targets of the symlinks on the way to `dir`. Without,
/// a directory that is a symlink is [`Unlisted::Symlink`].
fn list_below(
    dir: &Path,
    below: &str,
    followed: &mut Option<Vec<PathBuf>>,
    out: &mut String,
) -> Result<(), Unlisted> {
    let mut has_go = false;
    let mut subdirs = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|_| Unlisted::Unreadable)? {
        let entry = entry.map_err(|_| Unlisted::Unreadable)?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let mut kind = entry.file_type().map_err(|_| Unlisted::Unreadable)?;
        let is_link = kind.is_symlink();
        if is_link {
            // One that leads nowhere is passed over.
            let Ok(target) = std::fs::metadata(entry.path()) else { continue };
            kind = target.file_type();
        }
        // A line break is in no import path, and would be two lines.
        if kind.is_dir() && !skipped(&name) && !name.contains(['\n', '\r']) {
            subdirs.push((name.into_owned(), is_link));
        } else if kind.is_file() && name.ends_with(".go") {
            has_go = true;
        }
    }
    if has_go {
        out.push_str(if below.is_empty() { "/" } else { below });
        out.push('\n');
    }
    for (name, is_link) in subdirs {
        let dir = dir.join(&name);
        if is_link {
            let followed = followed.as_mut().ok_or(Unlisted::Symlink)?;
            let target = std::fs::canonicalize(&dir).map_err(|_| Unlisted::Unreadable)?;
            if followed.contains(&target) {
                continue;
            }
            followed.push(target);
        }
        list_below(&dir, &format!("{below}/{name}"), followed, out)?;
        if is_link {
            followed.as_mut().map(Vec::pop);
        }
    }
    Ok(())
}

/// The package directories of the module cache, or of GOROOT.
struct Index {
    root: PathBuf,
    /// [`list`] of each of the modules.
    text: String,
    /// Sorted.
    modules: Vec<Module>,
    /// The packages of a name in directories whose path suggests a missing
    /// name, by the latter and the former.
    known: Mutex<HashMap<(String, String), Arc<OnceLock<Arc<Vec<Named>>>>>>,
}

struct Module {
    /// Its directory below the root, with slashes: `example.com/!m@v1.0.0`.
    dir: String,
    /// Where its directories are in the text.
    below: std::ops::Range<usize>,
    /// The import paths it may have, or the ends of them. Its own is first.
    paths: Vec<String>,
}

const HEADER: &str = "guff module directories 1\n";
/// Stands for the directories of a module with a symlink to one: what is there
/// may change.
const SYMLINK: &str = "!";

impl Index {
    fn goroot(root: &Path) -> Option<Index> {
        let text = list(root)?;
        let module = Module { dir: String::new(), below: 0..text.len(), paths: vec![String::new()] };
        Some(Index { root: root.to_path_buf(), text, modules: vec![module], known: Default::default() })
    }

    fn module_cache(root: &Path) -> Option<Index> {
        // Not from the tests, whose module caches are temporary.
        let dir = if cfg!(test) { None } else { index_dir() };
        let file = dir.map(|d| d.join(crate::content_hash(root.to_string_lossy().as_bytes())));
        Self::kept_in(file, root)
    }

    /// The one for the module cache `root`. What is new since `file` was
    /// written is listed and added to it.
    fn kept_in(file: Option<PathBuf>, root: &Path) -> Option<Index> {
        if !root.is_absolute() {
            return None;
        }
        let kept_text = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        let kept = parse(&kept_text).unwrap_or_default();
        // With the time its directory was changed: a module does not change,
        // but it may have been listed while something other than the go command
        // put it there, or be replaced by another of the same version.
        let dirs = module_dirs(root)?;
        let stamp = |module: &str| {
            let changed = root.join(module).metadata().and_then(|m| m.modified()).ok()?;
            let since = changed.duration_since(std::time::UNIX_EPOCH).ok()?;
            Some(format!("{module}\t{}", since.as_nanos()))
        };
        let stamps = on_threads(&dirs, |module| stamp(module));

        let is_new = |s: &Option<String>| s.as_ref().is_none_or(|s| !kept.contains_key(s.as_str()));
        let new: Vec<(&String, &Option<String>)> =
            dirs.iter().zip(&stamps).filter(|(_, stamp)| is_new(stamp)).collect();
        let listed = on_threads(&new, |(module, before)| {
            // The go command is unpacking it, or was stopped.
            let unpacked = is_unpacked(root, module);
            let mut out = String::new();
            let below = match list_below(&root.join(module), "", &mut None, &mut out) {
                Ok(()) => Some(out),
                Err(Unlisted::Symlink) => Some(format!("{SYMLINK}\n")),
                Err(Unlisted::Unreadable) => None,
            };
            let whole = unpacked && before.is_some() && stamp(module) == **before;
            (whole, below)
        });
        let mut text = String::with_capacity(kept_text.len());
        let mut keep = HEADER.to_string();
        let mut modules = Vec::with_capacity(dirs.len());
        let mut certain = true;
        let mut listed = listed.into_iter();
        for (dir, stamp) in dirs.iter().zip(&stamps) {
            let stamp = stamp.as_deref().unwrap_or_default();
            let (whole, below) = match kept.get(stamp) {
                Some(below) => (true, Some(Cow::Borrowed(*below))),
                None => listed.next().map(|(whole, below)| (whole, below.map(Cow::Owned)))?,
            };
            certain &= below.as_ref().is_some_and(|b| !b.starts_with(SYMLINK));
            let Some(below) = below else { continue };
            if whole {
                keep.extend([stamp, "\n", &*below]);
            }
            let start = text.len();
            text.push_str(&below);
            modules.push(Module { dir: dir.clone(), below: start..text.len(), paths: Vec::new() });
        }
        if let (Some(file), true) = (file, !new.is_empty() || kept.len() != dirs.len()) {
            keep.push_str("END\n");
            write(&file, &keep);
        }
        if !certain {
            return None;
        }
        set_paths(&mut modules);
        Some(Index { root: root.to_path_buf(), text, modules, known: Default::default() })
    }

    fn below(&self, module: &Module) -> &str {
        &self.text[module.below.clone()]
    }

    /// The modules whose directories start with `dir`.
    fn modules_from<'a>(&'a self, dir: &'a str) -> impl Iterator<Item = &'a Module> {
        let first = self.modules.partition_point(|m| m.dir.as_str() < dir);
        self.modules[first..].iter().take_while(move |m| m.dir.starts_with(dir))
    }

    /// The packages `name` in directories whose import path suggests `ident`.
    fn named(&self, ident: &str, name: &str) -> Arc<Vec<Named>> {
        let known = {
            let mut known = self.known.lock().unwrap_or_else(|e| e.into_inner());
            known.entry((ident.to_string(), name.to_string())).or_default().clone()
        };
        let find = || {
            let mut candidates = Vec::new();
            for module in &self.modules {
                for below in self.below(module).lines() {
                    let suggested = if is_deep(below) {
                        matches_path(ident, below)
                    } else {
                        module.paths.iter().any(|path| suggests(ident, path, below))
                    };
                    if suggested {
                        let is_std = module.dir.is_empty();
                        let paths = module.paths.iter().filter(|_| !is_std).map(|p| import_path(p, below));
                        let dir = join(&self.root.join(&module.dir), below);
                        candidates.push(Named { dir, paths: paths.collect() });
                    }
                }
            }
            Arc::new(with_name(candidates, name))
        };
        known.get_or_init(find).clone()
    }
}

/// Fills in the import paths of the sorted `modules`.
fn set_paths(modules: &mut [Module]) {
    // The modules before the one at hand whose directories, as strings, are
    // prefixes of its own.
    let mut prefixes: Vec<usize> = Vec::new();
    for i in 0..modules.len() {
        let dir = modules[i].dir.clone();
        while prefixes.last().is_some_and(|&p| !dir.starts_with(&modules[p].dir)) {
            prefixes.pop();
        }
        let path = unescape(dir.split('@').next().unwrap_or_default());
        // `findModuleByDir` goes by string prefix as well: with `m@v1.0.0` in
        // the build list, `m@v1.0.0-rc.1/p` is its package `rc.1/p`.
        let rests = prefixes.iter().map(|&p| dir.get(modules[p].dir.len() + 1..).unwrap_or_default().to_string());
        // And where the module cache is in the tree, it is of the main module.
        let paths = [path, dir.clone()].into_iter().chain(rests).collect();
        modules[i].paths = paths;
        prefixes.push(i);
    }
}

/// `module.UnescapePath`: `!m` stands for `M`.
fn unescape(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut upper = false;
    for c in path.chars() {
        if c == '!' {
            upper = true;
            continue;
        }
        out.push(if upper { c.to_ascii_uppercase() } else { c });
        upper = false;
    }
    out
}

/// The directories of the modules in the module cache `root`, below it.
fn module_dirs(root: &Path) -> Option<Vec<String>> {
    if !root.exists() {
        return Some(Vec::new());
    }
    let mut modules = Vec::new();
    let mut level = vec![String::new()];
    while !level.is_empty() {
        let entries = on_threads(&level, |dir| {
            let mut out = Vec::new();
            for entry in std::fs::read_dir(join(root, dir)).ok()? {
                let entry = entry.ok()?;
                let kind = entry.file_type().ok()?;
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if kind.is_symlink() {
                    return None;
                }
                if kind.is_dir() && !name.contains(['\n', '\r']) && !(dir.is_empty() && name == "cache") {
                    out.push(if dir.is_empty() { name.into_owned() } else { format!("{dir}/{name}") });
                }
            }
            Some(out)
        });
        level.clear();
        for dir in entries.into_iter().collect::<Option<Vec<_>>>()?.into_iter().flatten() {
            let is_module = dir.rsplit('/').next().is_some_and(|name| name.contains('@'));
            if is_module { &mut modules } else { &mut level }.push(dir);
        }
    }
    modules.sort();
    Some(modules)
}

/// Whether the go command has put all of `module` there.
pub(super) fn is_unpacked(root: &Path, module: &str) -> bool {
    let (path, version) = module.rsplit_once('@').unwrap_or((module, ""));
    let download = root.join("cache/download").join(path).join("@v");
    let exists = |suffix: &str| download.join(format!("{version}.{suffix}")).exists();
    exists("ziphash") && !exists("partial")
}

/// The modules of a kept index with their stamps, and their directories.
fn parse(text: &str) -> Option<HashMap<&str, &str>> {
    let mut rest = text.strip_prefix(HEADER)?.strip_suffix("END\n")?;
    let mut out = HashMap::new();
    while let Some((module, after)) = rest.split_once('\n') {
        let mut end = 0;
        for line in after.split_inclusive('\n') {
            if !line.starts_with('/') && line.trim_end() != SYMLINK {
                break;
            }
            end += line.len();
        }
        out.insert(module, &after[..end]);
        rest = &after[end..];
    }
    rest.is_empty().then_some(out)
}

/// `$GUFF_CACHE/goimports`, or where that is by default. `None` when it is off.
fn index_dir() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let root = match ["GUFF_CACHE", "GOLANGCI_LINT_CACHE"].iter().find_map(|name| var(name)) {
        Some(dir) => Some(dir).filter(|d| d.is_absolute()),
        None => var("XDG_CACHE_HOME").map(|d| d.join("guff")).or_else(|| {
            if cfg!(target_os = "macos") {
                var("HOME").map(|d| d.join("Library/Caches/guff"))
            } else if cfg!(windows) {
                var("LOCALAPPDATA").map(|d| d.join("guff"))
            } else {
                var("HOME").map(|d| d.join(".cache/guff"))
            }
        }),
    };
    root.map(|d| d.join("goimports"))
}

/// Best-effort. The rename keeps others from reading half of it.
fn write(file: &Path, text: &str) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let Some(dir) = file.parent() else { return };
    let _ = std::fs::create_dir_all(dir);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let tmp = file.with_extension(format!("tmp.{}.{id}", std::process::id()));
    if std::fs::write(&tmp, text).is_err() || std::fs::rename(&tmp, file).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::goimports::workspace::Workspace;

    /// A module `example.com/m` in `m` and a module cache in `cache`. Where
    /// upstream adds an import, or none, was measured with `imports.Process` of
    /// x/tools v0.53.0 (golangci-lint 2.16.0) on the same directories.
    struct World(PathBuf, #[allow(dead_code)] tempfile::TempDir);

    impl World {
        fn new(go_mod: &str, files: &[(&str, &str)]) -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let world = Self(std::fs::canonicalize(tmp.path()).unwrap(), tmp);
            std::fs::create_dir_all(world.0.join("cache")).unwrap();
            world.write("m/go.mod", &format!("module example.com/m\n\ngo 1.22\n\n{go_mod}"));
            for (name, package) in files {
                world.write(name, &format!("package {package}\n\nfunc New() int {{ return 0 }}\n"));
            }
            world
        }

        fn write(&self, name: &str, text: &str) {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        fn names(&self) -> ModuleNames {
            ModuleNames::of(&self.0.join("m"), true).unwrap()
        }

        /// `names`, in a workspace of its own, for which `go` hands over to
        /// another toolchain if it `switches`.
        fn workspace_names(&self, switches: bool) -> ModuleNames {
            self.write("goroot/VERSION", "go1.27.5\n");
            let mut workspace = Workspace::load(&self.0.join("m"), &self.0.join("goroot"), &self.0.join("cache")).unwrap();
            workspace.switches = switches;
            let replaced = workspace.replaced.clone();
            ModuleNames { path: String::new(), deps: Vec::new(), modules: None, replaced, workspace: Some(Arc::new(workspace)), ..self.names() }
        }

        fn has(&self, cache: &str, all: &[&str], name: &str) -> Option<bool> {
            forget();
            has_package(&self.names(), Some(&self.0.join(cache)), all, name, &new())
        }
    }

    /// What the packages have.
    fn new() -> BTreeSet<String> {
        BTreeSet::from(["New".to_string()])
    }

    const NOTHING: &[(&str, &str)] = &[];

    #[test]
    fn a_name_that_no_package_has() {
        for files in [
            NOTHING,
            // The package clause is another, if only by case.
            &[("cache/e.com/x@v1.0.0/k/z.go", "k")],
            // The path does not suggest it.
            &[("cache/e.com/x@v1.0.0/x/z.go", "K")],
            &[("cache/e.com/a@v1.0.0-rc.1/z.go", "K")],
            // No package to import.
            &[("cache/e.com/x@v1.0.0/k/z_test.go", "K")],
            // Not walked.
            &[
                ("cache/e.com/x@v1.0.0/testdata/k/z.go", "K"),
                ("cache/e.com/x@v1.0.0/_x/k/z.go", "K"),
                ("cache/e.com/x@v1.0.0/.x/k/z.go", "K"),
                ("cache/cache/k@v1.0.0/z.go", "K"),
                ("m/testdata/k/z.go", "K"),
            ],
        ] {
            assert_eq!(World::new("", files).has("cache", &["K"], "K"), Some(false), "{files:?}");
        }
    }

    /// The module cache, the other modules of the workspace and what they
    /// replace, but not a module cache that the vendor directory stands for.
    #[test]
    fn a_name_in_a_workspace() {
        let has_with = |files: &[(&str, &str)], vendor: bool, switches: bool| {
            let world = World::new("", files);
            world.write("m/go.work", "go 1.22\n\nuse (\n\t.\n\t../o\n)\n");
            world.write("o/go.mod", "module example.com/o\n\ngo 1.22\n\nrequire e.com/K v1.0.0\n\nreplace e.com/K => e.com/x v1.0.0\n");
            world.write("cache/cache/download/e.com/x/@v/v1.0.0.mod", "module e.com/x\n");
            if vendor {
                let modules = "## workspace\n# e.com/K v1.0.0 => e.com/x v1.0.0\n## explicit\ne.com/K\n# e.com/K => e.com/x v1.0.0\n";
                world.write("m/vendor/modules.txt", modules);
            }
            forget();
            has_package(&world.workspace_names(switches), Some(&world.0.join("cache")), &["K"], "K", &new())
        };
        let has = |files: &[(&str, &str)], vendor: bool| has_with(files, vendor, false);
        assert_eq!(has(NOTHING, false), Some(false));
        assert_eq!(has(&[("o/k/z.go", "K")], false), Some(true));
        assert_eq!(has(&[("cache/e.com/y@v1.0.0/k/z.go", "K")], false), Some(true));
        assert_eq!(has(&[("cache/e.com/x@v1.0.0/z.go", "K")], false), Some(true));
        assert_eq!(has(&[("cache/e.com/x@v1.0.0/z.go", "K")], true), Some(false));
        assert_eq!(has(&[("o/k/z.go", "K")], true), Some(true));
        assert_eq!(has(&[("m/vendor/e.com/k/z.go", "K")], true), Some(true));

        // The GOROOT of another toolchain is in the module cache, which is not
        // looked at with a vendor directory.
        let std = [("cache/golang.org/toolchain@v0.0.1-go1.27.9.linux-amd64/src/k/z.go", "K")];
        assert_eq!(has_with(NOTHING, true, true), None);
        assert_eq!(has_with(&std, true, true), None);
        assert_eq!(has_with(NOTHING, false, true), Some(false));
        assert_eq!(has_with(&std, false, true), Some(true));
    }

    /// Upstream adds an import for each of these.
    #[test]
    fn a_name_that_a_package_has() {
        for (file, name) in [
            ("cache/e.com/x@v1.0.0/params/z.go", "Params"),
            ("cache/e.com/params/v2@v2.0.0/z.go", "Params"),
            ("cache/e.com/go-params@v1.0.0/z.go", "goparams"),
            ("cache/e.com/!k@v1.0.0/z.go", "K"),
            ("m/q/k/z.go", "K"),
        ] {
            let world = World::new("", &[(file, name)]);
            assert_eq!(world.has("cache", &[name], name), Some(true), "{file}");
        }
        // The path need only suggest another of the names that are missing.
        let world = World::new("", &[("cache/e.com/x@v1.0.0/rc/z.go", "K")]);
        assert_eq!(world.has("cache", &["K", "rc"], "K"), Some(true));
        assert_eq!(world.has("cache", &["K"], "K"), Some(false));
    }

    /// Upstream goes on to the next package of the name, and adds none if no
    /// other has the symbols.
    #[test]
    fn a_name_whose_packages_lack_the_symbols() {
        let has = |requires: &str, files: &[(&str, &str)], symbol: &str| {
            let world = World::new(requires, files);
            let sums: String = files.iter().filter_map(|(f, _)| {
                let (path, version) = f.strip_prefix("cache/")?.split_once('@')?;
                Some(format!("{path} {} h1:x=\n", version.split('/').next()?))
            }).collect();
            world.write("m/go.sum", &sums);
            forget();
            let symbols = BTreeSet::from([symbol.to_string()]);
            has_package(&world.names(), Some(&world.0.join("cache")), &["K"], "K", &symbols)
        };
        for file in ["m/k/z.go", "cache/e.com/d@v1.0.0/k/z.go"] {
            assert_eq!(has("", &[(file, "K")], "Zip"), Some(false), "{file}");
            assert_eq!(has("", &[(file, "K")], "New"), Some(true), "{file}");
        }
        // The version in the build list takes the place of the one that has the
        // name, whatever it is called itself: `import "e.com/d/k"`.
        let old = "package K\n";
        for (new, requires) in [
            ("cache/e.com/d@v1.1.0/k/z.go", "require e.com/d v1.1.0\n"),
            // `k` of `e.com/dx`, and `x/k` of `e.com/d`: `import "e.com/dx/k"`.
            ("cache/e.com/d@v1.1.0/x/k/z.go", "require e.com/d v1.1.0\n"),
        ] {
            let world = World::new(requires, &[(new, "other")]);
            let dir = if new.contains("/x/") { "dx" } else { "d" };
            world.write(&format!("cache/e.com/{dir}@v1.0.0/k/z.go"), old);
            world.write("m/go.sum", "e.com/d v1.1.0 h1:x=\n");
            assert_eq!(world.has("cache", &["K"], "K"), Some(true), "{new}");
        }
    }

    #[test]
    fn import_paths_other_than_those_the_directories_suggest() {
        // `import "e.com/K"`.
        let files = [("cache/e.com/zz@v1.0.0/z.go", "K")];
        let replace = "require e.com/K v1.0.0\n\nreplace e.com/K => e.com/zz v1.0.0\n";
        assert_eq!(World::new(replace, &files).has("cache", &["K"], "K"), Some(true));
        assert_eq!(World::new("", &files).has("cache", &["K"], "K"), Some(false));
        let replace = "require e.com/K v0.0.0\n\nreplace e.com/K => ../zz\n";
        assert_eq!(World::new(replace, &[("zz/z.go", "K")]).has("cache", &["K"], "K"), Some(true));

        // `import K "e.com/K/rc.1"`.
        let replace = "require e.com/K v1.0.0\n\nreplace e.com/K => e.com/zz v1.0.0\n";
        let files = [("cache/e.com/zz@v1.0.0-rc.1/z.go", "K"), ("cache/e.com/zz@v1.0.0/z.go", "zz")];
        assert_eq!(World::new(replace, &files).has("cache", &["K"], "K"), Some(true));

        // `import rc1 "e.com/a/rc.1"`, with e.com/a v1.0.0 required.
        let files = [("cache/e.com/a@v1.0.0-rc.1/z.go", "rc1"), ("cache/e.com/a@v1.0.0/z.go", "a")];
        assert_eq!(World::new("", &files).has("cache", &["rc1"], "rc1"), Some(true));
        assert_eq!(World::new("", &files[..1]).has("cache", &["rc1"], "rc1"), Some(false));

        // `import K "example.com/m/.go/mod/e.com/a@v1.0.0-k"`.
        let world = World::new("", &[("m/.go/mod/e.com/a@v1.0.0-k/z.go", "K")]);
        assert_eq!(world.has("m/.go/mod", &["K"], "K"), Some(true));
    }

    #[test]
    fn vendor_directory_takes_the_place_of_the_module_cache() {
        let files = [("cache/e.com/k@v1.0.0/z.go", "K"), ("m/vendor/e.com/a/a.go", "a")];
        let world = World::new("require e.com/a v1.0.0\n", &files);
        world.write("m/vendor/modules.txt", "# e.com/a v1.0.0\n## explicit\ne.com/a\n");
        assert_eq!(world.has("cache", &["K"], "K"), Some(false));
        world.write("m/vendor/e.com/a/k/z.go", "package K\n\nfunc New() {}\n");
        assert_eq!(world.has("cache", &["K"], "K"), Some(true));
        // `import "k"`.
        let odd = World::new("require e.com/a v1.0.0\n", &[("m/vendor/e.com/a/a.go", "a"), ("m/vendor_k/z.go", "K")]);
        odd.write("m/vendor/modules.txt", "# e.com/a v1.0.0\n## explicit\ne.com/a\n");
        assert_eq!(odd.has("cache", &["K"], "K"), Some(true));
        assert!(may_be_called_in(&world.names(), None, "e.com/a/k", &["K"]));
        assert!(!may_be_called_in(&world.names(), None, "e.com/a", &["K"]));
    }

    #[test]
    fn uncertain_where_the_directories_are_not_known() {
        let world = World::new("", NOTHING);
        assert_eq!(has_package(&world.names(), None, &["K"], "K", &new()), None);
        // `go list -m` tells what a workspace is made of.
        world.write("go.work", "go 1.22\n\nuse ./m\n");
        assert_eq!(world.has("cache", &["K"], "K"), None);
        // The go command refuses the go.mod: upstream leaves the file as it is.
        for go_mod in ["frobnicate x\n", "require e.com/a master\n", "toolchain go1.999.0\n\ngo 1.999\n"] {
            assert_eq!(World::new(go_mod, NOTHING).has("cache", &["K"], "K"), None, "{go_mod}");
        }
        // e.com/b may ask for e.com/a v1.2.0, which then is in the build list.
        let two = "require e.com/a v1.0.0\n\nreplace e.com/a v1.0.0 => ../a10\n";
        let files = [("a10/z.go", "a"), ("a12/k/z.go", "K")];
        assert_eq!(World::new(two, &files).has("cache", &["K"], "K"), Some(false));
        let three = format!("{two}\nreplace e.com/a v1.2.0 => ../a12\n");
        assert_eq!(World::new(&three, &files).has("cache", &["K"], "K"), None);
    }

    /// Upstream adds `import K "e.com/zz"` then.
    #[test]
    fn index_of_xtools_goes_by_the_name_alone() {
        let world = World::new("", NOTHING);
        let (dir, cache) = (world.0.join("goimports"), world.0.join("cache"));
        assert_eq!(modindex_in(&dir, &cache, "K"), Some(false));
        let link = format!("goimports/index-name-0-{}", crate::content_hash(cache.to_string_lossy().as_bytes()));
        world.write(&link, "index-0-17");
        assert_eq!(modindex_in(&dir, &cache, "K"), None);
        world.write(&link, "index-0-18");
        let entries = ":K,e.com/zz,e.com/zz@v1.0.0,v1.0.0\nNew F 1\n:k,e.com/k,e.com/k@v1.0.0,v1.0.0\nQ T\n";
        world.write("goimports/index-0-18", &format!("0\n{}\n2026-12-30 00:00:00\n{entries}", cache.display()));
        assert_eq!(modindex_in(&dir, &cache, "K"), Some(true));
        assert_eq!(modindex_in(&dir, &cache, "Q"), Some(false));
    }

    #[test]
    fn names_an_import_may_go_by() {
        let world = World::new(
            "",
            &[("cache/e.com/!b@v1.0.0/win/z_windows.go", "win"), ("cache/e.com/!b@v1.0.0/odd/z.go", "K"), ("m/own/z.go", "K")],
        );
        let names = world.names();
        let may_be = |path: &str| may_be_called_in(&names, Some(&world.0.join("cache")), path, &["K"]);
        assert!(!may_be("e.com/B/win"));
        assert!(!may_be("e.com/b/odd"));
        // Upstream adds `import K "e.com/B/odd"` if a sibling has it.
        assert!(may_be("e.com/B/odd"));
        assert!(may_be("example.com/m/own"));
        // It is nowhere, and then goes by what its path suggests.
        assert!(may_be("e.com/none/K"));
        assert!(!may_be("e.com/none/x"));
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_in_the_tree_are_followed() {
        let world = World::new("", &[("o/z.go", "K"), ("m/q/q.go", "q")]);
        std::os::unix::fs::symlink("nowhere", world.0.join("m/q/broken")).unwrap();
        std::os::unix::fs::symlink("..", world.0.join("m/q/up")).unwrap();
        assert_eq!(world.has("cache", &["K"], "K"), Some(false));
        std::os::unix::fs::symlink("../../o", world.0.join("m/q/k")).unwrap();
        assert_eq!(world.has("cache", &["K"], "K"), Some(true));
    }

    #[test]
    fn index_is_kept_and_kept_up() {
        let world = World::new("", &[("cache/e.com/a@v1.0.0/k/z.go", "K"), ("cache/e.com/b@v1.0.0/z.go", "b")]);
        for module in ["a/@v/v1.0.0", "b/@v/v1.0.0", "a/@v/v1.1.0"] {
            world.write(&format!("cache/cache/download/e.com/{module}.ziphash"), "h1:");
        }
        let (root, file) = (world.0.join("cache"), world.0.join("index/a"));
        let listed = || {
            let index = Index::kept_in(Some(file.clone()), &root).unwrap();
            let of = |m: &Module| format!("{} {}", m.dir, index.below(m).replace('\n', " "));
            index.modules.iter().map(of).collect::<Vec<_>>()
        };
        let (a, b) = ("e.com/a@v1.0.0 /k ", "e.com/b@v1.0.0 / ");
        assert_eq!(listed(), [a, b]);
        // It is not listed again: a module does not change below its root.
        world.write("cache/e.com/a@v1.0.0/k/late/z.go", "package late\n");
        assert_eq!(listed(), [a, b]);
        // One more, one less.
        world.write("cache/e.com/a@v1.1.0/z.go", "package a\n");
        std::fs::rename(root.join("e.com/b@v1.0.0"), world.0.join("gone")).unwrap();
        assert_eq!(listed(), [a, "e.com/a@v1.1.0 / "]);
        assert!(!std::fs::read_to_string(&file).unwrap().contains("e.com/b"));
        // Something new in its root: it was not all there, or is another.
        world.write("cache/e.com/a@v1.0.0/more/z.go", "package more\n");
        assert!(listed()[0].contains("/more "));
        // While the go command unpacks a module, and if it did not.
        for extra in ["partial", "zip"] {
            world.write(&format!("cache/cache/download/e.com/{extra}/@v/v1.0.0.{extra}"), "");
            world.write(&format!("cache/e.com/{extra}@v1.0.0/x/z.go"), "package x\n");
            let last = format!("e.com/{extra}@v1.0.0 /x ");
            assert!(listed().contains(&last));
            assert!(!std::fs::read_to_string(&file).unwrap().contains(&format!("e.com/{extra}@")));
        }
        // Cut short, it is made anew.
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, &text[..text.len() - 6]).unwrap();
        assert!(listed()[0].contains("/k/late "));
    }

    #[cfg(unix)]
    #[test]
    fn module_with_a_symlink_makes_the_module_cache_uncertain() {
        let world = World::new("", &[("cache/e.com/a@v1.0.0/z.go", "a"), ("o/z.go", "K")]);
        std::os::unix::fs::symlink("../../../o", world.0.join("cache/e.com/a@v1.0.0/k")).unwrap();
        world.write("cache/cache/download/e.com/a/@v/v1.0.0.ziphash", "h1:");
        let (root, file) = (world.0.join("cache"), world.0.join("index"));
        for _ in 0..2 {
            assert!(Index::kept_in(Some(file.clone()), &root).is_none());
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("e.com/a@v1.0.0\t") && text.contains("\n!\n"), "{text}");
    }
}
