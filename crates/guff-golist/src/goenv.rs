//! The part of `go`'s environment that changes what `go list` answers, read
//! the way `cmd/go` does (`cfg.Getenv`): the process environment, then the
//! `go env -w` file, then `$GOROOT/go.env`.

use std::path::{Path, PathBuf};

use crate::bail::{Bail, BailReason};
use crate::modcache::default_gomodcache;
use crate::workspace::find_workspace_root;

/// The settings [`check`] looks at, for a cache key: a run whose settings
/// differ may be answered differently, or not at all.
pub const KEYS: &[&str] = &["GO111MODULE", "GOEXPERIMENT", "GOFLAGS", "GOPATH", "GOTOOLCHAIN", "GOWORK"];

/// `go`'s settings outside the process environment, each file read once.
pub struct GoEnv {
    user: String,
    goroot: String,
}

impl GoEnv {
    pub fn load(goroot: &Path) -> Self {
        let read = |p: &Path| std::fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        Self {
            user: user_env_file().map(|p| read(&p)).unwrap_or_default(),
            goroot: read(&goroot.join("go.env")),
        }
    }

    /// `cfg.Getenv`: a variable that is set but empty counts as unset.
    pub fn get(&self, key: &str) -> String {
        match std::env::var_os(key) {
            Some(v) if !v.is_empty() => v.to_string_lossy().into_owned(),
            _ => file_value(&self.user, key).or_else(|| file_value(&self.goroot, key)).unwrap_or_default().to_string(),
        }
    }
}

/// The last line for a key holds, an empty value included.
fn file_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(k, _)| *k == key)
        .map(|(_, v)| v)
        .last()
}

/// `cfg.EnvFile`: `$GOENV`, else `os.UserConfigDir()/go/env`.
fn user_env_file() -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    match var("GOENV") {
        Some(v) if v.as_os_str() == "off" => return None,
        Some(v) => return Some(v),
        None => {}
    }
    let config = if cfg!(windows) {
        var("AppData")?
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support")
    } else {
        var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))?
    };
    Some(config.join("go").join("env"))
}

/// Leave the listing to `go list` when a setting would make it answer
/// something this lister does not know about, or refuse to answer.
///
/// To be called before a cached listing is used: the answer to `GOFLAGS=x` is
/// an error whatever was listed without it.
///
/// The `-mod` of `GOFLAGS` is returned: it holds unless the caller has its own.
pub fn check(env: &GoEnv, dir: &Path) -> Result<Option<String>, Bail> {
    let bail = |key: &str, value: &str| Err(Bail::new(BailReason::Environment, format!("{key}={value}")));
    // `auto` differs from `on` only without a go.mod.
    let modules = env.get("GO111MODULE");
    if !matches!(modules.as_str(), "" | "on" | "auto") {
        return bail("GO111MODULE", &modules);
    }
    let work = env.get("GOWORK");
    match work.as_str() {
        "" | "auto" => {}
        // No go.work to leave out.
        "off" if find_workspace_root(dir).is_none() => {}
        _ => return bail("GOWORK", &work),
    }
    let flags = env.get("GOFLAGS");
    let mut mod_flag = None;
    for flag in flags.split_whitespace() {
        match flag.strip_prefix("-mod=") {
            Some(mode @ ("mod" | "readonly" | "vendor")) => mod_flag = Some(mode.to_string()),
            _ if flag_changes_nothing(flag) => {}
            _ => return bail("GOFLAGS", &flags),
        }
    }
    // `guff_build` turns the variable into tags, but not a value from a file;
    // an unknown name is an error.
    let experiment = env.get("GOEXPERIMENT");
    let in_process = std::env::var("GOEXPERIMENT").unwrap_or_default() == experiment;
    if !(in_process && guff_build::knows_goexperiments(&experiment)) {
        return bail("GOEXPERIMENT", &experiment);
    }
    // `go: GOPATH entry is relative; must be absolute path`.
    let gopath = env.get("GOPATH");
    if std::env::split_paths(&gopath).any(|p| !p.as_os_str().is_empty() && !p.is_absolute()) {
        return bail("GOPATH", &gopath);
    }
    Ok(mod_flag)
}

/// Whether a `GOFLAGS` entry says nothing about which packages there are.
fn flag_changes_nothing(flag: &str) -> bool {
    let Some(flag) = flag.strip_prefix("--").or_else(|| flag.strip_prefix('-')) else {
        return false;
    };
    let (name, value) = flag.split_once('=').unwrap_or((flag, "true"));
    match name {
        "trimpath" | "modcacherw" | "v" => matches!(value, "true" | "false"),
        // `go test`'s; `go list` passes over a flag that is another command's.
        "count" => value.parse::<u32>().is_ok(),
        "buildvcs" => matches!(value, "true" | "false" | "auto"),
        _ => false,
    }
}

/// `toolchain.Select`, as far as it decides whether the `go` at `goroot`
/// (go1.`local`…) runs at all: for a module that asks for go `go` and names
/// toolchain `toolchain`, either it is new enough or the one it switches to is
/// already in the module cache. Otherwise `go` has something to download, or
/// to refuse.
pub(crate) fn check_toolchain(
    env: &GoEnv,
    local: &str,
    go: &str,
    toolchain: Option<&str>,
    host: (&str, &str),
) -> Result<(), Bail> {
    let setting = env.get("GOTOOLCHAIN");
    let in_cache = |name: &str| {
        let (goos, goarch) = host;
        default_gomodcache().join(format!("golang.org/toolchain@v0.0.1-{name}.{goos}-{goarch}")).is_dir()
    };
    match selects(&setting, local, go, toolchain, &in_cache) {
        true => Ok(()),
        false => Err(Bail::new(
            BailReason::Toolchain,
            format!("go {go}, toolchain {toolchain:?} with GOTOOLCHAIN={setting:?} and go{local}"),
        )),
    }
}

/// Whether a `GOTOOLCHAIN` of `setting` alone has the `go` of version `local`
/// hand over to another, be it newer or older: `go1.26.5`, `go1.26.5+auto`.
pub(crate) fn names_other_toolchain(setting: &str, local: &str) -> bool {
    let min = setting.split('+').next().and_then(|min| min.strip_prefix("go"));
    min.is_some_and(|min| guff_gover::compare(min, local) != 0)
}

fn selects(setting: &str, local: &str, go: &str, toolchain: Option<&str>, in_cache: &dyn Fn(&str) -> bool) -> bool {
    let version = |name: &str| name.strip_prefix("go").filter(|v| guff_gover::is_valid(v)).map(str::to_string);
    let (min, mode) = match setting {
        "auto" | "path" => ("local", setting),
        // Without a go.env there is no switching.
        "" => ("local", ""),
        _ => match setting.split_once('+') {
            None => (setting, ""),
            Some((min, mode @ ("auto" | "path"))) => (min, mode),
            Some(_) => return false,
        },
    };
    let mut wanted = match min {
        "local" => local.to_string(),
        _ => match version(min) {
            Some(v) => v,
            None => return false,
        },
    };
    if !mode.is_empty() && toolchain != Some("default") {
        if let Some(name) = toolchain {
            let Some(named) = version(name) else {
                return false;
            };
            if guff_gover::compare(&named, &wanted) > 0 {
                wanted = named;
            }
        }
        if guff_gover::compare(go, &wanted) > 0 {
            // The first release of go1.N is go1.N.0.
            let first = guff_gover::is_lang(go) && guff_gover::compare(go, "1.21") >= 0;
            wanted = if first { format!("{go}.0") } else { go.to_string() };
        }
    } else if guff_gover::compare(go, &wanted) > 0 {
        // `go.mod requires go >= …`.
        return false;
    }
    // One found in PATH is run from there, wherever that is.
    guff_gover::compare(&wanted, local) == 0 || (mode != "path" && in_cache(&format!("go{wanted}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_follows_cmd_go() {
        let cached = |name: &str| name == "go1.27.9";
        let ok = |setting: &str, go: &str, toolchain: Option<&str>| selects(setting, "1.27.5", go, toolchain, &cached);
        for setting in ["", "local+auto", "auto", "path", "local", "go1.27.5", "go1.27.5+auto", "go1.27.5+path"] {
            assert!(ok(setting, "1.24", None), "{setting}");
            assert!(ok(setting, "1.27.5", Some("go1.27.5")), "{setting}");
            assert!(!ok(setting, "1.99", None), "{setting}");
        }
        assert!(ok("auto", "1.27.9", None));
        assert!(ok("auto", "1.24", Some("go1.27.9")));
        assert!(!ok("auto", "1.24", Some("go1.27.8")));
        assert!(!ok("auto", "1.27.9", Some("default")));
        assert!(!ok("auto", "1.24", Some("foo")));
        assert!(!ok("", "1.27.9", None));
        // A toolchain line only matters where `go` may switch.
        assert!(ok("local", "1.24", Some("go1.27.8")));
        assert!(!ok("local", "1.27.9", None));
        assert!(ok("go1.27.9", "1.24", None));
        assert!(!ok("path", "1.27.9", None));
        for bad in ["bogus", "go1.x", "go1.27.5+", "go1.27.5+x", "+auto"] {
            assert!(!ok(bad, "1.24", None), "{bad}");
        }
    }

    #[test]
    fn flags_that_change_nothing() {
        assert!(["-trimpath", "--trimpath", "-buildvcs=false", "-modcacherw", "-v", "-count=1"].into_iter().all(flag_changes_nothing));
        assert!(!["bogus", "-mod=mod", "-tags=x", "-modfile=a.mod", "-race"].into_iter().any(flag_changes_nothing));
    }

    #[test]
    fn file_values() {
        let text = "# c\nGOFLAGS=-mod=mod\r\nGOWORK=\nGOFLAGS=-tags=a\n";
        assert_eq!(file_value(text, "GOFLAGS"), Some("-tags=a"));
        assert_eq!(file_value(text, "GOWORK"), Some(""));
        assert_eq!(file_value(text, "GOPATH"), None);
    }
}
