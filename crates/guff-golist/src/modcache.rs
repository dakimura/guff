//! GOMODCACHE discovery and `module@version` directory layout.

use std::env;
use std::path::{Path, PathBuf};

use crate::escape::{escape_path, escape_version};

/// Resolved module cache root (`GOMODCACHE`).
#[derive(Debug, Clone)]
pub struct ModCache {
    pub root: PathBuf,
}

impl ModCache {
    pub fn from_env() -> Self {
        Self {
            root: default_gomodcache(),
        }
    }

    pub fn with_root(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
        }
    }
}

/// Directory containing the extracted sources for `module_path`@`version`.
pub fn module_dir(cache: &Path, module_path: &str, version: &str) -> Option<PathBuf> {
    let escaped = escape_path(module_path)?;
    Some(cache.join(format!("{escaped}@{}", escape_version(version)?)))
}

/// The `go.mod` of `module_path`@`version` as it was downloaded, which it is
/// without the sources too.
pub(crate) fn module_go_mod(cache: &Path, module_path: &str, version: &str) -> Option<PathBuf> {
    downloaded(cache, module_path, version, "mod")
}

/// The file with the checksum of `module_path`@`version`, as it goes into
/// `go.sum`.
pub(crate) fn module_zip_hash(cache: &Path, module_path: &str, version: &str) -> Option<PathBuf> {
    downloaded(cache, module_path, version, "ziphash")
}

/// `modfetch.CachePath`.
fn downloaded(cache: &Path, module_path: &str, version: &str, suffix: &str) -> Option<PathBuf> {
    let dir = cache.join("cache").join("download").join(escape_path(module_path)?).join("@v");
    Some(dir.join(format!("{}.{suffix}", escape_version(version)?)))
}

/// Default `GOMODCACHE` without shelling out to `go env`.
///
/// Order: `$GOMODCACHE` → `$GOPATH/pkg/mod` → `$HOME/go/pkg/mod`.
pub fn default_gomodcache() -> PathBuf {
    if let Ok(v) = env::var("GOMODCACHE") {
        if !v.is_empty() {
            return PathBuf::from(v);
        }
    }
    if let Ok(gopath) = env::var("GOPATH") {
        let first = gopath
            .split(if cfg!(windows) { ';' } else { ':' })
            .find(|p| !p.is_empty());
        if let Some(p) = first {
            return PathBuf::from(p).join("pkg").join("mod");
        }
    }
    // Go's own default is `$HOME/go/pkg/mod`, with the home directory read
    // from `%USERPROFILE%` on Windows (where `$HOME` is usually unset).
    let home = env::var_os("HOME").filter(|h| !h.is_empty()).or_else(|| {
        #[cfg(windows)]
        {
            env::var_os("USERPROFILE").filter(|h| !h.is_empty())
        }
        #[cfg(not(windows))]
        {
            None
        }
    });
    home.map(|h| PathBuf::from(h).join("go").join("pkg").join("mod"))
        .unwrap_or_else(|| PathBuf::from("go/pkg/mod"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_dir_joins_escaped_path() {
        let dir = module_dir(Path::new("/mod"), "github.com/Foo/bar", "v1.2.3").unwrap();
        assert_eq!(
            dir,
            PathBuf::from("/mod/github.com/!foo/bar@v1.2.3")
        );
        let dir = module_dir(Path::new("/mod"), "ex.com/a", "v1.0.0-RC1").unwrap();
        assert_eq!(dir, PathBuf::from("/mod/ex.com/a@v1.0.0-!r!c1"));
        assert_eq!(
            module_go_mod(Path::new("/mod"), "github.com/Foo/bar", "v1.0.0-RC1").unwrap(),
            PathBuf::from("/mod/cache/download/github.com/!foo/bar/@v/v1.0.0-!r!c1.mod")
        );
    }
}
