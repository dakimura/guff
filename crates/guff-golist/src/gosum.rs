//! Whether `go.sum` lets the module cache be used: `modfetch`'s `HaveSum` and
//! `checkMod`, under `mustHaveSums`.
//!
//! With `-mod=readonly`, which is the default without a `vendor/`, `cmd/go`
//! takes no module whose checksum it has not been told. Nothing is phrased
//! here: a sum that is missing, or another one than the module cache recorded,
//! is `go list`'s to report.

use std::cell::{OnceCell, RefCell};
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};
use sha2::{Digest, Sha256};

use crate::bail::{Bail, BailReason};
use crate::modcache::{module_go_mod, module_zip_hash};

/// `emptyGoModHash`: written by an old bug, and read as if it were not there.
const EMPTY_GO_MOD_HASH: &str = "h1:G7mAYYxgmS0lVkHyy2hEOLQCFB0DlQFTMLWggykrydY=";

/// `module version`, with `/go.mod` behind it for that file alone, to its sums.
type Sums = FxHashMap<String, Vec<String>>;

/// The `go.sum` next to the `go.mod` of a single module.
pub(crate) struct GoSum {
    file: PathBuf,
    /// Read for the first module that needs it: a file `cmd/go` would refuse is
    /// no matter to a module that has no use for it. `Err` holds the number of
    /// the line it would refuse.
    sums: OnceCell<Result<Sums, usize>>,
    /// The keys that were found in order.
    checked: RefCell<FxHashSet<String>>,
}

impl GoSum {
    pub fn next_to_go_mod(root: &Path) -> Self {
        Self { file: root.join("go.sum"), sums: OnceCell::new(), checked: RefCell::default() }
    }

    /// `fetch`: whether packages may be looked for in `path`@`version`, which is
    /// what the module is replaced by, if it is.
    pub fn check_module(&self, cache: &Path, path: &str, version: &str) -> Result<(), Bail> {
        self.check(format!("{path} {version}"), || {
            let sum = std::fs::read_to_string(module_zip_hash(cache, path, version)?).ok()?;
            Some(sum.trim().to_string())
        })
    }

    /// `goModSummary`: whether `path`@`version` may be asked for its go version,
    /// as it is once a package of it is used.
    pub fn check_go_mod(&self, cache: &Path, path: &str, version: &str) -> Result<(), Bail> {
        self.check(format!("{path} {version}/go.mod"), || {
            Some(go_mod_sum(&std::fs::read(module_go_mod(cache, path, version)?).ok()?))
        })
    }

    /// `recorded`: the sum in the module cache, `None` when it has none.
    fn check(&self, key: String, recorded: impl Fn() -> Option<String>) -> Result<(), Bail> {
        if self.checked.borrow().contains(&key) {
            return Ok(());
        }
        // One that cannot be read has no sums either.
        let sums = self.sums.get_or_init(|| parse(&std::fs::read(&self.file).unwrap_or_default()));
        let sums = sums.as_ref().map_err(|line| refused(format!("{}:{line} is malformed", self.file.display())))?;
        // The first of them: another sum in front of the right one is fatal too.
        let known = sums.get(&key).and_then(|sums| sums.iter().find(|sum| sum.starts_with("h1:")));
        let known = known.ok_or_else(|| refused(format!("no entry for {key}")))?;
        if recorded().as_ref() != Some(known) {
            return Err(refused(format!("{key} is not what the module cache has")));
        }
        self.checked.borrow_mut().insert(key);
        Ok(())
    }
}

fn refused(what: String) -> Bail {
    Bail::new(BailReason::GoSum, format!("go.sum: {what}"))
}

/// `goModSum`: `dirhash.Hash1` of a tree with nothing but this `go.mod`.
fn go_mod_sum(data: &[u8]) -> String {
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

/// `readGoSum`.
fn parse(data: &[u8]) -> Result<Sums, usize> {
    let mut sums = Sums::default();
    for (at, line) in String::from_utf8_lossy(data).lines().enumerate() {
        let mut words = line.split_whitespace();
        match (words.next(), words.next(), words.next(), words.next()) {
            (None, ..) => {}
            (Some(_), Some(_), Some(EMPTY_GO_MOD_HASH), None) => {}
            (Some(path), Some(version), Some(sum), None) => {
                sums.entry(format!("{path} {version}")).or_default().push(sum.to_string());
            }
            _ => return Err(at + 1),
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
