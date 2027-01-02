//! What a formatter's answer is made from, and cache keys that cover it.
//!
//! Most answers follow from the source and the formatter's options. goimports
//! goes on to read the other files of the package when the source alone leaves
//! an import missing, and then the module and what lies outside it. An answer
//! kept under the source's hash alone would outlive a change to those.
//!
//! The keys form a chain, each covering what the one before does and more: the
//! source ([`crate::content_hash`]), [`Contexts::package_key`],
//! [`Contexts::module_key`]. Whether goimports has enough at one step depends
//! on nothing that the key of that step leaves out, so a record can say either
//! what the answer is or that the next key has it
//! ([`crate::fmt_cache::FormatRecord`]).

use std::collections::{BTreeSet, HashMap};
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use guff::parser::{Mode as ParserMode, IMPORTS_ONLY, SKIP_OBJECT_RESOLUTION, SKIP_STAMP_NODE_IDS};
use guff::FileSet;

use crate::content_hash;
use crate::native::goimports::names::{self, Dependency, Summed};
use crate::native::goimports::workspace::working_workspace;

/// What an answer was made from, besides the formatter's options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Basis {
    /// The source.
    Source,
    /// And the other files of its directory.
    Package,
    /// And go.mod, other packages, or an external tool.
    Module,
}

/// The keys of one run's files. What several files share is computed once.
pub(crate) struct Contexts<'a> {
    /// The hashes of the files the run has read, by the path it knows them by.
    known: HashMap<PathBuf, &'a str>,
    /// [`Formatter::outside`](crate::Formatter::outside) of the formatters.
    outside: Box<dyn Fn() -> String + Sync + 'a>,
    outside_id: OnceLock<String>,
    packages: Memo<PathBuf, Package>,
    modules: Memo<(PathBuf, bool), String>,
    dependencies: Memo<PathBuf, Vec<Dependency>>,
    summed: Memo<PathBuf, (Vec<Summed>, Option<PathBuf>)>,
}

/// The `.go` files of a directory.
#[derive(Default)]
struct Package {
    /// Name, content hash, and whether it is a symlink; by name.
    files: Vec<(String, String, bool)>,
    /// Digests of `files` without and with the tests.
    digests: [String; 2],
}

struct Memo<K, V>(Mutex<HashMap<K, Arc<OnceLock<Arc<V>>>>>);

impl<K: Hash + Eq, V> Memo<K, V> {
    fn new() -> Self {
        Self(Mutex::new(HashMap::new()))
    }

    /// `make` runs without the map's lock held, once per key.
    fn get(&self, key: K, make: impl FnOnce() -> V) -> Arc<V> {
        let cell = self.0.lock().unwrap_or_else(|e| e.into_inner()).entry(key).or_default().clone();
        cell.get_or_init(|| Arc::new(make())).clone()
    }
}

/// A hash of `parts` that no other sequence of parts shares.
fn digest<'p>(parts: impl IntoIterator<Item = &'p str>) -> String {
    let mut all = String::new();
    for part in parts {
        all.push_str(&part.len().to_string());
        all.push(':');
        all.push_str(part);
    }
    content_hash(all.as_bytes())
}

/// The hash of a file, or a word for one that cannot be read.
fn file_hash(path: &Path) -> String {
    std::fs::read(path).map_or_else(|_| "unreadable".into(), |src| content_hash(&src))
}

impl<'a> Contexts<'a> {
    pub(crate) fn new(
        known: HashMap<PathBuf, &'a str>,
        outside: impl Fn() -> String + Sync + 'a,
    ) -> Self {
        Self {
            known,
            outside: Box::new(outside),
            outside_id: OnceLock::new(),
            packages: Memo::new(),
            modules: Memo::new(),
            dependencies: Memo::new(),
            summed: Memo::new(),
        }
    }

    /// The key of an answer made from `path`, whose content hash is `hash`, and
    /// the other files of its directory ([`Basis::Package`]).
    pub(crate) fn package_key(&self, path: &Path, hash: &str) -> String {
        let (dir, name, tests) = self.locate(path);
        // goimports leaves the file itself out of the others, by name.
        digest(["package", hash, &name, &self.package(&dir).digests[usize::from(tests)]])
    }

    /// The key of an answer that took more than that ([`Basis::Module`]).
    ///
    /// It covers go.mod and go.work, the packages that this one imports from
    /// the tree (its module, the others of the workspace, a local `replace`,
    /// `vendor`), the external tool and the environment. It does not cover the
    /// module cache, beyond whether the modules that go.mod names are there, or
    /// packages that nothing here imports: goimports looks for a missing one in
    /// those, but the file does not compile then, and golangci-lint, whose cache
    /// goes by a package's dependencies, does not notice them either.
    pub(crate) fn module_key(&self, path: &Path, hash: &str) -> String {
        let (dir, _, tests) = self.locate(path);
        let module = self.modules.get((dir.clone(), tests), || self.module(&dir, tests));
        let outside = self.outside_id.get_or_init(|| (self.outside)());
        digest(["module", &self.package_key(path, hash), &module, outside])
    }

    /// The directory whose files goimports takes for the siblings of `path`,
    /// the file's name, and whether tests are among them.
    fn locate(&self, path: &Path) -> (PathBuf, String, bool) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let files = &self.package(&dir).files;
        let is_symlink = files
            .binary_search_by(|(n, ..)| n.as_str().cmp(&name))
            .is_ok_and(|i| files[i].2);
        if is_symlink {
            // They are those next to the file it leads to.
            if let Some(real) = std::fs::canonicalize(path).ok().as_deref().and_then(Path::parent) {
                dir = real.to_path_buf();
            }
        }
        let tests = name.ends_with("_test.go");
        (dir, name, tests)
    }

    fn package(&self, dir: &Path) -> Arc<Package> {
        self.packages.get(dir.to_path_buf(), || {
            let read = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
            let Ok(entries) = std::fs::read_dir(read) else {
                return Package::default();
            };
            let mut files: Vec<(String, String, bool)> = entries
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if !name.ends_with(".go") {
                        return None;
                    }
                    let path = dir.join(&name);
                    let hash = match self.known.get(&path) {
                        Some(hash) => hash.to_string(),
                        None => file_hash(&path),
                    };
                    let is_symlink = entry.file_type().is_ok_and(|t| t.is_symlink());
                    Some((name, hash, is_symlink))
                })
                .collect();
            files.sort_unstable();
            let digests = [false, true].map(|tests| {
                let these = files.iter().filter(|(name, ..)| tests || !name.ends_with("_test.go"));
                digest(these.flat_map(|(name, hash, _)| [name.as_str(), hash.as_str()]))
            });
            Package { files, digests }
        })
    }

    /// What the files of `dir` can learn from the module they are in.
    fn module(&self, dir: &Path, tests: bool) -> String {
        let start = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
        let start = std::fs::canonicalize(start).unwrap_or_else(|_| start.to_path_buf());
        // For a file outside the module of the working directory, goimports
        // goes by that one all the same.
        let elsewhere = names::other_working_module(&start);
        let root = match &elsewhere {
            Some(root) if names::of_other_module(root).is_some() => Some(root.clone()),
            _ => guff_build::find_module_root(&start),
        };
        let Some(root) = root else {
            return "none".into();
        };
        // One may be below the root of the module.
        let work = go_work(&start);
        let workspace = working_workspace(&start);
        let mut parts = vec![
            file_hash(&root.join("go.mod")),
            work.as_deref().map_or_else(String::new, file_hash),
            // goimports knows the modules of the working directory, and those
            // of go.mod go by these two as well.
            names::in_working_module(&root).to_string(),
            file_hash(&root.join("go.sum")),
            file_hash(&root.join("vendor/modules.txt")),
        ];
        // Where a file is decides which package is the nearest, and whose
        // `internal` ones it may import.
        if let Some(working) = &elsewhere {
            let place = start.strip_prefix(working).unwrap_or(&start);
            parts.push(format!("elsewhere {}", place.display()));
            parts.extend(["go.mod", "go.sum", "vendor/modules.txt"].map(|f| file_hash(&working.join(f))));
            let work = guff_build::getwd().ok().and_then(|cwd| go_work(&cwd));
            parts.push(work.as_deref().map_or_else(String::new, file_hash));
        }
        let dependencies = self.dependencies.get(root.clone(), || names::dependencies(&root));
        let summed = self.summed.get(root.clone(), || names::summed_modules(&root));
        // Of the workspace of the working directory, or of go.mod alone.
        parts.push(workspace.is_some().to_string());
        let modules = local_modules(&root, work.as_deref());
        let vendors: Vec<PathBuf> = [Some(root.as_path()), work.as_deref().and_then(Path::parent)]
            .into_iter()
            .flatten()
            .map(|dir| dir.join("vendor"))
            .filter(|dir| dir.is_dir())
            .collect();
        let mut imports = BTreeSet::new();
        for (name, ..) in &self.package(dir).files {
            if tests || !name.ends_with("_test.go") {
                imports.extend(imports_of(&dir.join(name)));
            }
        }
        for import in imports {
            // A module that is downloaded later has names that were unknown.
            // In a workspace the version hangs on every go.mod, so what comes
            // of the import stands for them.
            parts.extend(workspace.as_ref().map(|w| format!("{:?}", w.find(&import))));
            for dir in dependencies.iter().filter_map(|dep| dep.package_dir(&import)) {
                parts.push(dir.is_dir().to_string());
            }
            // Nor is it known then whether it is one that only go.sum has.
            parts.extend(names::summed_dirs(&summed.0, summed.1.as_deref(), &import).iter().map(bool::to_string));
            let found = modules
                .iter()
                .filter_map(|(path, dir)| guff_build::module_import_dir(dir, path, &import))
                .chain(vendors.iter().map(|dir| dir.join(&import)));
            for found in found {
                parts.push(import.clone());
                // A package's name hangs on which of its files are built, and
                // a module of its own may give it another path.
                parts.push(self.package(&found).digests[1].clone());
                parts.push(match guff_build::find_module_root(&found) {
                    Some(nested) if nested != root => file_hash(&nested.join("go.mod")),
                    _ => String::new(),
                });
            }
        }
        digest(parts.iter().map(String::as_str))
    }
}

/// The go.work file that is in effect for the module at `root`.
pub(crate) fn go_work(root: &Path) -> Option<PathBuf> {
    match std::env::var_os("GOWORK").filter(|v| !v.is_empty()) {
        Some(path) => Some(PathBuf::from(path)).filter(|p| p.is_file()),
        None => root.ancestors().map(|d| d.join("go.work")).find(|p| p.is_file()),
    }
}

/// The modules whose files lie in the tree, by path: that of `root`, those a
/// `replace` puts in a directory, and those the workspace uses.
fn local_modules(root: &Path, work: Option<&Path>) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut roots = vec![root.to_path_buf()];
    // Each file with `replace` directives, parsed, and its directory.
    let mut replacing = Vec::new();
    if let (Some(work), Some(dir)) = (work, work.and_then(Path::parent)) {
        roots.extend(used_dirs(work).into_iter().map(|used| guff_build::join_clean(dir, Path::new(&used))));
        // Its `replace` is go.mod's, but it names no module.
        let text = std::fs::read_to_string(work).unwrap_or_default();
        if let Ok(parsed) = guff_build::parse_mod_contents(&format!("module go.work\n{text}")) {
            replacing.push((dir.to_path_buf(), parsed));
        }
    }
    for root in roots {
        if let Ok(go_mod) = guff_build::parse_mod_file(&root.join("go.mod")) {
            out.push((go_mod.module_path.clone(), root.clone()));
            replacing.push((root, go_mod));
        }
    }
    for (dir, parsed) in replacing {
        for replace in parsed.replaces {
            // Otherwise it is another module's path, and has a version.
            if replace.new_version.is_empty() {
                let new = guff_build::join_clean(&dir, Path::new(&replace.new_path));
                out.push((replace.old_path, new));
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The directories of the `use` directives of a go.work file.
fn used_dirs(work: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(work).unwrap_or_default();
    let mut out = Vec::new();
    let mut in_block = false;
    for line in text.lines() {
        let line = line.split("//").next().unwrap_or("").trim();
        let used = if in_block {
            line
        } else {
            match line.strip_prefix("use") {
                Some(rest) if rest.starts_with([' ', '\t', '(', '"', '`']) => rest.trim(),
                _ => continue,
            }
        };
        match used {
            "" => {}
            "(" => in_block = true,
            ")" => in_block = false,
            dir => out.push(dir.trim_matches(['"', '`']).to_string()),
        }
    }
    out
}

fn imports_of(path: &Path) -> Vec<String> {
    let Ok(src) = std::fs::read(path) else {
        return Vec::new();
    };
    let mode = ParserMode(IMPORTS_ONLY.0 | SKIP_OBJECT_RESOLUTION.0 | SKIP_STAMP_NODE_IDS.0);
    let fset = Arc::new(FileSet::new());
    let Ok(file) = guff::parser_interface::parse_file(&fset, "", Some(&src), mode) else {
        return Vec::new();
    };
    file.imports.iter().map(|i| i.path.value.trim_matches(['"', '`']).to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// What each edit changes: the package key and the module key of `p/a.go`,
    /// and those of `p/a_test.go`.
    #[test]
    fn keys_change_with_what_they_cover() {
        let tmp = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let path = tmp.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("go.mod", "module example.com/m\n");
        write("p/a.go", "package p\n");
        write("p/a_test.go", "package p\n\nimport \"example.com/m/t\"\n");
        write("p/b.go", "package p\n\nimport \"example.com/m/dep\"\n");
        write("dep/d.go", "package dep\n");
        write("t/t.go", "package t\n");
        write("nested/n.go", "package nested\n");
        let keys = || {
            let ctx = Contexts::new(HashMap::new(), || "tool".into());
            ["p/a.go", "p/a_test.go"].map(|name| {
                let path = tmp.path().join(name);
                (ctx.package_key(&path, "h"), ctx.module_key(&path, "h"))
            })
        };
        let mut before = keys();
        assert_eq!(keys(), before);
        let mut changed = |name: &str, text: &str| {
            write(name, text);
            let now = keys();
            let diff = [
                now[0].0 != before[0].0,
                now[0].1 != before[0].1,
                now[1].0 != before[1].0,
                now[1].1 != before[1].1,
            ];
            before = now;
            diff
        };
        assert_eq!(changed("p/b.go", "package p\n\nimport \"example.com/m/dep\" //\n"), [true; 4]);
        assert_eq!(changed("p/c.go", "package p\n"), [true; 4]);
        assert_eq!(changed("p/c_test.go", "package p\n"), [false, false, true, true]);
        assert_eq!(changed("p/readme.md", "text\n"), [false; 4]);
        assert_eq!(changed("go.mod", "module example.com/m\n\ngo 1.27\n"), [false, true, false, true]);
        assert_eq!(changed("go.sum", "example.com/x v1.0.0 h1:x=\n"), [false, true, false, true]);
        assert_eq!(changed("vendor/modules.txt", "# example.com/x v1.0.0\n"), [false, true, false, true]);
        assert_eq!(changed("go.work", "go 1.27\n\nuse .\n"), [false, true, false, true]);
        assert_eq!(changed("dep/d.go", "package other\n"), [false, true, false, true]);
        assert_eq!(changed("dep/go.mod", "module example.com/x\n"), [false, true, false, true]);
        assert_eq!(changed("t/t.go", "package other\n"), [false, false, false, true]);
        // Nothing in the package imports it.
        assert_eq!(changed("nested/n.go", "package other\n"), [false; 4]);
    }

    /// A package that is imported from another module of the tree is covered
    /// however the build comes to it.
    #[test]
    fn module_key_covers_packages_of_other_local_modules() {
        for (layout, package, files) in [
            ("replace", "other/bar/b.go", vec![("m/go.mod", "module example.com/m\n\nreplace example.com/other => ../other\n")]),
            ("use", "other/bar/b.go", vec![("m/go.mod", "module example.com/m\n"), ("go.work", "go 1.27\n\nuse (\n\t./m\n\t\"./other\" // c\n)\n")]),
            ("replace in go.work", "other/bar/b.go", vec![("m/go.mod", "module example.com/m\n"), ("go.work", "go 1.27\n\nuse ./m\n\nreplace example.com/other => ./other\n")]),
            ("vendor", "m/vendor/example.com/other/bar/b.go", vec![("m/go.mod", "module example.com/m\n")]),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let write = |name: &str, text: &str| {
                let path = tmp.path().join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            };
            for (name, text) in files {
                write(name, text);
            }
            write("other/go.mod", "module example.com/other\n");
            write("m/p/a.go", "package p\n\nimport _ \"example.com/other/bar\"\n");
            write(package, "package bar\n");
            let key = || {
                let ctx = Contexts::new(HashMap::new(), String::new);
                ctx.module_key(&tmp.path().join("m/p/a.go"), "h")
            };
            let before = key();
            assert_eq!(key(), before, "{layout}");
            write(package, "package other\n");
            assert_ne!(key(), before, "{layout}");
        }
    }

    #[test]
    fn keys_tell_files_directories_and_tools_apart() {
        let tmp = tempfile::tempdir().unwrap();
        for dir in ["p", "q"] {
            fs::create_dir(tmp.path().join(dir)).unwrap();
            fs::write(tmp.path().join(dir).join("a.go"), "package p\n").unwrap();
        }
        fs::write(tmp.path().join("q/b.go"), "package p\n").unwrap();
        let (a, qa, qb) = (tmp.path().join("p/a.go"), tmp.path().join("q/a.go"), tmp.path().join("q/b.go"));
        let ctx = Contexts::new(HashMap::new(), || "tool".into());
        assert_ne!(ctx.package_key(&a, "h"), ctx.package_key(&qa, "h"));
        assert_ne!(ctx.package_key(&qa, "h"), ctx.package_key(&qb, "h"));
        assert_ne!(ctx.package_key(&a, "h"), ctx.package_key(&a, "i"));
        assert_ne!(ctx.package_key(&a, "h"), ctx.module_key(&a, "h"));
        let other = Contexts::new(HashMap::new(), || "other".into());
        assert_eq!(ctx.package_key(&a, "h"), other.package_key(&a, "h"));
        assert_ne!(ctx.module_key(&a, "h"), other.module_key(&a, "h"));
        // A hash the run already has is the one that reading would give.
        let hash = content_hash(b"package p\n");
        let known = Contexts::new(HashMap::from([(qb, hash.as_str())]), || "tool".into());
        assert_eq!(known.package_key(&qa, "h"), ctx.package_key(&qa, "h"));
    }

    /// The siblings of a symlinked file are those of the file it leads to.
    #[cfg(unix)]
    #[test]
    fn a_symlink_has_the_siblings_of_its_target() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        fs::create_dir(&real).unwrap();
        fs::write(real.join("a.go"), "package p\n").unwrap();
        let link = tmp.path().join("a.go");
        std::os::unix::fs::symlink(real.join("a.go"), &link).unwrap();
        let key = || Contexts::new(HashMap::new(), String::new).package_key(&link, "h");
        let before = key();
        fs::write(real.join("b.go"), "package p\n").unwrap();
        assert_ne!(key(), before);
    }
}
