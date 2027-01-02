//! `go.work` parsing and workspace module set.
//!
//! A workspace lists local modules via `use` and optional workspace-level
//! `replace` directives. Every `use` module is a main module for import
//! resolution (Go 1.18+).

use std::fs;
use std::path::{Path, PathBuf};

use guff_build::{parse_mod_file, ModFile, Replace};
use rustc_hash::FxHashMap;

use crate::bail::{Bail, BailReason};

/// Parsed `go.work` + loaded `go.mod` for each `use` entry.
#[derive(Debug, Clone)]
pub struct Workspace {
    /// Directory containing `go.work` (or the sole module root when absent).
    pub root: PathBuf,
    pub go_version: Option<String>,
    pub modules: Vec<WorkspaceModule>,
    /// Workspace-level replaces (take precedence over module replaces).
    pub replaces: Vec<Replace>,
    /// The `godebug` entries `cmd/go` validates before loading anything:
    /// `go.work`'s in workspace mode (`loadWorkFile`), the main module's
    /// `go.mod` otherwise (`loadModFile` skips go.mod's in workspace mode).
    /// Raw entry text, as [`ModFile::godebugs`].
    pub godebugs: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct WorkspaceModule {
    pub dir: PathBuf,
    pub mod_file: ModFile,
}

/// Walks upward from `start` looking for `go.work`.
pub fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    // Lexical, like `modload.findWorkspaceFile` from `base.Cwd()`.
    let mut dir = guff_build::abs_path(start).ok()?;
    loop {
        if dir.join("go.work").is_file() {
            return Some(dir);
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// Builds a [`Workspace`]: multi-module if `go.work` is found, else a single
/// module from `module_root`.
pub fn load_workspace(src_dir: &Path, module_root: &Path) -> Result<Workspace, Bail> {
    if let Some(ws_root) = find_workspace_root(src_dir) {
        return load_from_gowork(&ws_root);
    }
    // Also check module root (src_dir may be a subdir whose parents lack go.work
    // until the module root — find_workspace_root already covers that).
    if module_root.join("go.work").is_file() {
        return load_from_gowork(module_root);
    }

    let mod_file = parse_mod_file(&module_root.join("go.mod")).map_err(|e| {
        Bail::new(BailReason::Io, format!("parse go.mod: {e}"))
    })?;
    Ok(Workspace {
        root: module_root.to_path_buf(),
        go_version: mod_file.go_version.clone(),
        godebugs: mod_file.godebugs.clone(),
        modules: vec![WorkspaceModule {
            dir: module_root.to_path_buf(),
            mod_file,
        }],
        replaces: Vec::new(),
    })
}

fn load_from_gowork(ws_root: &Path) -> Result<Workspace, Bail> {
    let text = fs::read_to_string(ws_root.join("go.work")).map_err(|e| {
        Bail::new(BailReason::Io, format!("read go.work: {e}"))
    })?;
    let parsed = parse_gowork(&text)?;
    if parsed.uses.is_empty() {
        return Err(Bail::new(
            BailReason::GoWork,
            "go.work has no use directives",
        ));
    }

    let mut modules = Vec::new();
    for use_path in &parsed.uses {
        // `filepath.Join(workDir, use)`: lexical, the link a `use` names stays.
        let dir = guff_build::join_clean(ws_root, Path::new(use_path));
        std::fs::metadata(&dir).map_err(|e| {
            Bail::new(
                BailReason::GoWork,
                format!("go.work use {use_path}: {e}"),
            )
        })?;
        let mod_file = parse_mod_file(&dir.join("go.mod")).map_err(|e| {
            Bail::new(
                BailReason::GoWork,
                format!("go.work use {}: parse go.mod: {e}", dir.display()),
            )
        })?;
        modules.push(WorkspaceModule { dir, mod_file });
    }

    Ok(Workspace {
        root: ws_root.to_path_buf(),
        go_version: parsed.go_version,
        modules,
        replaces: parsed.replaces,
        godebugs: parsed.godebugs,
    })
}

#[derive(Debug, Default)]
struct ParsedGoWork {
    go_version: Option<String>,
    uses: Vec<String>,
    replaces: Vec<Replace>,
    godebugs: Vec<String>,
}

fn parse_gowork(data: &str) -> Result<ParsedGoWork, Bail> {
    let mut out = ParsedGoWork::default();
    let mut block: Option<BlockKind> = None;

    for raw in data.lines() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line == ")" {
            block = None;
            continue;
        }
        if guff_build::is_empty_block(line) {
            continue;
        }
        if line.starts_with("go ") {
            out.go_version = Some(line["go ".len()..].trim().to_string());
            continue;
        }
        if starts_directive(line, "use") {
            if let Some(rest) = open_block(line, "use") {
                block = Some(BlockKind::Use);
                if !rest.is_empty() {
                    out.uses.push(rest.to_string());
                }
            } else if let Some(path) = line.strip_prefix("use ") {
                out.uses.push(path.trim().to_string());
            }
            continue;
        }
        // Same reading as `guff_build`'s go.mod parser (see there).
        if matches!(block, Some(BlockKind::Godebug)) {
            out.godebugs.push(line.to_string());
            continue;
        }
        if let Some(rest) = guff_build::godebug_directive(line) {
            match rest.strip_prefix('(').map(str::trim) {
                Some("") => block = Some(BlockKind::Godebug),
                Some(")") => {}
                _ => out.godebugs.push(rest.to_string()),
            }
            continue;
        }
        if starts_directive(line, "replace") {
            if let Some(rest) = open_block(line, "replace") {
                block = Some(BlockKind::Replace);
                if !rest.is_empty() {
                    if let Some(r) = parse_replace_line(rest) {
                        out.replaces.push(r);
                    }
                }
            } else if let Some(rest) = line.strip_prefix("replace ") {
                if let Some(r) = parse_replace_line(rest) {
                    out.replaces.push(r);
                }
            }
            continue;
        }
        match block {
            Some(BlockKind::Use) => out.uses.push(line.to_string()),
            Some(BlockKind::Godebug) => unreachable!("handled before the directives"),
            Some(BlockKind::Replace) => {
                if let Some(r) = parse_replace_line(line) {
                    out.replaces.push(r);
                }
            }
            None => {}
        }
    }
    Ok(out)
}

#[derive(Clone, Copy)]
enum BlockKind {
    Use,
    Replace,
    Godebug,
}

fn starts_directive(line: &str, name: &str) -> bool {
    line.strip_prefix(name)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '(']))
}

fn open_block<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(name)?.trim_start();
    let rest = rest.strip_prefix('(')?.trim();
    if rest == ")" {
        return Some("");
    }
    Some(rest)
}

fn parse_replace_line(line: &str) -> Option<Replace> {
    let line = line.trim().trim_end_matches(')');
    if line.is_empty() {
        return None;
    }
    let (left, right) = line.split_once("=>")?;
    let mut left = left.split_whitespace();
    let old_path = left.next()?.to_string();
    let old_version = left.next().unwrap_or("").to_string();
    let mut right = right.split_whitespace();
    let new_path = right.next()?.to_string();
    let new_version = right.next().unwrap_or("").to_string();
    Some(Replace {
        old_path,
        old_version,
        new_path,
        new_version,
    })
}

fn strip_comment(line: &str) -> &str {
    match line.find("//") {
        Some(i) => &line[..i],
        None => line,
    }
}

impl Workspace {
    /// `inWorkspaceMode`: whether there is a `go.work`, and not one module alone.
    pub fn has_go_work(&self) -> bool {
        self.root.join("go.work").is_file()
    }

    /// Module that contains `dir` (longest path match), if any.
    pub fn module_containing(&self, dir: &Path) -> Option<&WorkspaceModule> {
        // Every directory here is built lexically from the same logical root
        // (`guff_build::wd`), so a lexical clean is the comparison `go list`
        // makes; resolving links would miss a module reached through one.
        let dir = guff_build::abs_path(dir).unwrap_or_else(|_| dir.to_path_buf());
        self.modules
            .iter()
            .filter(|m| dir.starts_with(&m.dir))
            .max_by_key(|m| m.dir.as_os_str().len())
    }

    /// `makeMainModules`: no path may be that of two modules of the workspace,
    /// nor may `go.work` replace all versions of one.
    fn check_main_modules(&self) -> Result<(), Bail> {
        if !self.has_go_work() {
            return Ok(());
        }
        let mut paths = rustc_hash::FxHashSet::default();
        if let Some(m) = self.modules.iter().find(|m| !paths.insert(m.mod_file.module_path.as_str())) {
            let path = &m.mod_file.module_path;
            return Err(Bail::new(BailReason::GoWork, format!("module {path} appears multiple times in workspace")));
        }
        if let Some(r) = self.replaces.iter().find(|r| r.old_version.is_empty() && paths.contains(r.old_path.as_str())) {
            let path = &r.old_path;
            return Err(Bail::new(BailReason::GoWork, format!("workspace module {path} is replaced at all versions")));
        }
        Ok(())
    }

    /// Two modules that replace the same one by different things are an error
    /// (`go: conflicting replacements`), unless `go.work` settles it.
    pub fn check_replaces(&self) -> Result<(), Bail> {
        self.check_main_modules()?;
        // `toReplaceMap`: nor may one file say two things of the same version.
        for replaces in self.modules.iter().map(|m| &m.mod_file.replaces).chain([&self.replaces]) {
            let mut seen: FxHashMap<(&str, &str), (&str, &str)> = FxHashMap::default();
            for r in replaces {
                let new = (r.new_path.as_str(), r.new_version.as_str());
                if *seen.entry((&r.old_path, &r.old_version)).or_insert(new) != new {
                    return Err(Bail::new(
                        BailReason::GoWork,
                        format!("conflicting replacements for {}", r.old_path),
                    ));
                }
            }
        }
        if self.modules.len() < 2 {
            return Ok(());
        }
        let mut seen: FxHashMap<(&str, &str), (usize, PathBuf, &str)> = FxHashMap::default();
        for (i, m) in self.modules.iter().enumerate() {
            for r in &m.mod_file.replaces {
                if self.replaces.iter().any(|w| w.old_path == r.old_path) {
                    continue;
                }
                let target = if r.new_version.is_empty() {
                    guff_build::join_clean(&m.dir, Path::new(&r.new_path))
                } else {
                    PathBuf::from(&r.new_path)
                };
                let (by, path, version) = seen
                    .entry((&r.old_path, &r.old_version))
                    .or_insert_with(|| (i, target.clone(), &r.new_version));
                if *by != i && (*path != target || *version != r.new_version) {
                    return Err(Bail::new(
                        BailReason::GoWork,
                        format!("conflicting replacements for {}", r.old_path),
                    ));
                }
            }
        }
        // `replacementFrom`: nor may the one a module has for a version come
        // after another module's for that version or for all of them. In the
        // other order it is no error. Which versions `go list` asks about
        // depends on the `go.mod` files of what is required too, so any
        // version named will do. The paths are compared as they are written.
        for r in self.modules.iter().flat_map(|m| &m.mod_file.replaces) {
            if r.old_version.is_empty() || find_replace(&self.replaces, &r.old_path, &r.old_version).is_some() {
                continue;
            }
            let mut found: Option<&Replace> = None;
            for m in &self.modules {
                let Some(next) = find_replace(&m.mod_file.replaces, &r.old_path, &r.old_version) else {
                    continue;
                };
                let differs = |f: &Replace| (&f.new_path, &f.new_version) != (&next.new_path, &next.new_version);
                if !next.old_version.is_empty() && found.is_some_and(differs) {
                    return Err(Bail::new(
                        BailReason::GoWork,
                        format!("conflicting replacements found for {}@{}", r.old_path, r.old_version),
                    ));
                }
                found = Some(next);
            }
        }
        Ok(())
    }

    /// `modload.Replacement`: `go.work`'s, or else that of the last main module
    /// to have one, with the directory of the file it is in. What is an error
    /// there, `check_replaces` has refused.
    pub fn replacement(&self, path: &str, version: &str) -> Option<(&Replace, &Path)> {
        if let Some(r) = find_replace(&self.replaces, path, version) {
            return Some((r, &self.root));
        }
        self.modules
            .iter()
            .rev()
            .find_map(|m| Some((find_replace(&m.mod_file.replaces, path, version)?, m.dir.as_path())))
    }
}

/// One for this very version goes before one for all of them.
fn find_replace<'a>(replaces: &'a [Replace], path: &str, version: &str) -> Option<&'a Replace> {
    let of = |v: &str| replaces.iter().find(|r| r.old_path == path && r.old_version == v);
    of(version).or_else(|| of(""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_prometheus_style_gowork() {
        let text = r#"
go 1.25.8

use (
	.
	./compliance
	./internal/tools
)

replace example.com/foo => ../foo
"#;
        let p = parse_gowork(text).unwrap();
        assert_eq!(p.go_version.as_deref(), Some("1.25.8"));
        assert_eq!(p.uses, vec![".", "./compliance", "./internal/tools"]);
        assert_eq!(p.replaces.len(), 1);
        assert_eq!(p.replaces[0].old_path, "example.com/foo");
    }
}
