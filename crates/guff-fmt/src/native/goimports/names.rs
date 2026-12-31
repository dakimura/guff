//! The names of packages by import path: `ModuleResolver.loadPackageNames` of
//! `golang.org/x/tools/internal/imports`, without running the go command.
//!
//! Upstream asks `go list -m ...` for the modules. go.mod says the same when it
//! is up to date and nothing else has a say. Where that is not certain, a name
//! stays out of reach.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use guff::parser::{Mode as ParserMode, PACKAGE_CLAUSE_ONLY, SKIP_OBJECT_RESOLUTION};
use guff::FileSet;
use guff_build::ModFile;

use super::workspace::{working_workspace, Lookup, Workspace};

/// The packages of the module that a file belongs to, of the modules nested in
/// it, and of those its go.mod requires. The first two are looked up in the
/// tree although the build may use another version of them; the name is hardly
/// going to differ.
pub(super) struct ModuleNames {
    pub(super) root: PathBuf,
    pub(super) path: String,
    pub(super) deps: Vec<Dependency>,
    pub(super) ctx: guff_build::Context,
    /// The paths of all the modules that the build list may hold, when go.mod
    /// and go.sum tell them: see [`module_paths`].
    pub(super) modules: Option<Vec<String>>,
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

impl Dependency {
    pub(crate) fn package_dir(&self, import_path: &str) -> Option<PathBuf> {
        if self.path.is_empty() {
            return Some(self.dir.join(import_path));
        }
        guff_build::module_import_dir(&self.dir, &self.path, import_path)
    }
}

impl ModuleNames {
    /// `working`: whether `dir` is [`in_working_module`].
    pub(super) fn of(dir: &Path, working: bool) -> Option<Self> {
        let root = guff_build::find_module_root(dir)?;
        let ctx = guff_build::default_context();
        if let Some(workspace) = working_workspace(dir) {
            let replaced = workspace.replaced.clone();
            let workspace = Some(workspace);
            return Some(Self { root, path: String::new(), deps: Vec::new(), ctx, modules: None, replaced, workspace });
        }
        let go_mod = guff_build::parse_mod_file(&root.join("go.mod")).ok()?;
        let path = go_mod.module_path;
        let deps = if working { dependencies(&root) } else { Vec::new() };
        let modules = if working { module_paths(&root, &path) } else { None };
        let replaced = go_mod.replaces.iter().filter(|r| !r.new_version.is_empty()).filter_map(|r| {
            let dir = guff_golist::module_dir(Path::new(""), &r.new_path, &r.new_version)?;
            Some((r.old_path.clone(), dir.to_string_lossy().replace('\\', "/")))
        });
        let replaced = replaced.collect();
        Some(Self { root, path, deps, ctx, modules, replaced, workspace: None })
    }

    /// Whether no module of the build list can hold `import_path`, so that
    /// upstream's `findPackage` finds nothing and the name is the one the path
    /// suggests.
    ///
    /// `findPackage` goes by `strings.HasPrefix` of the module path. Where the
    /// first element of the import path has no dot, only a module whose path
    /// has none either can be a prefix, and such a module is in the build list
    /// only as the main module or by a `replace` of go.mod: one that the go
    /// command would have to download is refused.
    pub(super) fn no_module_provides(&self, import_path: &str) -> bool {
        if let Some(workspace) = &self.workspace {
            return workspace.find(import_path) == Lookup::Nothing;
        }
        let Some(modules) = &self.modules else { return false };
        let first = import_path.split('/').next().unwrap_or("");
        !first.contains('.') && !modules.iter().any(|m| import_path.starts_with(m.as_str()))
    }

    pub(super) fn name_of(&self, import_path: &str) -> Option<String> {
        if let Some(workspace) = &self.workspace {
            return match workspace.find(import_path) {
                Lookup::Package(name) => Some(name),
                Lookup::Nothing | Lookup::Unclear => None,
            };
        }
        self.name_in_tree(import_path)
            .or_else(|| self.deps.iter().find_map(|dep| self.name_in(dep, import_path)))
    }

    fn name_in_tree(&self, import_path: &str) -> Option<String> {
        let dir = guff_build::module_import_dir(&self.root, &self.path, import_path)?;
        // A nested module has its own path, which need not be the one that its
        // place suggests.
        let nested = guff_build::find_module_root(&dir)?;
        if nested != self.root {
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

    /// The `matchFile` loop of `findPackage`, and `packageDirToName`.
    fn name_of_dir(&self, dir: &Path) -> Option<String> {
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
        name.filter(|_| buildable)
    }
}

fn package_clause(src: &[u8]) -> Option<String> {
    let fset = Arc::new(FileSet::new());
    let mode = ParserMode(PACKAGE_CLAUSE_ONLY.0 | SKIP_OBJECT_RESOLUTION.0);
    guff::parser_interface::parse_file(&fset, "", Some(src), mode).ok().map(|f| f.name.name)
}

/// Whether the module that upstream resolves names in, that of the working
/// directory, is the one `dir` is in, and it finds it in the ordinary way.
pub(crate) fn in_working_module(dir: &Path) -> bool {
    let env = go_env(&["GOFLAGS", "GOWORK", "GO111MODULE"]);
    let [flags, work, module_mode] = &env[..] else { return false };
    // `GOWORK=off` too: goimports looks for a vendor directory elsewhere then.
    if ["-mod=", "-mod ", "-modfile"].iter().any(|f| flags.contains(f))
        || !work.is_empty()
        || module_mode == "off"
    {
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
    if crate::context::go_work(root).is_some() {
        return Vec::new();
    }
    let cache = match &go_env(&["GOMODCACHE", "GOPATH"])[..] {
        [cache, _] if !cache.is_empty() => PathBuf::from(cache),
        // From GOPATH, unless only `go env -w` has that.
        [_, path] if !path.is_empty() && std::env::var_os("GOPATH").is_none_or(|v| v.is_empty()) => {
            return Vec::new();
        }
        _ => guff_golist::default_gomodcache(),
    };
    dependencies_in(root, &cache).unwrap_or_default()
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

/// The main module, what go.mod requires and replaces, and every module that
/// go.sum knows of: a superset of the build list. `None` where go.mod is
/// spelled in a way the parser does not read, where a workspace or the vendor
/// directory decides instead, or where a directory replaces a module that go.mod
/// does not require (it may be in the build list all the same, and its
/// directory is then searched).
fn module_paths(root: &Path, main: &str) -> Option<Vec<String>> {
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
    paths.extend(go_mod.requires.iter().map(|r| r.path.clone()));
    paths.extend(go_mod.replaces.iter().flat_map(|r| [r.old_path.clone(), r.new_path.clone()]));
    let sums = std::fs::read_to_string(root.join("go.sum")).unwrap_or_default();
    paths.extend(sums.lines().filter_map(|line| line.split_whitespace().next()).map(str::to_string));
    paths.sort();
    paths.dedup();
    Some(paths)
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
            let modules = module_paths(&root, "example.com/m");
            ModuleNames { root, path: "example.com/m".into(), deps, ctx: guff_build::default_context(), modules, replaced: Vec::new(), workspace: None }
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
