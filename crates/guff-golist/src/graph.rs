//! The versions a workspace selects: `modload`'s `readModGraph`.
//!
//! A single module's `go.mod` names every version it is built with (from
//! go1.17 on; older ones are `go list`'s). The modules of a `go.work` were each
//! tidied alone, and what one requires can require more of another's: so
//! `go list` reads the `go.mod` files of the dependencies too.

use std::path::{Path, PathBuf};

use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::bail::{Bail, BailReason};
use crate::gosum::{go_mod_sum, GoSum};
use crate::modcache::{module_go_mod, ModCache};
use crate::resolve::version_cmp;
use crate::workspace::Workspace;

/// `module.Version`. A main module's version is empty, and above all others.
type ModVersion = (String, String);

/// `modPruning`: how far the requirements of a module are followed.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Pruning {
    /// Its own only (go1.17: they are all of them), unless it is unpruned.
    Pruned,
    /// All the way down.
    Unpruned,
    /// One level more than `Pruned`: a main module's.
    Workspace,
}

/// `modFileSummary`.
struct Summary {
    unpruned: bool,
    requires: Vec<ModVersion>,
}

/// The build list of a workspace.
pub(crate) struct Selection {
    /// By module path, without the main modules.
    pub versions: FxHashMap<String, String>,
    /// The module versions whose `go.mod` was read. A main module may import
    /// from no other (`from implicitly required module`).
    loaded: FxHashSet<ModVersion>,
}

impl Selection {
    pub fn is_loaded(&self, path: &str, version: &str) -> bool {
        // A lookup by `(&str, &str)` is not to be had of a set of pairs.
        self.loaded.contains(&(path.to_string(), version.to_string()))
    }
}

/// A `go.mod` of the module cache that was read, and its checksum.
struct Downloaded {
    path: String,
    version: String,
    sum: String,
}

struct Graph<'a> {
    workspace: &'a Workspace,
    cache: &'a ModCache,
    /// The version of the Go that lists; no module may ask for a later one.
    toolchain: Option<&'a str>,
    main: FxHashMap<&'a str, ModText>,
    /// What any main module excludes, none may require.
    excluded: FxHashSet<ModVersion>,
    /// Every path some `replace` names, whatever the version.
    replaced: FxHashSet<&'a str>,
    selected: FxHashMap<String, String>,
    summaries: FxHashMap<ModVersion, Summary>,
    queued: FxHashSet<(ModVersion, Pruning)>,
}

/// The `go.mod` files of a workspace, by module path, and whether they and
/// `go.work` are ones that `go list` takes together.
fn read_mains(workspace: &Workspace) -> Result<FxHashMap<&str, ModText>, Bail> {
    let modules = &workspace.modules;
    // `module ./a listed in go.work file requires go >= 1.22`.
    let work_go = workspace.go_version.as_deref().unwrap_or("1.18");
    if let Some(m) = modules.iter().find(|m| {
        let go = m.mod_file.go_version.as_deref().unwrap_or("1.16");
        guff_gover::compare(go, "1.21") >= 0 && guff_gover::compare(go, work_go) > 0
    }) {
        return Err(Bail::new(BailReason::GoWork, format!("{} requires a later go than go.work", m.dir.display())));
    }
    // `workspace` has read these files, without looking closely.
    read_main(&workspace.root.join("go.work"))?;
    modules
        .par_iter()
        .map(|m| Ok((m.mod_file.module_path.as_str(), read_main(&m.dir.join("go.mod"))?)))
        .collect()
}

/// What is left of [`select`] with a `vendor/`, which has no graph to load.
pub(crate) fn check_mains(workspace: &Workspace) -> Result<(), Bail> {
    read_mains(workspace).map(|_| ())
}

/// `readModGraph` with `workspace` pruning.
///
/// Bails where `go list` has something to download or to say.
pub(crate) fn select(
    workspace: &Workspace,
    cache: &ModCache,
    toolchain: Option<&str>,
    sums: Option<&GoSum>,
) -> Result<Selection, Bail> {
    let modules = &workspace.modules;
    let main = read_mains(workspace)?;
    let mut graph = Graph {
        workspace,
        cache,
        toolchain,
        excluded: main.values().flat_map(|m| &m.excludes).cloned().collect(),
        replaced: workspace
            .replaces
            .iter()
            .chain(modules.iter().flat_map(|m| &m.mod_file.replaces))
            .map(|r| r.old_path.as_str())
            .collect(),
        selected: main.keys().map(|path| (path.to_string(), String::new())).collect(),
        main,
        summaries: FxHashMap::default(),
        queued: FxHashSet::default(),
    };
    let roots: Vec<ModVersion> = graph.main.keys().map(|path| (path.to_string(), String::new())).collect();
    graph.load(roots.iter().map(|m| (m.clone(), Pruning::Workspace)).collect(), sums)?;
    graph.reload(roots, sums)?;

    let Graph { main, mut selected, summaries, .. } = graph;
    selected.retain(|path, _| !main.contains_key(path.as_str()));
    Ok(Selection { versions: selected, loaded: summaries.into_keys().collect() })
}

impl Graph<'_> {
    /// `enqueue`, a level of the graph at a time.
    fn load(&mut self, mut level: Vec<(ModVersion, Pruning)>, sums: Option<&GoSum>) -> Result<(), Bail> {
        loop {
            level.retain(|item| self.queued.insert(item.clone()));
            if level.is_empty() {
                return Ok(());
            }
            let mut unread: Vec<&ModVersion> =
                level.iter().map(|(m, _)| m).filter(|m| !self.summaries.contains_key(*m)).collect();
            unread.sort();
            unread.dedup();
            let read = unread
                .into_par_iter()
                .map(|m| Ok((m.clone(), self.summary(&m.0, &m.1)?)))
                .collect::<Result<Vec<_>, Bail>>()?;
            for (m, (summary, downloaded)) in read {
                if let (Some(sums), Some(d)) = (sums, downloaded) {
                    sums.check_read_go_mod(&d.path, &d.version, &d.sum)?;
                }
                for (path, version) in &summary.requires {
                    match self.selected.get_mut(path) {
                        None => {
                            self.selected.insert(path.clone(), version.clone());
                        }
                        Some(selected) if is_above(version, selected) => selected.clone_from(version),
                        Some(_) => {}
                    }
                }
                self.summaries.insert(m, summary);
            }
            let mut next = Vec::new();
            for (m, pruning) in level {
                let summary = &self.summaries[&m];
                if pruning == Pruning::Pruned && !summary.unpruned {
                    continue;
                }
                let below = if pruning == Pruning::Unpruned || summary.unpruned {
                    Pruning::Unpruned
                } else {
                    Pruning::Pruned
                };
                next.extend(summary.requires.iter().map(|r| (r.clone(), below)));
            }
            level = next;
        }
    }

    /// Follow what is selected above the version it was required at like a main
    /// module: what the lower version requires says nothing about it.
    fn reload(&mut self, roots: Vec<ModVersion>, sums: Option<&GoSum>) -> Result<(), Bail> {
        let mut paths: FxHashSet<String> = roots.into_iter().map(|(path, _)| path).collect();
        let mut seen: FxHashSet<ModVersion> = FxHashSet::default();
        loop {
            let mut needed: FxHashSet<ModVersion> = FxHashSet::default();
            for path in &paths {
                let m = (path.clone(), self.selected[path].clone());
                if !seen.contains(&m) {
                    needed.insert(m);
                    continue;
                }
                for (path, version) in self.summaries.get(&m).map_or(&[][..], |s| &s.requires) {
                    let selected = &self.selected[path];
                    // Not a main module: to `gover.ModCompare`, unlike to the
                    // selection, no version is the lowest one.
                    if !selected.is_empty() && is_above(selected, version) {
                        let m = (path.clone(), selected.clone());
                        if !seen.contains(&m) {
                            needed.insert(m);
                        }
                    }
                }
            }
            if needed.is_empty() {
                return Ok(());
            }
            paths.extend(needed.iter().map(|(path, _)| path.clone()));
            seen.extend(needed.iter().cloned());
            self.load(needed.into_iter().map(|m| (m, Pruning::Workspace)).collect(), sums)?;
        }
    }

    /// `goModSummary`.
    fn summary(&self, path: &str, version: &str) -> Result<(Summary, Option<Downloaded>), Bail> {
        let dependency;
        let mut downloaded = None;
        let text = match self.main.get(path) {
            Some(main) if version.is_empty() => main,
            _ => {
                (dependency, downloaded) = self.dependency(path, version)?;
                &dependency
            }
        };
        let summary = Summary {
            // `pruningForGoVersion`.
            unpruned: text.go.as_deref().is_none_or(|go| guff_gover::compare(go, "1.17") < 0),
            requires: text.requires.iter().filter(|r| !self.excluded.contains(*r)).cloned().collect(),
        };
        Ok((summary, downloaded))
    }

    fn dependency(&self, path: &str, version: &str) -> Result<(ModText, Option<Downloaded>), Bail> {
        let replace =
            if self.replaced.contains(path) { self.workspace.replacement(path, version) } else { None };
        let (file, declared): (Option<PathBuf>, &[&str]) = match replace {
            // Anything goes in a directory.
            Some((r, anchor)) if r.new_version.is_empty() => {
                (Some(guff_build::join_clean(anchor, Path::new(&r.new_path)).join("go.mod")), &[])
            }
            Some((r, _)) => (module_go_mod(&self.cache.root, &r.new_path, &r.new_version), &[path, &r.new_path]),
            None => (module_go_mod(&self.cache.root, path, version), &[path]),
        };
        let file = file.ok_or_else(|| {
            Bail::new(BailReason::UnresolvedImport, format!("cannot escape {path}@{version}"))
        })?;
        let text = std::fs::read_to_string(&file).map_err(|e| {
            Bail::new(BailReason::ModuleNotInCache, format!("{path}@{version}: {}: {e}", file.display()))
        })?;
        // A directory has no checksum.
        let downloaded = match replace {
            Some((r, _)) if r.new_version.is_empty() => None,
            Some((r, _)) => Some((&*r.new_path, &*r.new_version)),
            None => Some((path, version)),
        };
        let downloaded = downloaded.map(|(path, version)| Downloaded {
            path: path.to_string(),
            version: version.to_string(),
            sum: go_mod_sum(text.as_bytes()),
        });
        Ok((read_dependency(&file, &text, declared, self.toolchain)?, downloaded))
    }
}

/// `declared` has the paths the module may say it has; none is no matter.
fn read_dependency(file: &Path, text: &str, declared: &[&str], toolchain: Option<&str>) -> Result<ModText, Bail> {
    let dep = parse(text, false).map_err(|line| unread(file, line))?;
    if !declared.is_empty() && !declared.contains(&dep.module.as_str()) {
        return Err(Bail::new(
            BailReason::Io,
            format!("{} declares its path as {:?}", file.display(), dep.module),
        ));
    }
    check_go(file, dep.go.as_deref(), toolchain)?;
    Ok(dep)
}

fn read_main(file: &Path) -> Result<ModText, Bail> {
    let text = std::fs::read_to_string(file)
        .map_err(|e| Bail::new(BailReason::Io, format!("{}: {e}", file.display())))?;
    parse(&text, true).map_err(|line| unread(file, line))
}

fn unread(file: &Path, line: &str) -> Bail {
    Bail::new(BailReason::Io, format!("{}: `{line}` is `go list`'s to read", file.display()))
}

/// `TooNewError`: from go1.21 on the `go` line asks for a Go that new.
fn check_go(file: &Path, go: Option<&str>, toolchain: Option<&str>) -> Result<(), Bail> {
    let Some(go) = go.filter(|go| guff_gover::compare(go, "1.21") >= 0) else {
        return Ok(());
    };
    if toolchain.is_none_or(|toolchain| guff_gover::compare(go, toolchain) > 0) {
        return Err(Bail::new(BailReason::Io, format!("{} requires go {go}", file.display())));
    }
    Ok(())
}

/// `goModSummary` of a module nothing was selected by, once a package of it is
/// needed. `dir` is where it was extracted.
pub(crate) fn check_implicit(dir: &Path, declared: &[&str], toolchain: Option<&str>) -> Result<(), Bail> {
    let file = dir.join("go.mod");
    // One made up for a module without has nothing to object to.
    let Ok(text) = std::fs::read_to_string(&file) else {
        return Ok(());
    };
    read_dependency(&file, &text, declared, toolchain).map(drop)
}

/// `cmpVersion`: the empty version, a main module's, is the highest.
fn is_above(version: &str, than: &str) -> bool {
    version != than && !than.is_empty() && (version.is_empty() || version_cmp(version, than).is_gt())
}

/// What a `go.mod` has that matters here.
#[derive(Debug, Default, PartialEq, Eq)]
struct ModText {
    module: String,
    go: Option<String>,
    requires: Vec<ModVersion>,
    /// Of a main module only: `ParseLax` does not read a dependency's.
    excludes: Vec<ModVersion>,
}

/// `modfile.ParseLax`, or with `main` as much of `modfile.Parse` (and of
/// `ParseWork`) as [`Workspace`] needs to have read the file right.
///
/// `Err` holds a line that is not plain enough to be sure of. Lines that say
/// nothing about requirements are passed over, as `ParseLax` does with those
/// it does not know.
fn parse(text: &str, main: bool) -> Result<ModText, &str> {
    let mut out = ModText::default();
    let mut block: Option<(String, &str)> = None;
    for line in text.lines() {
        let code = line.split("//").next().unwrap_or("");
        let spaced = code.replace('(', " ( ").replace(')', " ) ");
        let mut words: Vec<&str> = spaced.split_whitespace().collect();
        let verb = match &block {
            Some(_) if words == [")"] => {
                block = None;
                continue;
            }
            Some((verb, _)) => verb.clone(),
            None if words.is_empty() => continue,
            None => words.remove(0).to_string(),
        };
        if block.is_none() && words == ["("] {
            block = Some((verb, line.trim()));
            continue;
        }
        if (block.is_some() && words.is_empty()) || (block.is_none() && words == ["(", ")"]) {
            continue;
        }
        let entry = |path: &str, version: &str| {
            let (path, canonical) = (unquote(path)?, canonical(version)?);
            // In a main module `go list` looks up what `v1` is.
            (is_of_path_major(&canonical, path)? && (!main || unquote(version) == Some(&canonical)))
                .then(|| (path.to_string(), canonical))
        };
        match (verb.as_str(), &words[..]) {
            ("require", [path, version]) => out.requires.push(entry(path, version).ok_or(line.trim())?),
            ("exclude", [path, version]) if main => out.excludes.push(entry(path, version).ok_or(line.trim())?),
            ("module", [path]) if out.module.is_empty() => {
                out.module = unquote(path).ok_or(line.trim())?.to_string();
            }
            ("go", [version]) if out.go.is_none() && block.is_none() => {
                out.go = Some(go_version(version).ok_or(line.trim())?);
            }
            ("require" | "module" | "go", _) => return Err(line.trim()),
            ("exclude", _) if main => return Err(line.trim()),
            // Read by others, who take neither a quote nor a tab for one.
            ("replace" | "use", _)
                if main && (code.contains(['"', '`']) || code.trim_start().starts_with(&format!("{verb}\t"))) =>
            {
                return Err(line.trim());
            }
            _ => {}
        }
    }
    block.map_or(Ok(out), |(_, line)| Err(line))
}

/// `module.CheckPathMajor` of the major version in the path itself, `None` for
/// a path that `module.SplitPathVersion` refuses.
pub(crate) fn is_of_path_major(version: &str, path: &str) -> Option<bool> {
    let major = version.split('.').next()?;
    let digits = |s: &str| s.len() - s.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    if path.starts_with("gopkg.in/") {
        let path = path.strip_suffix("-unstable").unwrap_or(path);
        let (rest, number) = path.split_at(path.len() - digits(path));
        if !rest.ends_with(".v") || number.is_empty() || (number.starts_with('0') && number != "0") {
            return None;
        }
        return Some(major[1..] == *number || (number == "1" && version.starts_with("v0.0.0-")));
    }
    let tail = path.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let number = &path[tail.len()..];
    if number.is_empty() || !tail.ends_with("/v") {
        return Some(major == "v0" || major == "v1" || version.ends_with("+incompatible"));
    }
    if number.contains('.') || number.starts_with('0') || number == "1" {
        return None;
    }
    Some(major[1..] == *number)
}

/// `parseString`, for the strings that have nothing in them to escape.
fn unquote(word: &str) -> Option<&str> {
    let inner = match word.as_bytes() {
        [b'"', .., b'"'] | [b'`', .., b'`'] if word.len() > 1 => &word[1..word.len() - 1],
        _ => word,
    };
    (!inner.is_empty() && !inner.contains(['"', '`', '\\', '\''])).then_some(inner)
}

/// `module.CanonicalVersion`: `v1` is `v1.0.0`, and of what follows a `+` only
/// `incompatible` stays.
pub(crate) fn canonical(word: &str) -> Option<String> {
    let version = unquote(word)?;
    let (version, build) = version.split_once('+').unwrap_or((version, ""));
    let (core, pre) = version.find('-').map_or((version, ""), |i| version.split_at(i));
    let numbers: Vec<&str> = core.strip_prefix('v')?.split('.').collect();
    let is_number = |s: &&str| s.bytes().all(|c| c.is_ascii_digit()) && (*s == "0" || !s.starts_with('0')) && !s.is_empty();
    let is_word = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-');
    let is_field = |s: &str| {
        is_word(s) && (s == "0" || !s.starts_with('0') || !s.bytes().all(|c| c.is_ascii_digit()))
    };
    if !(pre.is_empty() || pre[1..].split('.').all(is_field)) || !(build.is_empty() || build.split('.').all(is_word)) {
        return None;
    }
    // Short of three numbers there is nothing else to follow.
    let plain = pre.is_empty() && build.is_empty();
    if numbers.len() > 3 || (numbers.len() < 3 && !plain) || !numbers.iter().all(is_number) {
        return None;
    }
    let zeros = ".0".repeat(3 - numbers.len());
    let build = if build == "incompatible" { "+incompatible" } else { "" };
    Some(format!("{core}{zeros}{pre}{build}"))
}

/// The version of a `go` line. In a dependency one like `1.12.x` or
/// `v1.13-beta` is read as `1.12` and `1.13` (`laxGoVersionRE`).
fn go_version(word: &str) -> Option<String> {
    if word.contains('.') && guff_gover::is_valid(word) {
        return Some(word.to_string());
    }
    let word = word.strip_prefix('v').unwrap_or(word);
    let (major, rest) = word.split_once('.')?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let version = format!("{major}.{}", &rest[..digits]);
    (digits > 0 && digits < rest.len() && guff_gover::is_valid(&version)).then_some(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn requires(text: &str) -> Vec<String> {
        parse(text, false).unwrap().requires.into_iter().map(|(p, v)| format!("{p}@{v}")).collect()
    }

    #[test]
    fn a_dependency_is_read_as_parse_lax_reads_it() {
        let text = "module \"ex.com/a\" // import\n\ngo 1.12\r\n\nrequire (\n\t\"ex.com/b\" v1.0.0\n\
                    \tex.com/c v0.0.0-20160105164936-4f90aeace3a2 // indirect\n\n\t// ex.com/no v1.0.0\n)\n\
                    require\tex.com/d v2.0.0+incompatible\nrequire(\n\tgo.ex.com/e v1.2.3-RC1\n)\nrequire ()\n\
                    exclude (\n\tex.com/b v1.0.0\n)\nreplace ex.com/b => ../b\nunknown thing here\n\
                    retract [v1.0.0, v1.1.0]\n";
        let dep = parse(text, false).unwrap();
        assert_eq!((dep.module.as_str(), dep.go.as_deref()), ("ex.com/a", Some("1.12")));
        assert_eq!(
            requires(text),
            [
                "ex.com/b@v1.0.0",
                "ex.com/c@v0.0.0-20160105164936-4f90aeace3a2",
                "ex.com/d@v2.0.0+incompatible",
                "go.ex.com/e@v1.2.3-RC1"
            ]
        );
        assert_eq!(parse("module (\n\tex.com/a\n)\n", false).unwrap().module, "ex.com/a");
    }

    #[test]
    fn what_is_not_plain_is_left_to_go_list() {
        for line in [
            "require ex.com/b",
            "require ex.com/b v1.2-rc1",
            "require ex.com/b v1.2.3.4",
            "require ex.com/b v1.02.3",
            "require ex.com/b master",
            "require \"ex.com\\x2fb\" v1.0.0",
            "require ex.com/b v1.0.0 v1.1.0",
            "go 1",
            "go",
            "go latest",
            "module a b",
            "require ex.com/b v1.0.0-",
            "require ex.com/b v1.0.0-01",
            "require ex.com/b v1.0.0-a..b",
            "require ex.com/b v2.0.0",
            "require ex.com/b/v2 v1.0.0",
            "require ex.com/b/v1 v1.0.0",
            "require gopkg.in/b v1.0.0",
            "require gopkg.in/b.v2 v1.0.0",
            "require (",
        ] {
            assert_eq!(parse(&format!("{line}\n"), false), Err(line));
        }
        assert!(parse("go 1.20\ngo 1.21\n", false).is_err());
        assert!(parse("module a\nmodule b\n", false).is_err());
    }

    #[test]
    fn a_main_module_is_read_closely() {
        let text = "module ex.com/a\n\nrequire ()\ntool (\n\tex.com/t\n)\nexclude\tex.com/b v1.0.0\n\
                    exclude (\n\t\"ex.com/c\" v1.1.0\n)\nreplace ex.com/b => ../b\n";
        let main = parse(text, true).unwrap();
        assert!(main.requires.is_empty());
        let excluded = [("ex.com/b", "v1.0.0"), ("ex.com/c", "v1.1.0")].map(|(p, v)| (p.to_string(), v.to_string()));
        assert_eq!(main.excludes, excluded);
        for line in [
            "require ex.com/b v1",
            "exclude ex.com/b",
            "replace \"ex.com/b\" => ../b",
            "replace ex.com/b => \"../b\"",
            "replace\tex.com/b => ../b",
            "use \"./b\"",
        ] {
            assert_eq!(parse(&format!("{line}\n"), true), Err(line));
            assert_eq!(parse(&format!("{line}\n"), false).is_ok(), true, "{line}");
        }
        let conflict = "require (\n\tex.com/b v1.0.0\n=======\n\tex.com/b v1.1.0\n)\n";
        assert_eq!(parse(conflict, true), Err("======="));
    }

    #[test]
    fn a_version_goes_with_the_path() {
        for (path, version) in [
            ("ex.com/b", "v0.1.0"),
            ("ex.com/b", "v3.0.0+incompatible"),
            ("ex.com/b/v3", "v3.1.0"),
            ("ex.com/b/v12", "v12.0.0"),
            ("ex.com/rev2", "v1.0.0"),
            ("ex.com/1.2", "v1.0.0"),
            ("gopkg.in/check.v1", "v0.0.0-20161208181325-20d25e280405"),
            ("gopkg.in/check.v1", "v1.0.0-20180628173108-788fd7840127"),
            ("gopkg.in/yaml.v3", "v3.0.1"),
            ("gopkg.in/b.v2-unstable", "v2.0.0"),
        ] {
            assert_eq!(is_of_path_major(version, path), Some(true), "{path} {version}");
        }
    }

    #[test]
    fn versions_are_made_canonical() {
        for (word, want) in [
            ("v1", "v1.0.0"),
            ("v1.2", "v1.2.0"),
            ("\"v1.2.3\"", "v1.2.3"),
            ("v1.0.0+meta", "v1.0.0"),
            ("v1.0.0-rc.1+meta", "v1.0.0-rc.1"),
            ("v2.0.0+incompatible", "v2.0.0+incompatible"),
        ] {
            assert_eq!(canonical(word).as_deref(), Some(want), "{word}");
        }
    }

    #[test]
    fn a_lax_go_version() {
        for (word, want) in [
            ("1.20", Some("1.20")),
            ("1.21.3", Some("1.21.3")),
            ("1.21rc1", Some("1.21rc1")),
            ("1.12.x", Some("1.12")),
            ("v1.13-beta", Some("1.13")),
            ("v1.13", None),
            ("1", None),
            ("1.x", None),
        ] {
            assert_eq!(go_version(word).as_deref(), want, "{word}");
        }
    }
}
