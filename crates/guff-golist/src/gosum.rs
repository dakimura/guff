//! Whether `go.sum` lets the module cache be used: `modfetch`'s `HaveSum` and
//! `checkMod`, under `mustHaveSums`.
//!
//! With `-mod=readonly`, which is the default without a `vendor/`, `cmd/go`
//! takes no module whose checksum it has not been told. Nothing is phrased
//! here: a sum that is missing, or another one than the module cache recorded,
//! is `go list`'s to report.
//!
//! A workspace needs no sums (`mustHaveSums` is false there), but those that its
//! files have must be right: see [`GoSum::check`].

use std::cell::{OnceCell, RefCell};
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use sha2::{Digest, Sha256};

use crate::bail::{Bail, BailReason};
use crate::modcache::{module_go_mod, module_zip_hash};
use crate::workspace::Workspace;

/// `emptyGoModHash`: written by an old bug, and read as if it were not there.
const EMPTY_GO_MOD_HASH: &str = "h1:G7mAYYxgmS0lVkHyy2hEOLQCFB0DlQFTMLWggykrydY=";

/// `module version`, with `/go.mod` behind it for that file alone, to its sums.
type Sums = FxHashMap<String, Vec<String>>;

/// What the files have, once read.
struct Known {
    /// `goSum.m`: of `go.sum`, or in a workspace of `go.work.sum`.
    own: Sums,
    /// `goSum.w`: of the `go.sum` of every module of a workspace.
    modules: Sums,
}

/// The `go.sum` next to the `go.mod` of a single module, or the `go.work.sum`
/// of a workspace with the `go.sum` of each of its modules.
pub(crate) struct GoSum {
    file: PathBuf,
    /// `None` without a workspace.
    of_modules: Option<Vec<PathBuf>>,
    /// Read for the first module that needs it: a file `cmd/go` would refuse is
    /// no matter to a module that has no use for it. `Err` has the line it
    /// would refuse.
    known: OnceCell<Result<Known, String>>,
    /// The keys that were found in order.
    checked: RefCell<FxHashSet<String>>,
}

impl GoSum {
    pub fn of(workspace: &Workspace) -> Self {
        let (file, of_modules) = if workspace.has_go_work() {
            ("go.work.sum", Some(workspace.modules.iter().map(|m| m.dir.join("go.sum")).collect()))
        } else {
            ("go.sum", None)
        };
        Self { file: workspace.root.join(file), of_modules, known: OnceCell::new(), checked: RefCell::default() }
    }

    /// `fetch`: whether packages may be looked for in `path`@`version`, which is
    /// what the module is replaced by, if it is.
    pub fn check_module(&self, cache: &Path, path: &str, version: &str) -> Result<(), Bail> {
        self.check(format!("{path} {version}"), || {
            let sum = std::fs::read_to_string(module_zip_hash(cache, path, version)?).ok()?;
            // `isValidSum`: one whose writing was cut short is made anew.
            let sum = sum.trim();
            (sum.starts_with("h1:") && !sum.contains('\0')).then(|| sum.to_string())
        })
    }

    /// `goModSummary`: whether `path`@`version` may be asked for its go version,
    /// as it is once a package of it is used.
    pub fn check_go_mod(&self, cache: &Path, path: &str, version: &str) -> Result<(), Bail> {
        self.check(format!("{path} {version}/go.mod"), || {
            Some(go_mod_sum(&std::fs::read(module_go_mod(cache, path, version)?).ok()?))
        })
    }

    /// `readDiskGoMod`: the same of a file that was read already, and has `sum`.
    pub fn check_read_go_mod(&self, path: &str, version: &str, sum: &str) -> Result<(), Bail> {
        self.check(format!("{path} {version}/go.mod"), || Some(sum.to_string()))
    }

    /// `haveModSumLocked`. `recorded` is the sum in the module cache, `None`
    /// when it has none.
    ///
    /// In a workspace `go.work.sum` settles it when it has the module. Otherwise
    /// no `go.sum` may have another sum, and that none has any is no matter
    /// here: `go list` then asks the checksum database.
    fn check(&self, key: String, recorded: impl Fn() -> Option<String>) -> Result<(), Bail> {
        if self.checked.borrow().contains(&key) {
            return Ok(());
        }
        let known = self.known.get_or_init(|| self.read()).as_ref().map_err(|e| refused(e.clone()))?;
        let of = |sums: &'_ Sums| -> Vec<String> {
            sums.get(&key).into_iter().flatten().filter(|sum| sum.starts_with("h1:")).cloned().collect()
        };
        // The first of them: another sum in front of the right one is fatal too.
        let mut wanted = of(&known.own);
        wanted.truncate(1);
        if wanted.is_empty() {
            if self.of_modules.is_none() {
                return Err(refused(format!("no entry for {key}")));
            }
            wanted = of(&known.modules);
        }
        let recorded = recorded().ok_or_else(|| refused(format!("the module cache has no sum of {key}")))?;
        if wanted.iter().any(|sum| *sum != recorded) {
            return Err(refused(format!("{key} is not what the module cache has")));
        }
        self.checked.borrow_mut().insert(key);
        Ok(())
    }

    /// `initGoSum`.
    fn read(&self) -> Result<Known, String> {
        // One that cannot be read has no sums either.
        let read = |file: &PathBuf| (file.clone(), std::fs::read(file).unwrap_or_default());
        let of_modules: Vec<_> = self.of_modules.par_iter().flatten().map(read).collect();
        Ok(Known { own: parse(&[read(&self.file)])?, modules: parse(&of_modules)? })
    }
}

fn refused(what: String) -> Bail {
    Bail::new(BailReason::GoSum, format!("go.sum: {what}"))
}

/// `goModSum`: `dirhash.Hash1` of a tree with nothing but this `go.mod`.
pub(crate) fn go_mod_sum(data: &[u8]) -> String {
    let hex: String = Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect();
    format!("h1:{}", base64(&Sha256::digest(format!("{hex}  go.mod\n"))))
}

/// `base64.StdEncoding`.
fn base64(data: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for group in data.chunks(3) {
        let bits = (0..3).fold(0u32, |bits, i| bits << 8 | u32::from(*group.get(i).unwrap_or(&0)));
        for i in 0..4 {
            let digit = DIGITS[(bits >> (18 - 6 * i) & 63) as usize] as char;
            out.push(if i <= group.len() { digit } else { '=' });
        }
    }
    out
}

/// `readGoSum`, of several files into one.
fn parse(files: &[(PathBuf, Vec<u8>)]) -> Result<Sums, String> {
    let mut sums = Sums::default();
    // The modules of a workspace mostly have the same lines.
    let mut seen: FxHashSet<&[u8]> = FxHashSet::default();
    for (file, data) in files {
        for (at, line) in data.split(|b| *b == b'\n').enumerate() {
            if files.len() > 1 && !seen.insert(line) {
                continue;
            }
            let line = String::from_utf8_lossy(line);
            let mut words = line.split_whitespace();
            match (words.next(), words.next(), words.next(), words.next()) {
                (None, ..) => {}
                (Some(_), Some(_), Some(EMPTY_GO_MOD_HASH), None) => {}
                (Some(path), Some(version), Some(sum), None) => {
                    sums.entry(format!("{path} {version}")).or_default().push(sum.to_string());
                }
                _ => return Err(format!("{}:{} is malformed", file.display(), at + 1)),
            }
        }
    }
    Ok(sums)
}

#[cfg(test)]
mod tests {
    use super::{base64, go_mod_sum};

    #[test]
    fn sums_are_those_of_go() {
        for (data, want) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("\u{7ff}?", "378/")] {
            assert_eq!(base64(data.as_bytes()), want);
        }
        // github.com/pkg/errors v0.9.1, whose go.mod is this line.
        assert_eq!(go_mod_sum(b"module github.com/pkg/errors\n"), "h1:bwawxfHBFNV+L2hUp1rHADufV3IMtnDRdf1r5NINEl0=");
        assert_eq!(go_mod_sum(b""), super::EMPTY_GO_MOD_HASH);
    }
}
