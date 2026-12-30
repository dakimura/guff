//! Parse `vendor/modules.txt` and resolve imports from `vendor/`.
//!
//! Format matches `cmd/go/internal/modload.readVendorList` (Go 1.14+):
//! - `# module path version [=> replacement…]` — module header
//! - `## explicit; go 1.XX` — metadata for the preceding module
//! - bare import path — package provided by that module under `vendor/<path>`

use std::fs;
use std::path::{Path, PathBuf, MAIN_SEPARATOR_STR};

use guff_build::{join_clean, Replace};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::bail::{Bail, BailReason};
use crate::graph::canonical;
use crate::modcheck::is_import_path;
use crate::workspace::Workspace;

/// Index of packages available under a `vendor/` directory.
#[derive(Debug, Clone, Default)]
pub struct VendorIndex {
    /// Absolute path to `…/vendor`.
    pub dir: PathBuf,
    /// The modules `modules.txt` has a line for, `vendorMeta` upstream.
    pub modules: Vec<VendorModule>,
    /// Import path → its module, by position in `modules`.
    packages: FxHashMap<String, usize>,
}

/// A module of `modules.txt`: one that packages were copied from, or one that
/// is there for its `replace` alone.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VendorModule {
    pub path: String,
    /// Empty for a `replace` of every version.
    pub version: String,
    pub go_version: String,
    /// Whether a main module requires it itself.
    pub explicit: bool,
    /// What it is replaced by: a path, and a version unless that is a directory.
    pub replacement: Option<(String, String)>,
    /// Whether packages come from it (`vendorList`).
    pub provides: bool,
}

/// The `vendor/` that `cmd/go` lists from when no `-mod` flag tells it to
/// (`setDefaultBuildMod`): the one next to `go.work`, or to the `go.mod` where
/// there is no workspace. `None` when it reads the module cache.
///
/// `Err` when `modules.txt` is missing or has no packages (a layout from before
/// modules), and when it is a workspace's and not in use.
pub fn load_vendor_index(workspace: &Workspace) -> Result<Option<VendorIndex>, Bail> {
    let vendor_dir = workspace.root.join("vendor");
    if !vendor_dir.is_dir() {
        return Ok(None);
    }
    let modules_txt = vendor_dir.join("modules.txt");
    let text = match fs::read_to_string(&modules_txt) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(Bail::new(BailReason::Io, format!("read {}: {e}", modules_txt.display()))),
    };
    // Files from before go1.14 do not say enough to be checked, and one made for
    // the other mode is of no use to this one.
    let for_workspace = is_for_workspace(&text);
    let of_use = guff_gover::compare(workspace.go_version.as_deref().unwrap_or(""), "1.14") >= 0
        && for_workspace == workspace.has_go_work();
    if !of_use {
        // Then the packages come from the module cache, and whether `go.sum`
        // has what that takes is `go list`'s to see: with `vendor/` in use
        // nobody would have noticed.
        if for_workspace {
            return Err(Bail::new(BailReason::Vendor, "vendor/ is a workspace's"));
        }
        return Ok(None);
    }
    let index = parse_modules_txt(&vendor_dir, &text);
    if index.packages.is_empty() {
        return Err(Bail::new(BailReason::Vendor, "vendor/modules.txt is missing or has no packages"));
    }
    Ok(Some(index))
}

/// `modulesTextIsForWorkspace`: whether `go work vendor` wrote it.
fn is_for_workspace(text: &str) -> bool {
    text.lines()
        .next()
        .and_then(|line| line.strip_prefix("## "))
        .is_some_and(|line| line.split(';').any(|entry| entry.trim() == "workspace"))
}

/// `readVendorList`. `vendor_dir` is stored on the index as-is.
pub fn parse_modules_txt(vendor_dir: &Path, text: &str) -> VendorIndex {
    let is_version = |word: &str| word.starts_with('v') && canonical(word).is_some();
    let mut index = VendorIndex { dir: vendor_dir.to_path_buf(), ..VendorIndex::default() };
    // A module may have more than one line; what they say adds up.
    let mut known: FxHashMap<(&str, &str), usize> = FxHashMap::default();
    let mut current: Option<usize> = None;

    for line in text.lines() {
        if let Some(header) = line.strip_prefix("# ") {
            let words: Vec<&str> = header.split_whitespace().collect();
            let (path, version, rest) = match words[..] {
                [path, version, ref rest @ ..] if is_version(version) => (path, version, rest),
                // `# path => replacement`, for every version.
                [path, "=>", ..] => (path, "", &words[1..]),
                [_, _, ..] => {
                    current = None;
                    continue;
                }
                _ => continue,
            };
            let at = *known.entry((path, version)).or_insert_with(|| {
                index.modules.push(VendorModule {
                    path: path.to_string(),
                    version: version.to_string(),
                    ..VendorModule::default()
                });
                index.modules.len() - 1
            });
            match rest {
                ["=>", dir] => index.modules[at].replacement = Some((dir.to_string(), String::new())),
                ["=>", path, version] if is_version(version) => {
                    index.modules[at].replacement = Some((path.to_string(), version.to_string()));
                }
                _ => {}
            }
            current = Some(at);
            continue;
        }

        let Some(at) = current else {
            continue;
        };
        if let Some(annotations) = line.strip_prefix("## ") {
            for entry in annotations.split(';').map(str::trim) {
                if entry == "explicit" {
                    index.modules[at].explicit = true;
                }
                if let Some(version) = entry.strip_prefix("go ") {
                    index.modules[at].go_version = version.to_string();
                }
            }
            continue;
        }

        let mut words = line.split_whitespace();
        if let (Some(package), None) = (words.next(), words.next()) {
            if is_import_path(package) {
                index.packages.insert(package.to_string(), at);
                index.modules[at].provides = true;
            }
        }
    }
    index
}

impl VendorIndex {
    pub fn module_for(&self, import_path: &str) -> Option<&VendorModule> {
        self.packages.get(import_path).map(|at| &self.modules[*at])
    }

    /// `checkVendorConsistency` and `initVendor`: whether `modules.txt` says
    /// what the `go.mod` files and `go.work` do. Where it does not, `go list`
    /// exits 1 with `go: inconsistent vendoring in …`. `local` is the version
    /// of the toolchain.
    pub fn check_consistency(&self, workspace: &Workspace, local: &str) -> Result<(), Bail> {
        let inconsistent = |path: &str, version: &str, what: &str| {
            Err(Bail::new(BailReason::Vendor, format!("inconsistent vendoring: {path}@{version} {what}")))
        };
        let known: FxHashMap<(&str, &str), &VendorModule> =
            self.modules.iter().map(|m| ((m.path.as_str(), m.version.as_str()), m)).collect();
        let required: FxHashSet<(&str, &str)> = workspace
            .modules
            .iter()
            .flat_map(|m| &m.mod_file.requires)
            .map(|r| (r.path.as_str(), r.version.as_str()))
            .collect();

        for (path, version) in &required {
            if !known.get(&(*path, *version)).is_some_and(|m| m.explicit) {
                return inconsistent(path, version, "is required and not marked as explicit");
            }
        }
        for old in workspace.modules.iter().flat_map(|m| &m.mod_file.replaces).chain(&workspace.replaces) {
            let (path, version) = (old.old_path.as_str(), old.old_version.as_str());
            let marked = known.get(&(path, version)).and_then(|m| m.replacement.clone());
            if marked != replacement(workspace, path, version) {
                return inconsistent(path, version, "is replaced by something else");
            }
        }
        // `mustHaveCompleteRequirements`: from go1.17 on, a go.mod names every
        // module that packages come from.
        let complete = !workspace.has_go_work()
            && guff_gover::compare(workspace.go_version.as_deref().unwrap_or(""), "1.17") >= 0;
        for m in &self.modules {
            let (path, version) = (m.path.as_str(), m.version.as_str());
            if m.provides && (m.explicit || complete) && !required.contains(&(path, version)) {
                return inconsistent(path, version, "is not required by a go.mod");
            }
            if m.replacement.is_some() && replacement(workspace, path, version).is_none() {
                return inconsistent(path, version, "is not replaced");
            }
            if guff_gover::compare(&m.go_version, local) > 0 {
                return inconsistent(path, version, "is for a newer go");
            }
        }
        Ok(())
    }
}

/// `modload.Replacement`, with a directory given from that of `go.work`.
fn replacement(workspace: &Workspace, path: &str, version: &str) -> Option<(String, String)> {
    if version.is_empty() && workspace.modules.iter().any(|m| m.mod_file.module_path == path) {
        return None;
    }
    let (new, from): (&Replace, &Path) = workspace.replacement(path, version)?;
    let as_written = !new.new_version.is_empty()
        || Path::new(&new.new_path).is_absolute()
        || !workspace.has_go_work()
        || workspace.replaces.iter().any(|r| std::ptr::eq(r, new));
    let new_path = if as_written {
        new.new_path.clone()
    } else {
        directory_path(&workspace.root, &join_clean(from, Path::new(&new.new_path)))
    };
    Some((new_path, new.new_version.clone()))
}

/// `ToDirectoryPath` of `filepath.Rel(base, target)`, both of them clean.
fn directory_path(base: &Path, target: &Path) -> String {
    let common = base.components().zip(target.components()).take_while(|(a, b)| a == b).count();
    let up = base.components().count() - common;
    let down = target.components().skip(common).map(|c| c.as_os_str().to_string_lossy().into_owned());
    let words: Vec<String> = std::iter::repeat_n("..".to_string(), up).chain(down).collect();
    match (up, words.is_empty()) {
        (_, true) => ".".to_string(),
        (0, _) => format!("./{}", words.join("/")),
        _ => words.join(MAIN_SEPARATOR_STR),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_explicit_and_replace_modules_txt() {
        let text = r#"
# example.com/dep v0.0.0 => ../dep
## explicit; go 1.22
example.com/dep
# golang.org/x/sync v0.8.0
## explicit; go 1.18
golang.org/x/sync/errgroup
# example.com/dep => ../dep
"#;
        let idx = parse_modules_txt(Path::new("/mod/vendor"), text);
        assert_eq!(idx.packages.len(), 2);
        let dep = idx.module_for("example.com/dep").unwrap();
        assert_eq!(dep.path, "example.com/dep");
        assert_eq!(dep.version, "v0.0.0");
        assert_eq!(dep.go_version, "1.22");
        let sync = idx.module_for("golang.org/x/sync/errgroup").unwrap();
        assert_eq!(sync.path, "golang.org/x/sync");
        assert_eq!(sync.version, "v0.8.0");
        assert_eq!(sync.go_version, "1.18");
    }
}
