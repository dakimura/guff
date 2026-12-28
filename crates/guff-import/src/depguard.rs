//! Port of [`github.com/OpenPeeDeeP/depguard/v2`](https://github.com/OpenPeeDeeP/depguard)
//! v2.3.0 (golangci-lint wrapper in `pkg/golinters/depguard`).
//!
//! Default (no custom rules) matches upstream: only allow `$gostd` in all files
//! under the list name `Main`.
//!
//! Settings: `linters.settings.depguard` (`rules` with `list-mode` / `files` /
//! `allow` / `deny`). Each rule compiles into a compressed prefix tree
//! ([`PrefixTree`], `internal/utils/prefix_tree.go`) searched for the longest
//! allow and deny match; `$gostd` expands to every standard-library package as
//! an exact (`p$`) entry. A rule that does not compile (an empty entry, an
//! unknown list mode, no list at all) fails the run the way golangci's
//! context setter does — see [`compile_error`].
//!
//! `files` entries are compiled with gobwas/glob v1.0.0 and `/` as the
//! separator ([`guff_style::gobwas_glob::compile_with_separators`]) after
//! `$all` / `$test` expand to `**/*.go` / `**/*_test.go`.
//!
//! DEFERRED: golangci's path placeholders `${base-path}` / `${config-path}`
//! (`config.NewPlaceholderReplacer`) are not substituted into `files`.

use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_style::gobwas_glob::{self, Glob};

use crate::options::{DepguardOptions, DepguardRule, ListMode};

/// `strings.Trim(lit.Value, "\"")` (depguard `rawBasicLit`): only the
/// double quotes come off, so a raw `` `os` `` literal keeps its backquotes —
/// it matches no `deny` entry, and an `allow` list reports it as `` '`os`' ``.
fn unquote_import(path: &str) -> &str {
    path.trim_matches('"')
}

/// `goStdPkgs = sync.OnceValues(findStdPkgs)` (`internal/utils/variables.go`):
/// the `$gostd` expansion, every entry an exact match (`p$`).
fn gostd_packages() -> Result<&'static [String], &'static str> {
    static PKGS: OnceLock<Result<Vec<String>, String>> = OnceLock::new();
    PKGS.get_or_init(find_std_pkgs)
        .as_ref()
        .map(|v| v.as_slice())
        .map_err(|e| e.as_str())
}

/// `findStdPkgs`. With `GOROOT` set in the environment upstream walks
/// `$GOROOT/src` itself (`buildutil.AllPackages` with an empty GOPATH) and
/// keeps the directories holding a non-test `.go` file — build constraints
/// play no part, so `syscall/js` is in. Otherwise it asks the go command
/// (`packages.Load(NeedName, "std")`, i.e. `go list -e -find std`), which
/// lists only the packages buildable for the current GOOS/GOARCH.
fn find_std_pkgs() -> Result<Vec<String>, String> {
    if let Some(goroot) = std::env::var_os("GOROOT").filter(|g| !g.is_empty()) {
        let goroot = Path::new(&goroot);
        let src = goroot.join("src");
        let mut all = Vec::new();
        walk_goroot_src(&src, &src, &mut all);
        all.sort();
        let mut out = Vec::new();
        for p in all {
            if is_std_pkg(&p) && has_non_test_go_file(&src.join(&p)) {
                out.push(format!("{p}$"));
            }
        }
        if out.is_empty() {
            return Err(format!(
                "GOROOT={} contains no standard library packages",
                guff_gostd::strconv::quote(&goroot.to_string_lossy())
            ));
        }
        return Ok(out);
    }
    let out = Command::new("go")
        .args(["list", "-e", "-find", "std"])
        .output()
        .map_err(|e| format!("could not list standard library: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "could not list standard library: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|p| !p.is_empty() && is_std_pkg(p))
        .map(|p| format!("{p}$"))
        .collect())
}

/// `buildutil.allPackages` over one source root: every directory below it,
/// skipping `.foo`, `_foo` and `testdata` trees and pruning `builtin`.
/// Symlinked directories are not followed (`fi.IsDir()` on a `ReadDir` entry).
fn walk_goroot_src(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.starts_with('.') || name.starts_with('_') || name == "testdata" {
            continue;
        }
        let path = entry.path();
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let pkg = rel.to_string_lossy().replace('\\', "/");
        if pkg == "builtin" {
            continue;
        }
        out.push(pkg);
        walk_goroot_src(root, &path, out);
    }
}

fn has_non_test_go_file(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|f| {
        !f.file_type().map(|t| t.is_dir()).unwrap_or(false)
            && f.file_name()
                .to_str()
                .is_some_and(|n| n.ends_with(".go") && !n.ends_with("_test.go"))
    })
}

/// `isStdPkg`: everything but `cmd`, `vendor` and `internal` trees.
fn is_std_pkg(s: &str) -> bool {
    s != "cmd"
        && !s.starts_with("cmd/")
        && s != "vendor"
        && !s.starts_with("vendor/")
        && s != "internal"
        && !s.starts_with("internal/")
        && !s.contains("/internal/")
        && !s.ends_with("/internal")
}

const ALLOW_PREFIX: u8 = 1 << 0;
const ALLOW_EXACT: u8 = 1 << 1;
const DENY_PREFIX: u8 = 1 << 2;
const DENY_EXACT: u8 = 1 << 3;

/// `utils.CompressedPrefixTree` (depguard v2.3.0): allow and deny entries in
/// one radix tree, each node flagged prefix and/or exact (`$`-terminated).
/// Matching is on raw bytes — `net` is a prefix of `netx/sub`.
#[derive(Debug)]
struct PrefixTree {
    nodes: Vec<TreeNode>,
}

#[derive(Debug, Clone)]
struct TreeNode {
    /// Raw bytes: a split can fall inside a multibyte character.
    prefix: Vec<u8>,
    flags: u8,
    prefix_sug: isize,
    exact_sug: isize,
    children: Vec<usize>,
}

impl TreeNode {
    fn new(prefix: &[u8], flags: u8, sug: isize) -> Self {
        let mut n = TreeNode {
            prefix: prefix.to_vec(),
            flags: 0,
            prefix_sug: -1,
            exact_sug: -1,
            children: Vec::new(),
        };
        n.update(flags, sug);
        n
    }

    /// `updateNode`.
    fn update(&mut self, flags: u8, sug: isize) {
        self.flags |= flags;
        if flags & DENY_PREFIX != 0 {
            self.prefix_sug = sug;
        }
        if flags & DENY_EXACT != 0 {
            self.exact_sug = sug;
        }
    }
}

/// `commonPrefixLength` (bytes).
fn common_prefix_len(a: &[u8], b: &[u8]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| x == y).count()
}

impl PrefixTree {
    fn new() -> Self {
        PrefixTree {
            nodes: vec![TreeNode::new(b"", 0, -1)],
        }
    }

    /// `entryFlags`: a trailing `$` makes the entry exact.
    fn entry(s: &str, prefix: u8, exact: u8) -> (&str, u8) {
        match s.strip_suffix('$') {
            Some(rest) => (rest, exact),
            None => (s, prefix),
        }
    }

    fn insert_allow(&mut self, s: &str) {
        let (s, f) = Self::entry(s, ALLOW_PREFIX, ALLOW_EXACT);
        self.insert(s, f, -1);
    }

    fn insert_deny(&mut self, s: &str, sug: usize) {
        let (s, f) = Self::entry(s, DENY_PREFIX, DENY_EXACT);
        self.insert(s, f, sug as isize);
    }

    fn child(&self, node: usize, key: u8) -> Option<usize> {
        self.nodes[node]
            .children
            .iter()
            .copied()
            .find(|&c| self.nodes[c].prefix[0] == key)
    }

    /// `insert`. An entry that is a strict prefix of an existing node splits
    /// it; inserting `x$` where `x` ends at the root (the empty string) sets
    /// no flag, as upstream's loop never runs.
    fn insert(&mut self, s: &str, flags: u8, sug: isize) {
        let bytes = s.as_bytes();
        let mut node = 0;
        let mut i = 0;
        while i < bytes.len() {
            let Some(child) = self.child(node, bytes[i]) else {
                let id = self.nodes.len();
                self.nodes.push(TreeNode::new(&bytes[i..], flags, sug));
                self.nodes[node].children.push(id);
                break;
            };
            node = child;
            let plen = common_prefix_len(&bytes[i..], &self.nodes[node].prefix);
            i += plen;
            if plen < self.nodes[node].prefix.len() {
                // Split: the old node's tail moves to a new child, and the
                // node itself keeps only the shared head, with no flags.
                let mut tail = self.nodes[node].clone();
                tail.prefix = tail.prefix[plen..].to_vec();
                let tail_id = self.nodes.len();
                self.nodes.push(tail);
                let head = self.nodes[node].prefix[..plen].to_vec();
                self.nodes[node] = TreeNode::new(&head, 0, -1);
                self.nodes[node].children.push(tail_id);
            }
            if i == bytes.len() {
                self.nodes[node].update(flags, sug);
            }
        }
    }

    /// `Search`: the longest allow and deny match lengths (`-1` for none)
    /// and the deny suggestion index. An exact match counts one more than
    /// the string's length, so it beats a prefix of the same length.
    fn search(&self, s: &str) -> (isize, isize, isize) {
        let bytes = s.as_bytes();
        let mut node = 0;
        let mut i = 0;
        let (mut allow, mut deny, mut sug) = (-1isize, -1isize, -1isize);
        while i < bytes.len() {
            let Some(child) = self.child(node, bytes[i]) else {
                return (allow, deny, sug);
            };
            node = child;
            let n = &self.nodes[node];
            let plen = common_prefix_len(&bytes[i..], &n.prefix);
            i += plen;
            if plen < n.prefix.len() {
                return (allow, deny, sug);
            }
            if n.flags & ALLOW_PREFIX != 0 {
                allow = i as isize;
            }
            if n.flags & DENY_PREFIX != 0 {
                deny = i as isize;
                sug = n.prefix_sug;
            }
        }
        let n = &self.nodes[node];
        if n.flags & ALLOW_EXACT != 0 {
            allow = i as isize + 1;
        }
        if n.flags & DENY_EXACT != 0 {
            deny = i as isize + 1;
            sug = n.exact_sug;
        }
        (allow, deny, sug)
    }
}

/// A compiled rule (depguard's unexported `list`).
#[derive(Debug)]
struct CompiledList {
    name: String,
    list_mode: ListMode,
    files: Vec<Glob>,
    neg_files: Vec<Glob>,
    tree: PrefixTree,
    suggestions: Vec<String>,
    /// Only for backwards-compatible original lists.
    any_allows: bool,
}

/// Where `$gostd` comes from: the real expansion, or (for the pre-run
/// check, which must not spawn `go list` on a fully cached run) a stand-in
/// that always succeeds.
type GostdSource = fn() -> Result<&'static [String], &'static str>;

fn gostd_stand_in() -> Result<&'static [String], &'static str> {
    // Non-empty: a list holding only `$gostd` has an allow entry.
    static ONE: OnceLock<Vec<String>> = OnceLock::new();
    Ok(ONE.get_or_init(|| vec!["unsafe$".to_string()]))
}

/// `List.compile`. Errors are collected in upstream's order: list mode,
/// files, allow, deny, then "must have an Allow and/or Deny package list".
fn compile_list(rule: &DepguardRule, gostd: GostdSource) -> Result<CompiledList, Vec<String>> {
    let mut errs = Vec::new();
    let list_mode = match &rule.list_mode {
        ListMode::Unknown(raw) => {
            errs.push(format!("{raw} is not a known list mode"));
            ListMode::Original
        }
        m => m.clone(),
    };

    // Compile Files: a leading `!` negates, `$all` / `$test` expand
    // (`utils.PathExpandable`, which cannot fail), then each expansion is
    // `glob.Compile(exp, '/')`.
    let mut files = Vec::new();
    let mut neg_files = Vec::new();
    for f in &rule.files {
        let (negate, f) = match f.strip_prefix('!') {
            Some(rest) => (true, rest),
            None => (false, f.as_str()),
        };
        let exp = match f {
            "$all" => "**/*.go",
            "$test" => "**/*_test.go",
            other => other,
        };
        match gobwas_glob::compile_with_separators(exp, &['/']) {
            Ok(g) if negate => neg_files.push(g),
            Ok(g) => files.push(g),
            Err(e) => errs.push(format!("{exp} could not be compiled: {e}")),
        }
    }

    let mut tree = PrefixTree::new();
    let mut any_allows = false;
    if !rule.allow.is_empty() {
        // `ExpandSlice(l.Allow, PackageExpandable)`: `$gostd` is replaced in
        // place; a failed expansion leaves no allow list at all.
        let mut allow = Vec::with_capacity(rule.allow.len());
        let mut failed = false;
        for a in &rule.allow {
            if a == "$gostd" {
                match gostd() {
                    Ok(pkgs) => allow.extend(pkgs.iter().cloned()),
                    Err(e) => {
                        errs.push(format!("couldn't expand $gostd: {e}"));
                        failed = true;
                        break;
                    }
                }
            } else {
                allow.push(a.clone());
            }
        }
        if !failed {
            for a in &allow {
                if a.is_empty() {
                    errs.push("allow contains an empty package".to_string());
                    continue;
                }
                any_allows = true;
                tree.insert_allow(a);
            }
        }
    }

    // golangci builds `map[string]string{pkg: desc}` from the `deny` list:
    // a repeated pkg keeps its last desc, and an empty pkg is one entry no
    // matter how often it is written.
    let mut deny: Vec<(String, String)> = Vec::new();
    for d in &rule.deny {
        match deny.iter_mut().find(|(p, _)| *p == d.pkg) {
            Some(slot) => slot.1 = d.desc.clone(),
            None => deny.push((d.pkg.clone(), d.desc.clone())),
        }
    }
    // `ExpandMap`: each std package takes `$gostd`'s desc, overwriting an
    // entry the user spelled the same way (`fmt$`).
    if let Some(at) = deny.iter().position(|(p, _)| p == "$gostd") {
        match gostd() {
            Ok(pkgs) => {
                let (_, desc) = deny.remove(at);
                for p in pkgs {
                    match deny.iter_mut().find(|(q, _)| q == p) {
                        Some(slot) => slot.1 = desc.clone(),
                        None => deny.push((p.clone(), desc.clone())),
                    }
                }
            }
            Err(e) => errs.push(format!("couldn't expand $gostd: {e}")),
        }
    }
    let mut suggestions = Vec::with_capacity(deny.len());
    let mut empty_deny = false;
    for (pkg, desc) in &deny {
        if pkg.is_empty() {
            empty_deny = true;
            continue;
        }
        tree.insert_deny(pkg, suggestions.len());
        suggestions.push(desc.trim().to_string());
    }
    if empty_deny {
        errs.push("deny contains an empty package".to_string());
    }

    if !any_allows && suggestions.is_empty() {
        errs.push("must have an Allow and/or Deny package list".to_string());
    }
    if !errs.is_empty() {
        return Err(errs);
    }
    Ok(CompiledList {
        name: rule.name.clone(),
        list_mode,
        files,
        neg_files,
        tree,
        suggestions,
        any_allows,
    })
}

/// `LinterSettings.compile`: rules in name order, each failing rule's errors
/// joined by newlines (`utils.MultiError`) behind `<name>: `. The default
/// rule (no `rules` configured) reports its errors bare.
fn compile(opts: &DepguardOptions, gostd: GostdSource) -> Result<Vec<CompiledList>, String> {
    if opts.rules.is_empty() {
        return compile_list(&DepguardRule::default(), gostd)
            .map(|l| vec![l])
            .map_err(|e| e.join("\n"));
    }
    let mut rules: Vec<&DepguardRule> = opts.rules.iter().collect();
    rules.sort_by(|a, b| a.name.cmp(&b.name));
    let mut out = Vec::new();
    let mut errs = Vec::new();
    for rule in rules {
        match compile_list(rule, gostd) {
            Ok(l) => out.push(l),
            Err(e) => errs.push(format!("{}: {}", rule.name, e.join("\n"))),
        }
    }
    if !errs.is_empty() {
        return Err(errs.join("\n"));
    }
    Ok(out)
}

/// The error golangci's depguard context setter logs as
/// `[linters_context] create analyzer: <err>`, or `None` when the settings
/// compile. The analyzer itself then fails on every package with the same
/// error (its `Run` recompiles), which fails the run.
///
/// `$gostd` is not expanded here (a cached run must not pay for `go list
/// std`), so a failing expansion is reported only by the analyzer.
pub fn compile_error(opts: &DepguardOptions) -> Option<String> {
    compile(opts, gostd_stand_in).err()
}

/// Settings and what [`compile`] makes of them, filled in by the first package
/// that needs it.
struct Configured {
    opts: DepguardOptions,
    lists: OnceLock<Result<Vec<CompiledList>, String>>,
}

/// The entry for `opts`, whose compiled form is built once per process.
///
/// golangci's context setter calls `UncompiledAnalyzer.Compile` once, before
/// any package runs. The answer depends only on the settings (`$gostd` is
/// itself expanded once), and sharing it lets the globs keep the DFA states
/// they have already worked out.
/// Looked up by value, so callers with different settings in one process never
/// see each other's lists. A run has one configuration, which keeps the list
/// a handful of entries long.
fn configured(opts: &DepguardOptions) -> Arc<Configured> {
    static CONFIGURED: Mutex<Vec<Arc<Configured>>> = Mutex::new(Vec::new());
    let mut all = CONFIGURED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(c) = all.iter().find(|c| c.opts == *opts) {
        return Arc::clone(c);
    }
    let c = Arc::new(Configured {
        opts: opts.clone(),
        lists: OnceLock::new(),
    });
    all.push(Arc::clone(&c));
    c
}

impl Configured {
    /// Compiles on first use, outside [`configured`]'s lock: `$gostd` may have
    /// to wait for `go list std`.
    fn lists(&self) -> Result<&[CompiledList], String> {
        match self.lists.get_or_init(|| compile(&self.opts, gostd_packages)) {
            Ok(lists) => Ok(lists),
            Err(e) => Err(e.clone()),
        }
    }
}

impl CompiledList {
    /// `list.importAllowed`.
    fn import_allowed(&self, imp: &str) -> (bool, Option<&str>) {
        let (a_len, d_len, d_sug) = self.tree.search(imp);
        let mut in_allowed = a_len != -1;
        let in_denied = d_len != -1;
        let allowed = match self.list_mode {
            ListMode::Original => {
                in_allowed = !self.any_allows || in_allowed;
                in_allowed && !in_denied
            }
            ListMode::Strict => in_allowed && (!in_denied || a_len > d_len),
            ListMode::Lax => !in_denied || (in_allowed && a_len > d_len),
            ListMode::Unknown(_) => false,
        };
        let sugg = if !allowed && in_denied && d_sug != -1 {
            Some(self.suggestions[d_sug as usize].as_str())
        } else {
            None
        };
        (allowed, sugg)
    }

    /// `list.fileMatch`: any `files` glob (or none given), and no negated
    /// one.
    fn file_match(&self, filename: &str) -> bool {
        (self.files.is_empty() || self.files.iter().any(|g| g.is_match(filename)))
            && !self.neg_files.iter().any(|g| g.is_match(filename))
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "depguard requires inspect analyzer".to_string())?;

    let configured = match pass.settings::<DepguardOptions>("depguard") {
        Some(opts) => configured(opts),
        None => configured(&DepguardOptions::default()),
    };
    // Settings that do not compile fail every package: upstream's `Run` is then
    // still the one that compiles first.
    let lists = configured.lists().map_err(guff_analysis::run_failure)?;

    let mut pending = Vec::new();

    for file in pass.files() {
        // `filepath.ToSlash`: a no-op off Windows.
        let mut filename = pass.fset().position(file.pos()).filename;
        if cfg!(windows) {
            filename = filename.replace('\\', "/");
        }
        if !filename.ends_with(".go") && !filename.is_empty() {
            continue;
        }

        // `whichLists`, then imports outer and lists inner, as upstream
        // reports them.
        let matched: Vec<&CompiledList> =
            lists.iter().filter(|l| l.file_match(&filename)).collect();
        for imp in &file.imports {
            let path = unquote_import(&imp.path.value);
            for list in &matched {
                let (ok, sugg) = list.import_allowed(path);
                if ok {
                    continue;
                }
                let mut message =
                    format!("import '{path}' is not allowed from list '{}'", list.name);
                if let Some(sugg) = sugg.filter(|s| !s.is_empty()) {
                    message.push_str(": ");
                    message.push_str(sugg);
                }
                // `Pos: imp.Pos()`: the ImportSpec starts at its local
                // name when it has one (`o "os"` reports at the `o`).
                let pos = imp.name.as_ref().map_or(imp.path.value_pos.0, |n| n.pos().0);
                pending.push((pos as u32, message));
            }
        }
    }

    for (pos, message) in pending {
        pass.reportf(pos, message);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "depguard",
        doc: "Go linter that checks if package imports are in a list of acceptable packages",
        url: "https://github.com/OpenPeeDeeP/depguard",
        run: run as RunFn,
        run_despite_errors: true,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::DenyEntry;

    /// One insert: `(entry, None)` allows, `(entry, Some(sug))` denies.
    type Insert = (&'static str, Option<usize>);

    const RADIXWORDS: &[&str] =
        &["romane", "romanus", "romulus", "rubens", "ruber", "rubicon", "rubicundus"];
    const IMPORTPATHS: &[&str] =
        &["github.com/org/legacy/", "github.com/org/legacy/auth/", "github.com/org/v2"];

    fn allow_entries(strs: &[&'static str]) -> Vec<Insert> {
        strs.iter().map(|s| (*s, None)).collect()
    }
    fn nested_deny() -> Vec<Insert> {
        vec![
            ("some/pkg/a", Some(0)),
            ("some/pkg/a/foo", Some(1)),
            ("some/pkg/b/", Some(2)),
            ("some/pkg/b/foo$", Some(3)),
        ]
    }
    fn allow_and_deny() -> Vec<Insert> {
        vec![("some/pkg/a/foo", None), ("some/pkg/a", Some(0))]
    }
    fn exact_tie() -> Vec<Insert> {
        vec![("some/pkg/e$", None), ("some/pkg/e", Some(0))]
    }
    fn deny_both_kind() -> Vec<Insert> {
        vec![("ab", Some(0)), ("ab$", Some(1))]
    }
    fn dot_entries() -> Vec<Insert> {
        vec![("path", None), ("go.opentelemetry.io", None)]
    }

    fn build(inserts: &[Insert]) -> PrefixTree {
        let mut t = PrefixTree::new();
        for (s, deny) in inserts {
            match deny {
                Some(sug) => t.insert_deny(s, *sug),
                None => t.insert_allow(s),
            }
        }
        t
    }

    fn expected_len(entry: &str) -> isize {
        if entry.is_empty() {
            -1
        } else {
            entry.len() as isize
        }
    }

    /// depguard v2.3.0 `internal/utils/prefix_tree_test.go`
    /// `prefixTreeSearchScenarios`, transliterated: (name, inserts, search,
    /// matching allow entry, matching deny entry, suggestion).
    #[test]
    fn prefix_tree_search_upstream_scenarios() {
        let scenarios: Vec<(&str, Vec<Insert>, &str, &str, &str, isize)> = vec![
            ("empty tree", vec![], "abc", "", "", 0),
            ("same as inserted", allow_entries(&["abc"]), "abc", "abc", "", 0),
            ("shorter than inserted", allow_entries(&["abc"]), "ab", "", "", 0),
            ("longer than inserted", allow_entries(&["abc"]), "abcd", "abc", "", 0),
            ("diverges from inserted", allow_entries(&["abc"]), "abd", "", "", 0),
            ("raw prefix", allow_entries(&["github.com/bob"]), "github.com/bob2", "github.com/bob", "", 0),
            ("no shared first byte", allow_entries(&["abc", "xyz"]), "xyz", "xyz", "", 0),
            ("split keeps original", allow_entries(&["abc", "abd"]), "abc", "abc", "", 0),
            ("split adds new", allow_entries(&["abc", "abd"]), "abd", "abd", "", 0),
            ("split node is not an entry", allow_entries(&["abc", "abd"]), "ab", "", "", 0),
            ("shorter inserted after longer", allow_entries(&["abc", "ab"]), "ab", "ab", "", 0),
            ("longer kept after shorter inserted", allow_entries(&["abc", "ab"]), "abc", "abc", "", 0),
            ("longer inserted after shorter", allow_entries(&["ab", "abc"]), "abc", "abc", "", 0),
            ("duplicate insert", allow_entries(&["abc", "abc"]), "abc", "abc", "", 0),
            ("insert ends at existing split node", allow_entries(&["abc", "abd", "ab"]), "ab", "ab", "", 0),
            ("insert ends above split node", allow_entries(&["abc", "abd", "a"]), "ab", "a", "", 0),
            ("longest prefix wins", allow_entries(&["ab", "abc"]), "abcd", "abc", "", 0),
            ("prefix stops partway into child", allow_entries(&["ab", "abcd"]), "abcx", "ab", "", 0),
            ("exact matches itself", allow_entries(&["abc$"]), "abc", "abc$", "", 0),
            ("exact does not match longer", allow_entries(&["abc$"]), "abcd", "", "", 0),
            ("exact passed through to longer entry", allow_entries(&["ab$", "abc"]), "abc", "abc", "", 0),
            ("exact passed through to longer prefix", allow_entries(&["ab$", "abc"]), "abcd", "abc", "", 0),
            ("longer exact falls back to prefix", allow_entries(&["ab", "abc$"]), "abcd", "ab", "", 0),
            ("exact inserted at split", allow_entries(&["abc", "ab$"]), "abcd", "abc", "", 0),
            ("exact split keeps exactness", allow_entries(&["abc$", "abd"]), "abcd", "", "", 0),
            ("prefix and exact same entry longer", allow_entries(&["ab$", "ab"]), "abc", "ab", "", 0),
            ("prefix and exact same entry exact wins", allow_entries(&["ab$", "ab"]), "ab", "ab$", "", 0),
            ("radix words first", allow_entries(RADIXWORDS), "romane", "romane", "", 0),
            ("radix words middle", allow_entries(RADIXWORDS), "rubens", "rubens", "", 0),
            ("radix words last", allow_entries(RADIXWORDS), "rubicundus", "rubicundus", "", 0),
            ("radix words shared prefix", allow_entries(RADIXWORDS), "rom", "", "", 0),
            ("radix words partial branch", allow_entries(RADIXWORDS), "rubic", "", "", 0),
            ("import path root", allow_entries(IMPORTPATHS), "github.com/org/legacy/", "github.com/org/legacy/", "", 0),
            ("import path nested", allow_entries(IMPORTPATHS), "github.com/org/legacy/auth/", "github.com/org/legacy/auth/", "", 0),
            ("import path sibling", allow_entries(IMPORTPATHS), "github.com/org/v2", "github.com/org/v2", "", 0),
            ("import path shared prefix", allow_entries(IMPORTPATHS), "github.com/org/", "", "", 0),
            ("import path sibling sorted before nested", allow_entries(IMPORTPATHS), "github.com/org/legacy/api", "github.com/org/legacy/", "", 0),
            ("import path sibling sorted after nested", allow_entries(IMPORTPATHS), "github.com/org/legacy/db", "github.com/org/legacy/", "", 0),
            ("import path below nested", allow_entries(IMPORTPATHS), "github.com/org/legacy/auth/x", "github.com/org/legacy/auth/", "", 0),
            ("unrelated import", allow_entries(IMPORTPATHS), "zilld.io/pkg/e", "", "", 0),
            ("relative import of root entry", allow_entries(&["os/exec", "path"]), "./os/exec", "", "", 0),
            ("absolute import of root entry", allow_entries(&["os/exec", "path"]), "/os/exec", "", "", 0),
            ("import path without trailing slash", allow_entries(IMPORTPATHS), "github.com/org/legacy", "", "", 0),
            ("relative path entry", allow_entries(&["./relative/path"]), "./relative/path/nested", "./relative/path", "", 0),
            ("absolute path entry", allow_entries(&["/absolute/path"]), "/absolute/path/nested", "/absolute/path", "", 0),
            ("exact std entry beside domain", allow_entries(&["go/ast$", "go/token$", "go.opentelemetry.io", "golang.org/x"]), "go/token", "go/token$", "", 0),
            ("exact std entry subpackage", allow_entries(&["go/ast$", "go/token$", "go.opentelemetry.io", "golang.org/x"]), "go/token/fake", "", "", 0),
            ("domain beside exact std entries", allow_entries(&["go/ast$", "go/token$", "go.opentelemetry.io", "golang.org/x"]), "go.opentelemetry.io/otel", "go.opentelemetry.io", "", 0),
            ("import path nested exact", allow_entries(&["github.com/org/legacy/", "github.com/org/legacy/auth$"]), "github.com/org/legacy/auth/x", "github.com/org/legacy/", "", 0),
            ("deny nested uses nested suggestion", nested_deny(), "some/pkg/a/foo/bar", "", "some/pkg/a/foo", 1),
            ("deny sibling sorted before nested", nested_deny(), "some/pkg/a/bar", "", "some/pkg/a", 0),
            ("deny sibling sorted after nested", nested_deny(), "some/pkg/a/zed", "", "some/pkg/a", 0),
            ("deny nested exact uses exact suggestion", nested_deny(), "some/pkg/b/foo", "", "some/pkg/b/foo$", 3),
            ("deny sibling sorted after nested exact", nested_deny(), "some/pkg/b/zed", "", "some/pkg/b/", 2),
            ("deny below nested exact", nested_deny(), "some/pkg/b/foo/bar", "", "some/pkg/b/", 2),
            ("allow and deny on different nodes", allow_and_deny(), "some/pkg/a/foo/bar", "some/pkg/a/foo", "some/pkg/a", 0),
            ("allow and deny only deny matches", allow_and_deny(), "some/pkg/a/baz", "", "some/pkg/a", 0),
            ("exact allow and prefix deny same entry", exact_tie(), "some/pkg/e", "some/pkg/e$", "some/pkg/e", 0),
            ("exact allow and prefix deny subpackage", exact_tie(), "some/pkg/e/x", "", "some/pkg/e", 0),
            ("deny prefix and exact same entry exact", deny_both_kind(), "ab", "", "ab$", 1),
            ("deny prefix and exact same entry prefix", deny_both_kind(), "ab/x", "", "ab", 0),
            ("root entry matches subpackage", dot_entries(), "path/filepath", "path", "", 0),
            ("domain entry matches with dot", dot_entries(), "go.opentelemetry.io/otel", "go.opentelemetry.io", "", 0),
        ];
        assert_eq!(scenarios.len(), 63);
        for (name, inserts, search, allow, deny, sug) in scenarios {
            let (a, d, s) = build(&inserts).search(search);
            assert_eq!(a, expected_len(allow), "{name}: allow");
            assert_eq!(d, expected_len(deny), "{name}: deny");
            let want_sug = if deny.is_empty() { -1 } else { sug };
            assert_eq!(s, want_sug, "{name}: suggestion");
        }
    }

    fn rule(mode: ListMode, allow: &[&str], deny: &[(&str, &str)]) -> DepguardRule {
        DepguardRule {
            name: "main".into(),
            list_mode: mode,
            files: Vec::new(),
            allow: allow.iter().map(|s| s.to_string()).collect(),
            deny: deny
                .iter()
                .map(|(p, d)| DenyEntry { pkg: p.to_string(), desc: d.to_string() })
                .collect(),
        }
    }

    fn fake_std() -> Result<&'static [String], &'static str> {
        static STD: OnceLock<Vec<String>> = OnceLock::new();
        Ok(STD.get_or_init(|| {
            ["fmt$", "net$", "net/http$", "os$"].iter().map(|s| s.to_string()).collect()
        }))
    }

    fn allowed(r: &DepguardRule, imp: &str) -> (bool, Option<String>) {
        let l = compile_list(r, fake_std).expect("compiles");
        let (ok, sugg) = l.import_allowed(imp);
        (ok, sugg.map(str::to_string))
    }

    #[test]
    fn default_rule_allows_only_exact_std_packages() {
        let r = DepguardRule::default();
        assert!(allowed(&r, "fmt").0);
        assert!(allowed(&r, "net/http").0);
        // v2.2.1 matched `$gostd` as GOROOT/src directory prefixes, so a
        // dotless module path starting with `net` passed.
        assert!(!allowed(&r, "netx/sub").0);
        assert!(!allowed(&r, "net/http/fake").0);
        assert!(!allowed(&r, "github.com/foo/bar").0);
    }

    #[test]
    fn longest_deny_wins_regardless_of_sort_order() {
        // v2.2.1 looked only at the entry sorted just before the import:
        // `x/b/c` hid `x` from `x/y` and `xy`.
        let r = rule(ListMode::Lax, &[], &[("x", "no x"), ("x/b/c", "no xbc")]);
        assert_eq!(allowed(&r, "x/y"), (false, Some("no x".into())));
        assert_eq!(allowed(&r, "xy"), (false, Some("no x".into())));
        assert_eq!(allowed(&r, "x/b/c/d"), (false, Some("no xbc".into())));
        assert_eq!(allowed(&r, "y").0, true);
    }

    #[test]
    fn strict_dotless_allow_matches_dotted_import() {
        // v2.2.1 kept an entry without `.` or `/` off imports containing `.`.
        let r = rule(ListMode::Strict, &["example"], &[]);
        assert!(allowed(&r, "example.com/a").0);
        let r = rule(ListMode::Strict, &["netx/x", "netx/x/b$"], &[("netx/x/b", "no xb")]);
        assert!(allowed(&r, "netx/x/b").0, "exact allow beats prefix deny of equal length");
        assert_eq!(allowed(&r, "netx/x/b/c"), (false, Some("no xb".into())));
    }

    #[test]
    fn lax_deny_only() {
        let r = rule(ListMode::Lax, &[], &[("github.com/sirupsen/logrus", "  use log/slog ")]);
        assert_eq!(allowed(&r, "github.com/sirupsen/logrus"), (false, Some("use log/slog".into())));
        assert!(allowed(&r, "github.com/foo/bar").0);
    }

    #[test]
    fn repeated_deny_keeps_the_last_desc() {
        let r = rule(ListMode::Lax, &[], &[("a", "first"), ("a", "second")]);
        assert_eq!(allowed(&r, "a"), (false, Some("second".into())));
    }

    #[test]
    fn list_mode_parse_is_case_insensitive() {
        assert_eq!(ListMode::parse(""), ListMode::Original);
        assert_eq!(ListMode::parse("Strict"), ListMode::Strict);
        assert_eq!(ListMode::parse("LAX"), ListMode::Lax);
        assert_eq!(ListMode::parse("STR\u{130}CT"), ListMode::Strict);
        assert_eq!(ListMode::parse("bogus"), ListMode::Unknown("bogus".into()));
    }

    #[test]
    fn compile_errors_follow_upstream_order_and_prefixes() {
        let opts = |rules: Vec<DepguardRule>| DepguardOptions { rules };
        let named = |name: &str, mut r: DepguardRule| {
            r.name = name.into();
            r
        };
        assert_eq!(
            compile(&opts(vec![rule(ListMode::Original, &["", "os"], &[])]), fake_std).err(),
            Some("main: allow contains an empty package".into())
        );
        // Measured on golangci-lint 2.16.0 (e2 in the PR's scratch module).
        let rules = vec![
            named(
                "zed",
                rule(ListMode::Unknown("bogus".into()), &["", "os"], &[("", "d"), ("", "e")]),
            ),
            named("alpha", rule(ListMode::Lax, &[], &[])),
            named("mid", rule(ListMode::Original, &["os"], &[])),
        ];
        assert_eq!(
            compile(&opts(rules), fake_std).err(),
            Some(
                "alpha: must have an Allow and/or Deny package list\n\
                 zed: bogus is not a known list mode\n\
                 allow contains an empty package\n\
                 deny contains an empty package"
                    .into()
            )
        );
        // `$gostd` alone is a list; the stand-in never fails.
        assert!(compile_error(&opts(vec![rule(ListMode::Original, &["$gostd"], &[])])).is_none());
        assert!(compile_error(&DepguardOptions::default()).is_none());
    }

    #[test]
    fn split_inside_a_multibyte_character() {
        // `é` and `è` share their first byte; upstream splits on bytes.
        let t = build(&[("é", None), ("è", Some(0))]);
        assert_eq!(t.search("é/x"), (2, -1, -1));
        assert_eq!(t.search("è"), (-1, 2, 0));
        assert_eq!(t.search("\u{e0}"), (-1, -1, -1));
    }

    fn files_rule(files: &[&str]) -> CompiledList {
        let mut r = rule(ListMode::Original, &["os"], &[]);
        r.files = files.iter().map(|s| s.to_string()).collect();
        compile_list(&r, fake_std).expect("compiles")
    }

    /// `list.fileMatch` on absolute (`filepath.ToSlash`) file names: OR of
    /// the globs, minus the negated ones; `$all` / `$test` are globs too.
    #[test]
    fn file_match_like_upstream() {
        let m = |files: &[&str], f: &str| files_rule(files).file_match(f);
        assert!(m(&[], "/r/a.go"));
        assert!(m(&["$all", "!$test"], "/r/a.go"));
        assert!(!m(&["$all", "!$test"], "/r/a_test.go"));
        assert!(m(&["$test"], "/r/a_test.go"));
        assert!(!m(&["$test"], "/r/a.go"));
        // only a negation: every other file is in
        assert!(m(&["!$test"], "/r/a.go"));
        // OR, not AND
        assert!(m(&["**/a.go", "**/b.go"], "/r/b.go"));
        // `*` stops at `/`, `**` does not
        assert!(!m(&["*.go"], "/r/a.go"));
        assert!(m(&["**/r/*.go"], "/r/a.go"));
        assert!(!m(&["**/r/*.go"], "/r/s/a.go"));
        assert!(m(&["**/u?e/*.go"], "/r/use/a.go"));
        assert!(m(&["{,**/}use/*.go"], "/r/use/a.go"));
        assert!(m(&["**/{a*,b}x.go"], "/r/aaax.go"));
        // `$all` needs a `/`: a bare file name is in no list
        assert!(!m(&["$all"], "a.go"));
    }

    /// `"<exp> could not be compiled: <err>"`, after the list-mode error and
    /// before the allow/deny ones; the expansion (not the `!`) is quoted.
    #[test]
    fn files_compile_errors() {
        let mut r = rule(ListMode::Unknown("bogus".into()), &[""], &[]);
        r.files = vec!["$all".into(), "!{a,b".into(), "[z-a]".into(), "a\\".into()];
        assert_eq!(
            compile_list(&r, fake_std).err().map(|e| e.join("\n")).as_deref(),
            Some(
                "bogus is not a known list mode\n\
                 {a,b could not be compiled: glob: syntax error at 4: unclosed `{`\n\
                 [z-a] could not be compiled: glob: syntax error at 5: range hi character is less than lo\n\
                 a\\ could not be compiled: glob: syntax error at 2: trailing backslash\n\
                 allow contains an empty package\n\
                 must have an Allow and/or Deny package list"
            )
        );
    }

    /// Equal settings share one compiled form; settings that differ in any
    /// field do not, however alternately they are asked for.
    #[test]
    fn configured_is_keyed_by_the_whole_settings() {
        let base = || DepguardRule {
            name: "keyed".into(),
            list_mode: ListMode::Lax,
            files: vec!["**/a.go".into()],
            allow: vec!["os".into()],
            deny: vec![DenyEntry { pkg: "fmt".into(), desc: "one".into() }],
        };
        let one = |edit: fn(&mut DepguardRule)| {
            let mut r = base();
            edit(&mut r);
            DepguardOptions { rules: vec![r] }
        };
        let all = [
            one(|_| {}),
            one(|r| r.name = "other".into()),
            one(|r| r.list_mode = ListMode::Strict),
            one(|r| r.files = vec!["**/b.go".into()]),
            one(|r| r.allow = vec!["io".into()]),
            one(|r| r.deny[0].pkg = "log".into()),
            one(|r| r.deny[0].desc = "two".into()),
        ];
        let first: Vec<_> = all.iter().map(configured).collect();
        for (i, opts) in all.iter().enumerate() {
            assert!(Arc::ptr_eq(&first[i], &configured(&opts.clone())), "{i}");
            for (j, other) in first.iter().enumerate() {
                assert_eq!(i == j, Arc::ptr_eq(&first[i], other), "{i} {j}");
            }
            let want = compile(opts, gostd_packages).expect("compiles");
            let got = first[i].lists().expect("compiles");
            assert_eq!(format!("{got:?}"), format!("{want:?}"), "{i}");
            // Compiled once: the second caller gets the same lists.
            let again = configured(opts);
            assert!(std::ptr::eq(got, again.lists().expect("compiles")), "{i}");
        }
    }

    /// golangci fails every package on settings that do not compile, so the
    /// error must come back each time, not only to the package that compiled.
    #[test]
    fn configured_repeats_the_error() {
        let mut r = rule(ListMode::Unknown("bogus".into()), &["os"], &[]);
        r.name = "broken".into();
        let opts = DepguardOptions { rules: vec![r] };
        for _ in 0..2 {
            assert_eq!(
                configured(&opts).lists().err().as_deref(),
                Some("broken: bogus is not a known list mode")
            );
        }
    }

    #[test]
    fn std_filter_drops_cmd_vendor_internal() {
        for p in ["cmd", "cmd/go", "vendor", "vendor/x", "internal", "internal/abi", "a/internal/b", "a/internal"] {
            assert!(!is_std_pkg(p), "{p}");
        }
        for p in ["fmt", "net/http", "internalx", "a/internals"] {
            assert!(is_std_pkg(p), "{p}");
        }
    }
}
