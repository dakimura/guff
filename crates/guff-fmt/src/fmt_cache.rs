//! Persistent format-check cache (PERF_TASKS Task 1 warm path).
//!
//! Stores, per source file and for the whole set of formatters of a run, the
//! results of `format(src) == src` (plus the first differing lines) under
//! `${GUFF_CACHE}/fmt_check/<schema>/`, keyed by the formatters' names, their
//! options and the sha256 of the source.
//!
//! goimports also reads other files. Where it did, the record under that key
//! only says so ([`FormatRecord::More`]), and the answer is under a key that
//! covers those files as well (`crate::context`).
//!
//! On a warm `GUFF_CACHE`, check mode skips `gofumpt -l` / `gci list` / …
//! entirely when every file hits. Findings stay byte-identical to a cold miss
//! path because values are the lines we already computed via `check_file`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Schema directory name — bump when the on-disk record format changes, or
/// when the lines a record holds would be computed differently: the key is the
/// formatter, its options and the source, not the binary that wrote it.
///
/// v2: lines come from the anchored diff (`crate::godiff`), not Myers.
/// v3: gci formats the files whose imports it leaves alone.
/// v4: goimports, gci and gofumpt format as many times as upstream does.
/// v5: goimports moves import comments as upstream does.
/// v6: goimports answers more files when there is no binary to ask.
/// v7: answers made from more than the source are keyed by the rest, too.
/// v8: goimports knows the names of the packages that go.mod requires.
/// v9: swaggo is native, and reports the lines upstream does.
/// v10: golines is native.
/// v11: goimports knows when no package has the name that is missing.
/// v12: goimports asks the other files in the order of their names.
/// v13: goimports knows the modules of a workspace.
/// v14: goimports leaves out the files whose build constraint went unread.
/// v15: goimports goes by the module of the working directory in others, too.
pub const FMT_CHECK_SCHEMA: &str = "v15";

fn hex_encode(bytes: impl AsRef<[u8]>) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = bytes.as_ref();
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0xf) as usize] as char);
    }
    s
}

/// One file's cached check result for a single formatter + options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CachedCheck {
    /// `format(src) == src` — no finding.
    Clean,
    /// 1-based lines of the first differing hunk(s), same as [`crate::runner::first_changed_lines`].
    Lines(Vec<i64>),
}

/// What the cache knows about a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatRecord {
    /// One result per formatter of the set.
    Done(Vec<CachedCheck>),
    /// What the key covers does not decide the answer.
    More,
}

/// Disk-backed format-check cache.
#[derive(Debug, Clone)]
pub struct FormatCheckCache {
    root: PathBuf,
}

impl FormatCheckCache {
    /// `${cache_dir}/fmt_check/<schema>`. Creates the directory if needed.
    pub fn open(cache_dir: impl Into<PathBuf>) -> io::Result<Self> {
        let root = cache_dir.into().join("fmt_check").join(FMT_CHECK_SCHEMA);
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    /// Look up the record [`put`](Self::put) wrote for this exact formatter set
    /// (names, options and order) and key. One open per file however many
    /// formatters there are (PERF V9-67). `None` on a miss, on a record for a
    /// different number of formatters, or on a torn one.
    pub fn get(&self, fingerprints: &[(&str, String)], key: &str) -> Option<FormatRecord> {
        let bytes = fs::read(self.entry_path(fingerprints, key)).ok()?;
        parse_record(&bytes, fingerprints.len())
    }

    /// Store a record. Failures are ignored (cache is best-effort).
    pub fn put(&self, fingerprints: &[(&str, String)], key: &str, record: &FormatRecord) {
        let path = self.entry_path(fingerprints, key);
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(&path, encode_record(record, fingerprints.len()));
    }

    fn entry_path(&self, fingerprints: &[(&str, String)], key: &str) -> PathBuf {
        let mut h = Sha256::new();
        h.update(b"\0multi\0");
        h.update((fingerprints.len() as u64).to_le_bytes());
        for (name, fp) in fingerprints {
            h.update(name.as_bytes());
            h.update([0]);
            h.update(fp.as_bytes());
            h.update([0]);
        }
        h.update(key.as_bytes());
        let dig = hex_encode(h.finalize());
        // Two-level fanout to keep directories shallow.
        self.root.join(&dig[..2]).join(&dig[2..])
    }
}

/// Every file's result for one formatter set and one working directory, in a
/// single file (PERF V9-86).
///
/// A warm run with a combined record per source file opens one cache file per
/// source file, and `open` is what the warm run is made of on macOS: on
/// cluster-api, doing the 904 lookups twice cost +9% wall. The pack answers
/// all of them with one read. It is an index over the per-file records, not a
/// replacement: a source the pack lacks is looked up (or checked) as before,
/// and [`finish`](Self::finish) then rewrites the pack with what this run used.
#[derive(Debug)]
pub struct FormatCheckPack {
    path: PathBuf,
    width: usize,
    loaded: std::collections::HashMap<String, FormatRecord>,
    used: std::sync::Mutex<Vec<(String, FormatRecord)>>,
    missed: std::sync::atomic::AtomicBool,
}

impl FormatCheckCache {
    /// The pack for this formatter set (names, options and order) and the
    /// current working directory, read once. A missing, torn or unreadable
    /// pack is empty.
    pub fn pack(&self, fingerprints: &[(&str, String)]) -> FormatCheckPack {
        let mut h = Sha256::new();
        h.update(b"\0pack\0");
        h.update((fingerprints.len() as u64).to_le_bytes());
        for (name, fp) in fingerprints {
            h.update(name.as_bytes());
            h.update([0]);
            h.update(fp.as_bytes());
            h.update([0]);
        }
        // Keyed by the directory the run starts in, so repos sharing one
        // `GUFF_CACHE` and one formatter config do not prune each other's
        // entries on every rewrite.
        if let Ok(cwd) = std::env::current_dir() {
            h.update(cwd.as_os_str().as_encoded_bytes());
        }
        let path = self.root.join("pack").join(hex_encode(h.finalize()));
        let loaded = fs::read(&path)
            .ok()
            .and_then(|b| parse_pack(&b, fingerprints.len()))
            .unwrap_or_default();
        FormatCheckPack {
            path,
            width: fingerprints.len(),
            loaded,
            used: Default::default(),
            missed: Default::default(),
        }
    }
}

impl FormatCheckPack {
    /// The record stored under this key, noting it as used by this run.
    pub fn get(&self, key: &str) -> Option<FormatRecord> {
        let record = self.loaded.get(key)?.clone();
        self.used
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((key.to_string(), record.clone()));
        Some(record)
    }

    /// Note a record this run found elsewhere (on its own or from the
    /// formatters themselves) for a key the pack lacked.
    pub fn add(&self, key: &str, record: FormatRecord) {
        self.missed.store(true, std::sync::atomic::Ordering::Relaxed);
        self.used
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((key.to_string(), record));
    }

    /// Rewrite the pack when this run needed a source it lacked. Entries
    /// this run did not use are kept while they are not the bulk of the pack
    /// (another run in the same directory may lint a different subset), and
    /// dropped otherwise. Best-effort, like every write of this cache; the
    /// rename keeps a concurrent reader from seeing half a pack.
    pub fn finish(self) {
        if !self.missed.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let used = self.used.into_inner().unwrap_or_else(|e| e.into_inner());
        let mut entries: std::collections::BTreeMap<String, FormatRecord> =
            used.into_iter().collect();
        let keep_old = self.loaded.len() <= 2 * entries.len() + 64;
        if keep_old {
            for (k, v) in self.loaded {
                entries.entry(k).or_insert(v);
            }
        }
        let Some(dir) = self.path.parent() else {
            return;
        };
        let _ = fs::create_dir_all(dir);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let tmp = self
            .path
            .with_extension(format!("tmp.{}.{nanos}", std::process::id()));
        // A failed write (a full disk) or rename leaves no temp file behind:
        // nothing else cleans up this directory.
        if fs::write(&tmp, encode_pack(&entries, self.width)).is_err()
            || fs::rename(&tmp, &self.path).is_err()
        {
            let _ = fs::remove_file(&tmp);
        }
    }
}

/// `PACK <n>`, then one line per record: its key and, tab-separated, each
/// formatter's result (`OK`, or `LINES` and the line numbers) or one `MORE`,
/// then `END`.
fn encode_pack(entries: &std::collections::BTreeMap<String, FormatRecord>, width: usize) -> Vec<u8> {
    let mut out = format!("PACK {width}\n").into_bytes();
    for (key, record) in entries {
        out.extend_from_slice(key.as_bytes());
        match record {
            FormatRecord::Done(vals) => {
                debug_assert_eq!(vals.len(), width);
                for v in vals {
                    out.push(b'\t');
                    encode_check(v, &mut out);
                }
            }
            FormatRecord::More => out.extend_from_slice(b"\tMORE"),
        }
        out.push(b'\n');
    }
    out.extend_from_slice(b"END\n");
    out
}

fn parse_pack(
    bytes: &[u8],
    want: usize,
) -> Option<std::collections::HashMap<String, FormatRecord>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let body = text.strip_suffix("END\n")?;
    let mut lines = body.split_terminator('\n');
    let n: usize = lines.next()?.strip_prefix("PACK ")?.parse().ok()?;
    if n != want {
        return None;
    }
    let mut out = std::collections::HashMap::new();
    for line in lines {
        let (key, results) = line.split_once('\t')?;
        let record = if results == "MORE" {
            FormatRecord::More
        } else {
            let vals = results.split('\t').map(parse_check).collect::<Option<Vec<_>>>()?;
            if vals.len() != n {
                return None;
            }
            FormatRecord::Done(vals)
        };
        out.insert(key.to_string(), record);
    }
    Some(out)
}

/// SHA-256 hex of raw file bytes (cache content key).
pub fn content_hash(src: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(src);
    hex_encode(h.finalize())
}

/// `OK`, or `LINES` and the space-separated line numbers.
fn encode_check(v: &CachedCheck, out: &mut Vec<u8>) {
    match v {
        CachedCheck::Clean => out.extend_from_slice(b"OK"),
        CachedCheck::Lines(lines) => {
            out.extend_from_slice(b"LINES");
            for line in lines {
                out.push(b' ');
                out.extend_from_slice(line.to_string().as_bytes());
            }
        }
    }
}

fn parse_check(text: &str) -> Option<CachedCheck> {
    if text == "OK" {
        return Some(CachedCheck::Clean);
    }
    let numbers = text.strip_prefix("LINES")?;
    let lines: Result<Vec<i64>, _> =
        numbers.split(' ').filter(|t| !t.is_empty()).map(str::parse).collect();
    Some(CachedCheck::Lines(lines.ok()?))
}

/// `MULTI <n>`, then one line per formatter ([`encode_check`]) or one `MORE`,
/// then `END`. The trailer makes a record cut short by a concurrent writer
/// read as a miss instead of as fewer findings.
fn encode_record(record: &FormatRecord, width: usize) -> Vec<u8> {
    let mut out = format!("MULTI {width}\n").into_bytes();
    match record {
        FormatRecord::Done(vals) => {
            debug_assert_eq!(vals.len(), width);
            for v in vals {
                encode_check(v, &mut out);
                out.push(b'\n');
            }
        }
        FormatRecord::More => out.extend_from_slice(b"MORE\n"),
    }
    out.extend_from_slice(b"END\n");
    out
}

fn parse_record(bytes: &[u8], want: usize) -> Option<FormatRecord> {
    let text = std::str::from_utf8(bytes).ok()?;
    let (head, body) = text.strip_suffix("END\n")?.split_once('\n')?;
    let n: usize = head.strip_prefix("MULTI ")?.parse().ok()?;
    if n != want {
        return None;
    }
    if body == "MORE\n" {
        return Some(FormatRecord::More);
    }
    let vals = body.split_terminator('\n').map(parse_check).collect::<Option<Vec<_>>>()?;
    (vals.len() == n).then_some(FormatRecord::Done(vals))
}

/// Resolve `${GUFF_CACHE}` (same precedence as issue/seed caches). `off` / empty → None.
pub fn format_cache_dir_from_env() -> Option<PathBuf> {
    for key in ["GUFF_CACHE", "GOLANGCI_LINT_CACHE"] {
        if let Ok(v) = std::env::var(key) {
            let t = v.trim();
            if t.is_empty() {
                continue;
            }
            if t.eq_ignore_ascii_case("off") {
                return None;
            }
            return Some(PathBuf::from(t));
        }
    }
    None
}

/// Stable fingerprint of formatter settings (must change when behavior changes).
pub fn fingerprint_parts(parts: &[(&str, &str)]) -> String {
    let mut h = Sha256::new();
    for (k, v) in parts {
        h.update(k.as_bytes());
        h.update([0]);
        h.update(v.as_bytes());
        h.update([0]);
    }
    hex_encode(h.finalize())
}

/// Identifies the external tool `name` (looked up in `PATH` as spawning it
/// does, which passes over what is not executable) for a cache key: its answers change when it is installed, replaced or
/// removed.
pub(crate) fn tool_id(name: &str) -> String {
    let found = if Path::new(name).components().count() > 1 {
        fs::metadata(name).ok().filter(is_executable)
    } else {
        let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        std::env::var_os("PATH").and_then(|path| {
            std::env::split_paths(&path)
                .filter_map(|dir| fs::metadata(dir.join(&file)).ok())
                .find(is_executable)
        })
    };
    let Some(meta) = found else {
        return "none".into();
    };
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    format!("{} {modified}", meta.len())
}

#[cfg(unix)]
fn is_executable(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.is_file() && meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(meta: &fs::Metadata) -> bool {
    meta.is_file()
}

/// The part of a formatter's fingerprint that says what formats: the native
/// port, or the tool that `GUFF_NATIVE_FMT=0` asks for.
pub(crate) fn native_or_tool(native: bool, tool: &str) -> String {
    if native {
        "1".into()
    } else {
        tool_id(tool)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn fps(parts: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
        parts.iter().map(|(n, f)| (*n, f.to_string())).collect()
    }

    #[test]
    fn multi_roundtrip_and_key_isolation() {
        let tmp = tempdir().unwrap();
        let cache = FormatCheckCache::open(tmp.path()).unwrap();
        let ch = content_hash(b"package p\n");
        let set = fps(&[("gci", "a"), ("gofumpt", "b"), ("goimports", "c")]);
        assert!(cache.get(&set, &ch).is_none());
        let vals = vec![
            CachedCheck::Clean,
            CachedCheck::Lines(vec![3, 7]),
            CachedCheck::Lines(vec![]),
        ];
        cache.put(&set, &ch, &FormatRecord::Done(vals.clone()));
        assert_eq!(cache.get(&set, &ch), Some(FormatRecord::Done(vals)));

        // Any change to the set, its options, its order or the source → miss.
        let other_src = content_hash(b"package q\n");
        assert!(cache.get(&set, &other_src).is_none());
        let opts = fps(&[("gci", "a"), ("gofumpt", "B"), ("goimports", "c")]);
        assert!(cache.get(&opts, &ch).is_none());
        let order = fps(&[("gofumpt", "b"), ("gci", "a"), ("goimports", "c")]);
        assert!(cache.get(&order, &ch).is_none());
        let fewer = fps(&[("gci", "a"), ("gofumpt", "b")]);
        assert!(cache.get(&fewer, &ch).is_none());

        // That the answer is elsewhere is a record like any other.
        cache.put(&set, &ch, &FormatRecord::More);
        assert_eq!(cache.get(&set, &ch), Some(FormatRecord::More));
    }

    #[test]
    fn pack_roundtrip_rewrite_and_prune() {
        let tmp = tempdir().unwrap();
        let cache = FormatCheckCache::open(tmp.path()).unwrap();
        let set = fps(&[("gci", "a"), ("gofumpt", "b")]);
        let h = |i: usize| content_hash(format!("package p{i}\n").as_bytes());
        let vals =
            |i: usize| FormatRecord::Done(vec![CachedCheck::Clean, CachedCheck::Lines(vec![i as i64, 9])]);
        let second = || FormatRecord::Done(vec![CachedCheck::Lines(vec![]), CachedCheck::Clean]);

        // Empty at first; what a run adds is there for the next one.
        let pack = cache.pack(&set);
        assert!(pack.get(&h(1)).is_none());
        pack.add(&h(1), vals(1));
        pack.add(&h(2), second());
        pack.add(&h(5), FormatRecord::More);
        pack.finish();
        let pack = cache.pack(&set);
        assert_eq!(pack.get(&h(1)), Some(vals(1)));
        assert_eq!(pack.get(&h(2)), Some(second()));
        assert_eq!(pack.get(&h(5)), Some(FormatRecord::More));
        let path = pack.path.clone();
        let written = fs::read(&path).unwrap();
        // A run that only hit does not rewrite it.
        pack.finish();
        assert_eq!(fs::read(&path).unwrap(), written);

        // Another formatter set (or order, or options) has its own pack.
        let other = fps(&[("gofumpt", "b"), ("gci", "a")]);
        assert!(cache.pack(&other).get(&h(1)).is_none());
        let fewer = fps(&[("gci", "a")]);
        assert!(cache.pack(&fewer).get(&h(1)).is_none());

        // An unused entry survives a rewrite while the pack is small ...
        let pack = cache.pack(&set);
        assert!(pack.get(&h(3)).is_none());
        pack.add(&h(3), vals(3));
        pack.finish();
        let pack = cache.pack(&set);
        assert_eq!(pack.get(&h(1)), Some(vals(1)));
        assert_eq!(pack.get(&h(3)), Some(vals(3)));

        // ... and is dropped once unused entries are the bulk of it.
        let pack = cache.pack(&set);
        for i in 10..200 {
            pack.add(&h(i), vals(i));
        }
        pack.finish();
        let pack = cache.pack(&set);
        assert!(pack.get(&h(4)).is_none());
        pack.add(&h(4), vals(4));
        pack.finish();
        let pack = cache.pack(&set);
        assert_eq!(pack.get(&h(4)), Some(vals(4)));
        assert!(pack.get(&h(1)).is_none());
        assert!(pack.get(&h(10)).is_none());

        // A torn or foreign pack reads as empty.
        let mut torn = fs::read(&path).unwrap();
        torn.truncate(torn.len() - 2);
        fs::write(&path, &torn).unwrap();
        assert!(cache.pack(&set).get(&h(4)).is_none());
        fs::write(&path, b"PACK 3\nEND\n").unwrap();
        assert!(cache.pack(&set).loaded.is_empty());
        fs::write(&path, format!("PACK 2\n{}\tOK\nEND\n", h(4))).unwrap();
        assert!(cache.pack(&set).loaded.is_empty());
    }

    #[test]
    fn multi_record_rejects_torn_and_foreign_bytes() {
        let done = |vals: &[CachedCheck]| Some(FormatRecord::Done(vals.to_vec()));
        let vals = [CachedCheck::Lines(vec![1, 22, 333]), CachedCheck::Clean];
        let rec = encode_record(&FormatRecord::Done(vals.to_vec()), 2);
        assert_eq!(rec, b"MULTI 2\nLINES 1 22 333\nOK\nEND\n".to_vec());
        assert_eq!(parse_record(&rec, 2), done(&vals));
        let more = encode_record(&FormatRecord::More, 2);
        assert_eq!(more, b"MULTI 2\nMORE\nEND\n".to_vec());
        assert_eq!(parse_record(&more, 2), Some(FormatRecord::More));
        // Every strict prefix is a miss, never a shorter answer.
        for rec in [&rec, &more] {
            for cut in 0..rec.len() {
                assert_eq!(parse_record(&rec[..cut], 2), None, "cut at {cut}");
            }
            assert_eq!(parse_record(rec, 3), None);
        }
        assert_eq!(parse_record(b"OK\n", 1), None);
        assert_eq!(parse_record(b"MULTI 1\nLINES x\nEND\n", 1), None);
        assert_eq!(parse_record(b"MULTI 1\nOK\nEND\nOK\n", 1), None);
        assert_eq!(parse_record(b"MULTI 1\nOK\nEND\nEND\n", 1), None);
        assert_eq!(parse_record(b"MULTI 1\nLINES\nEND\n", 1), done(&[CachedCheck::Lines(vec![])]));
    }

    #[test]
    fn a_tool_is_told_from_its_replacement_and_its_absence() {
        let tmp = tempdir().unwrap();
        let tool = tmp.path().join("tool");
        let name = tool.to_str().unwrap();
        assert_eq!(tool_id(name), "none");
        fs::write(&tool, "one").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(tool_id(name), "none");
            fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let one = tool_id(name);
        assert_ne!(one, "none");
        assert_eq!(tool_id(name), one);
        fs::write(&tool, "other").unwrap();
        assert_ne!(tool_id(name), one);
        assert_eq!(tool_id("guff-no-such-tool"), "none");
    }
}
