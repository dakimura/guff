//! Whether `cmd/go` reads a `go.mod` or `go.work` without complaint.
//!
//! The lister's own parsers pass over what they do not know, while
//! `modfile.Parse` refuses it: `go list` exits 1 before it looks at a package,
//! and golangci-lint's run fails (exit 3). So the files are gone through once
//! more here, by the rules of `x/mod`'s lexer and `(*File).add`.
//!
//! Nothing is phrased. A line that is refused, or that is not plain enough to
//! be sure of (a version `go` would look up, quotes the parsers downstream do
//! not take off), is for `go list` to read.

use std::path::Path;

use guff_build::{join_clean, ModFile, Replace};
use rustc_hash::FxHashSet;

use crate::bail::{Bail, BailReason};
use crate::goenv::{self, GoEnv};
use crate::graph::{canonical, is_of_path_major};
use crate::vendor::load_vendor_index;
use crate::workspace::{Workspace, WorkspaceModule};

/// `LoadWorkFile` and `loadModFile` for every file of `workspace`. `local` is
/// the version of the toolchain, `host` the GOOS and GOARCH it is built for.
pub(crate) fn check(workspace: &Workspace, env: &GoEnv, local: &str, host: (&str, &str)) -> Result<(), Bail> {
    let work = workspace.root.join("go.work");
    let in_workspace = work.is_file();
    if in_workspace {
        let text = read(&work)?;
        let file = parse(&text, Kind::Work, local).map_err(|line| unread(&work, line))?;
        let mut used = FxHashSet::default();
        if !file.uses.iter().all(|dir| used.insert(join_clean(&workspace.root, Path::new(dir)))) {
            return Err(unread(&work, "use"));
        }
        // `gover.FromGoWork`.
        goenv::check_toolchain(env, local, file.go.unwrap_or("1.18"), file.toolchain, host)?;
    }
    for module in &workspace.modules {
        let path = module.dir.join("go.mod");
        let text = read(&path)?;
        let file = parse(&text, Kind::Mod, local).map_err(|line| unread(&path, line))?;
        if !file.is_what_was_read(&module.mod_file) || file.names_its_go_twice() {
            return Err(unread(&path, "go.mod"));
        }
        if !in_workspace {
            goenv::check_toolchain(env, local, file.go.unwrap_or("1.16"), file.toolchain, host)?;
        }
    }
    Ok(())
}

/// Whether `go list -m` gets as far as the module graph for the go.mod in
/// `root`, which no go.work has a say in; `None` when that is not certain, or
/// it refuses the vendor directory.
/// `goroot` is that of the `go` on the PATH. `Some(true)` when the module or
/// `GOTOOLCHAIN` asks for another one, to which `go` then switches.
pub fn reads_go_mod(root: &Path, goroot: &Path) -> Option<bool> {
    let mod_file = guff_build::parse_mod_file(&root.join("go.mod")).ok()?;
    let local = crate::resolve::toolchain_version(goroot)?;
    let env = GoEnv::load(goroot);
    let text = read(&root.join("go.mod")).ok()?;
    let switches = parse(&text, Kind::Mod, &local).ok()?.switches(&env.get("GOTOOLCHAIN"), &local);
    let workspace = Workspace {
        root: root.to_path_buf(),
        go_version: mod_file.go_version.clone(),
        godebugs: mod_file.godebugs.clone(),
        modules: vec![WorkspaceModule { dir: root.to_path_buf(), mod_file }],
        replaces: Vec::new(),
    };
    check(&workspace, &env, &local, guff_build::host_platform()).ok()?;
    workspace.check_replaces().ok()?;
    if let Some(vendor) = load_vendor_index(&workspace).ok()? {
        vendor.check_consistency(&workspace, &local).ok()?;
    }
    Some(switches)
}

/// Whether `go.work` or `GOTOOLCHAIN` asks for another Go than `local`, to
/// which `go` then switches if it may.
pub(crate) fn switches(workspace: &Workspace, env: &GoEnv, local: &str) -> Option<bool> {
    let text = read(&workspace.root.join("go.work")).ok()?;
    Some(parse(&text, Kind::Work, local).ok()?.switches(&env.get("GOTOOLCHAIN"), local))
}

fn read(file: &Path) -> Result<String, Bail> {
    std::fs::read_to_string(file).map_err(|e| Bail::new(BailReason::Io, format!("{}: {e}", file.display())))
}

fn unread(file: &Path, line: &str) -> Bail {
    Bail::new(BailReason::Io, format!("{}: `{line}` is `go list`'s to read", file.display()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Mod,
    Work,
}

#[derive(Debug, Default)]
struct File<'a> {
    module: Option<&'a str>,
    go: Option<&'a str>,
    toolchain: Option<&'a str>,
    uses: Vec<&'a str>,
    requires: FxHashSet<&'a str>,
    replaces: Vec<(&'a str, &'a str)>,
    /// Versions of the module itself, for [`File::retracts_its_own`].
    retracts: Vec<(&'a str, &'a str)>,
}

impl File<'_> {
    /// Whether another Go than `local` runs with a `GOTOOLCHAIN` of `setting`,
    /// given that one does.
    fn switches(&self, setting: &str, local: &str) -> bool {
        let toolchain = self.toolchain.and_then(|name| name.strip_prefix("go"));
        let newer = |version: &str| guff_gover::compare(version, local) > 0;
        goenv::names_other_toolchain(setting, local) || self.go.into_iter().chain(toolchain).any(newer)
    }

    /// `fixRetract`, which waits for the `module` line: it may come last.
    fn retracts_its_own(&self) -> bool {
        let of_module = |version: &str| self.module.is_some_and(|path| is_module(path, version));
        self.retracts.iter().all(|(low, high)| of_module(low) && of_module(high))
    }

    /// `go 1.24.1` and `toolchain go1.24.1`: `go list` asks for `go mod tidy`,
    /// which drops the second. In a `go.work` it does not mind.
    fn names_its_go_twice(&self) -> bool {
        let toolchain = self.toolchain.and_then(|name| name.strip_prefix("go"));
        self.go.zip(toolchain).is_some_and(|(go, toolchain)| guff_gover::compare(go, toolchain) == 0)
    }

    /// The parser the listing goes by reads by line, not by token. Where the
    /// two differ (a tab after the verb), it has not seen what `go` sees.
    fn is_what_was_read(&self, read: &ModFile) -> bool {
        let key = |r: &Replace| self.replaces.contains(&(r.old_path.as_str(), r.old_version.as_str()));
        self.module == Some(read.module_path.as_str())
            && self.go == read.go_version.as_deref()
            && self.requires.len() == read.requires.len()
            && read.requires.iter().all(|r| self.requires.contains(r.path.as_str()))
            && self.replaces.len() == read.replaces.len()
            && read.replaces.iter().all(key)
    }
}

/// `Err` holds the line that stops it.
fn parse<'a>(text: &'a str, kind: Kind, local: &str) -> Result<File<'a>, &'a str> {
    let mut file = File::default();
    let mut block: Option<(&str, &str)> = None;
    for line in text.lines() {
        let words = tokens(line).ok_or(line.trim())?;
        let known = |verb: &str| match kind {
            Kind::Mod => {
                matches!(verb, "module" | "godebug" | "require" | "exclude" | "replace" | "retract" | "tool" | "ignore")
            }
            Kind::Work => matches!(verb, "godebug" | "use" | "replace"),
        };
        let ok = match (block, &words[..]) {
            (_, []) => true,
            (Some(_), [")"]) => {
                block = None;
                true
            }
            (Some(_), [")", ..]) => false,
            (Some((verb, _)), args) => file.add(verb, args, kind, local),
            (None, [verb, "("]) if known(verb) => {
                block = Some((verb, line.trim()));
                true
            }
            (None, [verb, "(", ")"]) if known(verb) => true,
            (None, [verb, args @ ..]) => file.add(verb, args, kind, local),
        };
        if !ok {
            return Err(line.trim());
        }
    }
    match block {
        Some((_, line)) => Err(line),
        None if !file.retracts_its_own() => Err("retract"),
        None => Ok(file),
    }
}

impl<'a> File<'a> {
    /// `(*File).add`, `(*WorkFile).add`.
    fn add(&mut self, verb: &str, args: &[&'a str], kind: Kind, local: &str) -> bool {
        let since = |go: &str| guff_gover::compare(local, go) >= 0;
        // `parseString`; the listing goes by none of these, or unquotes them.
        let args: Vec<&'a str> = match verb {
            "exclude" | "retract" | "tool" | "ignore" => args.iter().map(|arg| unquote(arg)).collect(),
            _ if args.iter().any(|arg| arg.starts_with('"')) => return false,
            _ => args.to_vec(),
        };
        match (kind, verb, &args[..]) {
            (_, "go", [version]) => self.go.replace(version).is_none() && is_go_version(version),
            (_, "toolchain", [name]) => {
                // `default` has `go list` ask for `go mod tidy`.
                let plain = name.strip_prefix("go").is_some_and(|v| v.starts_with("1.") && guff_gover::is_valid(v));
                self.toolchain.replace(name).is_none() && plain
            }
            (_, "godebug", [entry]) => since("1.23") && entry.contains('='),
            (_, "replace", _) => self.replace(&args),
            (Kind::Work, "use", [dir]) => {
                self.uses.push(dir);
                true
            }
            (Kind::Mod, "module", [path]) => {
                self.module.replace(path).is_none() && is_import_path(path) && !is_meta_package(path)
            }
            // A path required twice has `go list` ask for `go mod tidy`.
            (Kind::Mod, "require", [path, version]) => is_module(path, version) && self.requires.insert(path),
            (Kind::Mod, "exclude", [path, version]) => is_module(path, version),
            (Kind::Mod, "retract", [version] | ["[", version, ",", _, "]"]) => {
                self.retracts.push((version, args.get(3).unwrap_or(version)));
                true
            }
            (Kind::Mod, "tool", [path]) => since("1.24") && is_import_path(path),
            (Kind::Mod, "ignore", [_]) => since("1.25"),
            _ => false,
        }
    }

    fn replace(&mut self, args: &[&'a str]) -> bool {
        let (old, new) = match args {
            [path, "=>", new @ ..] => ((*path, ""), new),
            [path, version, "=>", new @ ..] if is_module(path, version) => ((*path, *version), new),
            _ => return false,
        };
        let new_is_plain = match new {
            [dir] => is_directory(dir) && !dir.contains('\\'),
            [path, version] => !is_directory(path) && is_module(path, version),
            _ => false,
        };
        // Whether two for the same module agree, `check_replaces` looks at.
        self.replaces.push(old);
        new_is_plain && is_of_path_major("v0.0.0", old.0).is_some()
    }
}

fn unquote(word: &str) -> &str {
    word.strip_prefix('"').and_then(|w| w.strip_suffix('"')).unwrap_or(word)
}

/// `(*input).readToken` over one line, without its comment. `None` for what
/// the lexer refuses, and for a string with an escape in it, or in backquotes.
fn tokens(line: &str) -> Option<Vec<&str>> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b' ' | b'\t' | b'\r' => at += 1,
            b'/' if bytes[at..].starts_with(b"//") => break,
            b'(' | b')' | b'[' | b']' | b'{' | b'}' | b',' => {
                out.push(&line[at..=at]);
                at += 1;
            }
            b'"' => {
                let len = line[at + 1..].find('"')?;
                let quoted = &line[at..at + len + 2];
                if quoted.contains('\\') {
                    return None;
                }
                out.push(quoted);
                at += len + 2;
            }
            _ => {
                let start = at;
                while at < bytes.len() && !b" \t\r()[]{},".contains(&bytes[at]) && !bytes[at..].starts_with(b"//") {
                    let refused = bytes[at..].starts_with(b"/*") || b"\"'`".contains(&bytes[at]);
                    if refused || !bytes[at].is_ascii_graphic() {
                        return None;
                    }
                    at += 1;
                }
                out.push(&line[start..at]);
            }
        }
    }
    Some(out)
}

/// `modfile.GoVersionRE`.
fn is_go_version(version: &str) -> bool {
    version.contains('.') && !version.starts_with('0') && guff_gover::is_valid(version)
}

fn is_canonical(version: &str) -> bool {
    canonical(version).as_deref() == Some(version)
}

/// `parseVersion` and `module.CheckPathMajor`.
fn is_module(path: &str, version: &str) -> bool {
    is_import_path(path) && is_canonical(version) && is_of_path_major(version, path) == Some(true)
}

/// `modfile.IsDirectoryPath`, for the paths of this system.
fn is_directory(path: &str) -> bool {
    matches!(path, "." | "..") || ["./", "../", "/"].iter().any(|p| path.starts_with(p)) || Path::new(path).is_absolute()
}

/// `search.IsMetaPackage`: what `./...` finds in a module of that name is not
/// importable.
fn is_meta_package(path: &str) -> bool {
    matches!(path, "std" | "cmd" | "tool" | "work" | "all")
}

/// `module.CheckImportPath`, and not one of the reserved `go`, `toolchain`.
pub(crate) fn is_import_path(path: &str) -> bool {
    const WINDOWS: [&str; 22] = [
        "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1",
        "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    ];
    let element = |elem: &str| {
        let short = elem.split('.').next().unwrap_or("").to_ascii_lowercase();
        !elem.is_empty()
            && !elem.ends_with('.')
            && elem.bytes().all(|c| c.is_ascii_alphanumeric() || b"-._~+".contains(&c))
            && !WINDOWS.contains(&short.as_str())
            && !short.rsplit_once('~').is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
    };
    !path.starts_with('-') && !matches!(path, "go" | "toolchain") && path.split('/').all(element)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "module example.com/m\n\ngo 1.24\n";

    #[test]
    fn switches_to_another_go() {
        for kind in [Kind::Mod, Kind::Work] {
            let head = if matches!(kind, Kind::Mod) { "module example.com/m\n\n" } else { "" };
            let switches = |setting: &str, lines: &str| {
                parse(&format!("{head}{lines}\n"), kind, "1.26.5").ok().unwrap().switches(setting, "1.26.5")
            };
            for setting in ["", "auto", "local", "path", "local+auto", "go1.26.5", "go1.26.5+auto"] {
                assert!(!switches(setting, "go 1.26.0"), "{setting}");
                assert!(!switches(setting, "go 1.25.0\n\ntoolchain go1.26.5"), "{setting}");
            }
            assert!(switches("auto", "go 1.27.5"));
            assert!(switches("auto", "go 1.26.0\n\ntoolchain go1.27.5"));
            for setting in ["go1.27.5", "go1.27.5+auto", "go1.26.4", "go1.26.4+path"] {
                assert!(switches(setting, "go 1.26.0"), "{setting}");
            }
        }
    }

    /// Each was given to go1.27.5's `go list -- unsafe`.
    #[test]
    fn go_mod_lines() {
        let ok = |extra: &str| parse(&format!("{HEAD}{extra}\n"), Kind::Mod, "1.27.5").is_ok();
        for good in [
            "",
            "toolchain go1.24.8",
            "godebug default=go1.21",
            "require example.com/a v1.0.0 // indirect",
            "require (\n\texample.com/a v1.0.0\n\n\t// c\n\texample.com/b/v2 v2.1.0-rc.1 // indirect\n)",
            "require example.com/a v2.0.0+incompatible",
            "require gopkg.in/yaml.v3 v3.0.1",
            "require()",
            "require ( // c\n)",
            "exclude example.com/a v1.0.0",
            "exclude \"example.com/a\" v1.0.0",
            "ignore \"a b\"",
            "replace example.com/a => ./a",
            "replace example.com/a => ../a",
            "replace example.com/a v1.0.0 => example.com/b v1.2.0",
            "replace (\n\texample.com/a => ./a\n\texample.com/a v1.0.0 => ./b\n)",
            "retract v1.0.0",
            "retract [v1.0.0, v1.2.0]",
            "retract (\n\t[v1.0.0,v1.2.0] // why\n\tv1.3.0\n)",
            "tool example.com/m/cmd",
            "ignore ./node_modules",
        ] {
            assert!(ok(good), "{good}");
        }
        for bad in [
            "frobnicate x",
            "frobnicate (\n\tx\n)",
            "@@@ ???",
            "require (",
            ")",
            "require (\n\texample.com/a v1.0.0\n) x",
            "require x (\n\texample.com/a v1.0.0\n)",
            "go (\n\t1.24\n)",
            "module example.com/n",
            "go 1.23",
            "toolchain foo",
            "toolchain default",
            "toolchain go1.24.1\ntoolchain go1.24.1",
            "require example.com/a",
            "require example.com/a abc",
            "require example.com/a v1",
            "require example.com/a v2.0.0",
            "require example.com/a/v2 v1.0.0",
            "require \"exa mple\" v1.0.0",
            "require example.com/a v1.0.0\nrequire example.com/a v1.1.0",
            "exclude example.com/a",
            "replace example.com/a ./a",
            "replace example.com/a => a",
            "replace example.com/a => ./a v1.0.0",
            "exclude \"example.com/a v1.0.0",
            "exclude `example.com/a` v1.0.0",
            "exclude \"exa\\x6dple.com/a\" v1.0.0",
            "replace \"example.com/a\" => ./a",
            "retract abc",
            "retract [v1.0.0",
            "retract v2.0.0",
            "retract [v1.0.0, v1.2.0] x",
            "tool",
            "tool a b",
            "tool ./x",
            "tool bad!path",
            "tool \"\"",
            "require go v1.0.0",
            "exclude \"\" v1.0.0",
            "replace example.com/a => example.com/b/v2 v1.0.0",
            "replace example.com/a => gopkg.in/foo v1.0.0",
            "ignore",
            "godebug panicnil",
            "require /* c */ example.com/a v1.0.0",
        ] {
            assert!(!ok(bad), "{bad}");
        }
        let old = |extra: &str| parse(&format!("{HEAD}{extra}\n"), Kind::Mod, "1.22.1").is_ok();
        assert!(old("require example.com/a v1.0.0"));
        assert!(!old("tool example.com/m/cmd") && !old("ignore ./x") && !old("godebug panicnil=1"));
    }

    #[test]
    fn go_mod_heads() {
        let ok = |text: &str| parse(text, Kind::Mod, "1.27.5").is_ok();
        for path in ["example.com/m", "m", "a.b/c-d_e~f", ".x/y", "a+b"] {
            assert!(ok(&format!("module {path}\n")), "{path}");
        }
        for path in ["", "\"m\"", "a b", "m@v1", "/abs", "./x", "a/", "-a", "a./b", "x/con.y", "x~1", "go", "é", "std", "work"] {
            assert!(!ok(&format!("module {path}\n")), "{path}");
        }
        for version in ["abc", "1.24.x", "1", "v1.24", "01.24", "1.24 x"] {
            assert!(!ok(&format!("module m\ngo {version}\n")), "{version}");
        }
        assert!(ok("module m\r\n\r\ngo 1.25rc1\r\n"));
    }

    #[test]
    fn a_toolchain_that_says_what_go_says() {
        for (go, toolchain, twice) in [
            ("1.24.0", "go1.24.0", true),
            ("1.24", "go1.24", true),
            ("1.24", "go1.24.0", false),
            ("1.24.0", "go1.23.1", false),
            ("1.24.0", "go1.25.1", false),
        ] {
            let text = format!("module m\ngo {go}\ntoolchain {toolchain}\n");
            assert_eq!(parse(&text, Kind::Mod, "1.27.5").unwrap().names_its_go_twice(), twice, "{go} {toolchain}");
        }
    }

    #[test]
    fn go_work_lines() {
        let ok = |text: &str| parse(text, Kind::Work, "1.27.5").is_ok();
        for good in [
            "go 1.24\nuse .\n",
            "go 1.24\ntoolchain go1.25.1\nuse (\n\t.\n\t./a // c\n)\n",
            "use .\nreplace example.com/a => ./a\ngodebug default=go1.21\n",
        ] {
            assert!(ok(good), "{good}");
        }
        for bad in [
            "frob x\n",
            "use\n",
            "use a b\n",
            "use \"a\"\n",
            "use (\n",
            "module m\n",
            "require (\n)\n",
            "replace example.com/a => a\n",
        ] {
            assert!(!ok(bad), "{bad}");
        }
    }
}
