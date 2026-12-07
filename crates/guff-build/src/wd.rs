//! The working directory and absolute paths the way `cmd/go` builds them.
//!
//! `go list` never resolves symlinks. `base.Cwd()` is `os.Getwd()`, which
//! returns `$PWD` when it names the same directory as `.` (the shell's
//! *logical* path), and everything after that — the module root found by
//! walking up from it, `filepath.Join(dir, pattern)` for `./x` patterns,
//! go.work `use` and local `replace` directories, every `Dir` / `GoFiles` /
//! `EmbedFiles` entry — is a lexical join and `filepath.Clean` of it.
//!
//! Rust's `current_dir()` is `getcwd(3)`, the *physical* path, and
//! `canonicalize()` resolves every link. A native lister built on those two,
//! run from a directory reached through a symlink (`/var/folders/...` on
//! macOS is itself one, to `/private/var/...`), hands the linter paths no
//! other part of the run can relate to the config directory, and every
//! issue prints as `../../../../private/var/.../x.go`.

use std::io;
use std::path::{Component, Path, PathBuf};

/// `os.Getwd`: `$PWD` when it is absolute and names the same file as `.`,
/// otherwise the physical working directory.
pub fn getwd() -> io::Result<PathBuf> {
    if let Some(pwd) = std::env::var_os("PWD") {
        let pwd = PathBuf::from(pwd);
        if pwd.is_absolute() && same_file(&pwd, Path::new(".")) {
            return Ok(pwd);
        }
    }
    std::env::current_dir()
}

#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_file(_a: &Path, _b: &Path) -> bool {
    false
}

/// File name of the `go` toolchain binary on this platform: `go.exe` on
/// Windows, `go` elsewhere. `Command::new("go")` resolves either spelling,
/// but stat-based PATH probes (`Path::is_file`) need the real name — on
/// Windows `.../go` never exists, so a probe spelled `go` reports the
/// toolchain missing on every Windows machine.
pub fn go_binary_name() -> &'static str {
    if cfg!(windows) {
        "go.exe"
    } else {
        "go"
    }
}

/// `filepath.Clean`, lexically: drops `.` elements, folds `name/..`, and
/// keeps `..` at the root of an absolute path at the root.
pub fn clean_path(path: &Path) -> PathBuf {
    let mut out: Vec<Component<'_>> = Vec::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => match out.last() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir) | Some(Component::Prefix(_)) => {}
                _ => out.push(c),
            },
            other => out.push(other),
        }
    }
    if out.is_empty() {
        return PathBuf::from(".");
    }
    out.iter().map(|c| c.as_os_str()).collect()
}

/// `filepath.Abs` against [`getwd`]: `path` joined onto the logical working
/// directory when relative, then [`clean_path`]. No symlink is resolved.
pub fn abs_path(path: &Path) -> io::Result<PathBuf> {
    if path.is_absolute() {
        return Ok(clean_path(path));
    }
    Ok(clean_path(&getwd()?.join(path)))
}

/// `filepath.Join(base, rel)`: lexical, cleaned. `rel` absolute replaces `base`.
pub fn join_clean(base: &Path, rel: &Path) -> PathBuf {
    clean_path(&base.join(rel))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_matches_filepath_clean() {
        for (input, want) in [
            ("/a/b/../c", "/a/c"),
            ("/a/./b/", "/a/b"),
            ("/../a", "/a"),
            ("/a/b/../../..", "/"),
            ("a/../..", ".."),
            ("a/..", "."),
            ("", "."),
        ] {
            assert_eq!(clean_path(Path::new(input)), PathBuf::from(want), "{input}");
        }
    }
}
