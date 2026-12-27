//! Persistent format-check cache (PERF_TASKS Task 1 warm path).
//!
//! Stores per-file results of `format(src) == src` (plus first differing lines)
//! under `${GUFF_CACHE}/fmt_check/v3/`, keyed by
//! `sha256(formatter \\0 options_fp \\0 content_sha256)`.
//! When two or more formatters run, the check uses one combined record per
//! source file for the whole set instead ([`FormatCheckCache::get_multi`]), so
//! a warm run opens one entry per file rather than one per formatter.
//!
//! On a warm `GUFF_CACHE`, check mode skips `gofumpt -l` / `gci list` / …
//! entirely when every file hits. Findings stay byte-identical to a cold miss
//! path because values are the lines we already computed via `check_file`.

use std::fs;
use std::io;
use std::path::PathBuf;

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
pub const FMT_CHECK_SCHEMA: &str = "v6";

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

/// Disk-backed format-check cache.
#[derive(Debug, Clone)]
pub struct FormatCheckCache {
    root: PathBuf,
}

impl FormatCheckCache {
    /// `${cache_dir}/fmt_check/v3`. Creates the directory if needed.
    pub fn open(cache_dir: impl Into<PathBuf>) -> io::Result<Self> {
        let root = cache_dir.into().join("fmt_check").join(FMT_CHECK_SCHEMA);
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    /// Look up a prior result. Corrupted / unreadable entries are treated as miss.
    pub fn get(
        &self,
        formatter: &str,
        options_fp: &str,
        content_hash: &str,
    ) -> Option<CachedCheck> {
        let path = self.entry_path(formatter, options_fp, content_hash);
        let bytes = fs::read(&path).ok()?;
        parse_record(&bytes)
    }

    /// Store a result. Failures are ignored (cache is best-effort).
    pub fn put(
        &self,
        formatter: &str,
        options_fp: &str,
        content_hash: &str,
        value: &CachedCheck,
    ) {
        let path = self.entry_path(formatter, options_fp, content_hash);
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(&path, encode_record(value));
    }

    /// Look up the combined record [`put_multi`](Self::put_multi) wrote for
    /// this exact formatter set (names, options and order) and source. One
    /// open per file instead of one per formatter (PERF V9-67). `None` on miss,
    /// on a record for a different number of formatters, or on a torn record.
    pub fn get_multi(
        &self,
        fingerprints: &[(&str, String)],
        content_hash: &str,
    ) -> Option<Vec<CachedCheck>> {
        let path = self.multi_entry_path(fingerprints, content_hash);
        let bytes = fs::read(&path).ok()?;
        parse_multi_record(&bytes, fingerprints.len())
    }

    /// Store one record holding every formatter's result for this source, in
    /// `fingerprints` order. Failures are ignored (cache is best-effort).
    pub fn put_multi(
        &self,
        fingerprints: &[(&str, String)],
        content_hash: &str,
        values: &[CachedCheck],
    ) {
        debug_assert_eq!(fingerprints.len(), values.len());
        let path = self.multi_entry_path(fingerprints, content_hash);
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(&path, encode_multi_record(values));
    }

    fn multi_entry_path(&self, fingerprints: &[(&str, String)], content_hash: &str) -> PathBuf {
        let mut h = Sha256::new();
        // A leading NUL keeps these keys disjoint from the per-formatter ones,
        // whose input starts with a (non-empty) formatter name.
        h.update(b"\0multi\0");
        h.update((fingerprints.len() as u64).to_le_bytes());
        for (name, fp) in fingerprints {
            h.update(name.as_bytes());
            h.update([0]);
            h.update(fp.as_bytes());
            h.update([0]);
        }
        h.update(content_hash.as_bytes());
        let dig = hex_encode(h.finalize());
        self.root.join(&dig[..2]).join(&dig[2..])
    }

    fn entry_path(&self, formatter: &str, options_fp: &str, content_hash: &str) -> PathBuf {
        let mut h = Sha256::new();
        h.update(formatter.as_bytes());
        h.update([0]);
        h.update(options_fp.as_bytes());
        h.update([0]);
        h.update(content_hash.as_bytes());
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
    loaded: std::collections::HashMap<String, Vec<CachedCheck>>,
    used: std::sync::Mutex<Vec<(String, Vec<CachedCheck>)>>,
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
    /// The results stored for a source with this content hash, noting them
    /// as used by this run.
    pub fn get(&self, content_hash: &str) -> Option<Vec<CachedCheck>> {
        let vals = self.loaded.get(content_hash)?.clone();
        self.used
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((content_hash.to_string(), vals.clone()));
        Some(vals)
    }

    /// Note the results this run found elsewhere (a per-file record or the
    /// formatters themselves) for a source the pack lacked.
    pub fn add(&self, content_hash: &str, vals: Vec<CachedCheck>) {
        debug_assert_eq!(vals.len(), self.width);
        self.missed.store(true, std::sync::atomic::Ordering::Relaxed);
        self.used
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((content_hash.to_string(), vals));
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
        let mut entries: std::collections::BTreeMap<String, Vec<CachedCheck>> =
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

/// `PACK <n>`, then one line per source: its content hash and, tab-separated,
/// each formatter's result (`OK`, or `LINES` and the line numbers), then
/// `END`.
fn encode_pack(entries: &std::collections::BTreeMap<String, Vec<CachedCheck>>, width: usize) -> Vec<u8> {
    let mut out = format!("PACK {width}\n").into_bytes();
    for (hash, vals) in entries {
        out.extend_from_slice(hash.as_bytes());
        for v in vals {
            out.push(b'\t');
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
        out.push(b'\n');
    }
    out.extend_from_slice(b"END\n");
    out
}

fn parse_pack(
    bytes: &[u8],
    want: usize,
) -> Option<std::collections::HashMap<String, Vec<CachedCheck>>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let body = text.strip_suffix("END\n")?;
    let mut lines = body.split_terminator('\n');
    let n: usize = lines.next()?.strip_prefix("PACK ")?.parse().ok()?;
    if n != want {
        return None;
    }
    let mut out = std::collections::HashMap::new();
    for line in lines {
        let mut fields = line.split('\t');
        let hash = fields.next()?;
        let mut vals = Vec::with_capacity(n);
        for field in fields {
            if field == "OK" {
                vals.push(CachedCheck::Clean);
            } else if let Some(rest) = field.strip_prefix("LINES") {
                let mut v = Vec::new();
                for tok in rest.split(' ').filter(|t| !t.is_empty()) {
                    v.push(tok.parse().ok()?);
                }
                vals.push(CachedCheck::Lines(v));
            } else {
                return None;
            }
        }
        if vals.len() != n {
            return None;
        }
        out.insert(hash.to_string(), vals);
    }
    Some(out)
}

/// SHA-256 hex of raw file bytes (cache content key).
pub fn content_hash(src: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(src);
    hex_encode(h.finalize())
}

fn encode_record(v: &CachedCheck) -> Vec<u8> {
    match v {
        CachedCheck::Clean => b"OK\n".to_vec(),
        CachedCheck::Lines(lines) => {
            let mut out = Vec::from(&b"LINES\n"[..]);
            for line in lines {
                out.extend_from_slice(line.to_string().as_bytes());
                out.push(b'\n');
            }
            out
        }
    }
}

fn parse_record(bytes: &[u8]) -> Option<CachedCheck> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.lines();
    match lines.next()? {
        "OK" => Some(CachedCheck::Clean),
        "LINES" => {
            let mut v = Vec::new();
            for l in lines {
                if l.is_empty() {
                    continue;
                }
                v.push(l.parse().ok()?);
            }
            Some(CachedCheck::Lines(v))
        }
        _ => None,
    }
}

/// `MULTI <n>`, then one line per formatter (`OK`, or `LINES` followed by the
/// space-separated line numbers), then `END`. The trailer makes a record cut
/// short by a concurrent writer read as a miss instead of as fewer findings.
fn encode_multi_record(values: &[CachedCheck]) -> Vec<u8> {
    let mut out = format!("MULTI {}\n", values.len()).into_bytes();
    for v in values {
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
        out.push(b'\n');
    }
    out.extend_from_slice(b"END\n");
    out
}

fn parse_multi_record(bytes: &[u8], want: usize) -> Option<Vec<CachedCheck>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.split('\n');
    let n: usize = lines.next()?.strip_prefix("MULTI ")?.parse().ok()?;
    if n != want {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let line = lines.next()?;
        if line == "OK" {
            out.push(CachedCheck::Clean);
        } else if let Some(rest) = line.strip_prefix("LINES") {
            let mut v = Vec::new();
            for tok in rest.split(' ').filter(|t| !t.is_empty()) {
                v.push(tok.parse().ok()?);
            }
            out.push(CachedCheck::Lines(v));
        } else {
            return None;
        }
    }
    if lines.next()? != "END" || lines.next()? != "" || lines.next().is_some() {
        return None;
    }
    Some(out)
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

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn roundtrip_clean_and_lines() {
        let tmp = tempdir().unwrap();
        let cache = FormatCheckCache::open(tmp.path()).unwrap();
        let ch = content_hash(b"package p\n");
        cache.put("gofumpt", "fp1", &ch, &CachedCheck::Clean);
        assert_eq!(
            cache.get("gofumpt", "fp1", &ch),
            Some(CachedCheck::Clean)
        );
        cache.put(
            "gofumpt",
            "fp1",
            &ch,
            &CachedCheck::Lines(vec![3, 7]),
        );
        assert_eq!(
            cache.get("gofumpt", "fp1", &ch),
            Some(CachedCheck::Lines(vec![3, 7]))
        );
        // Different options → miss
        assert!(cache.get("gofumpt", "fp2", &ch).is_none());
    }

    fn fps(parts: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
        parts.iter().map(|(n, f)| (*n, f.to_string())).collect()
    }

    #[test]
    fn multi_roundtrip_and_key_isolation() {
        let tmp = tempdir().unwrap();
        let cache = FormatCheckCache::open(tmp.path()).unwrap();
        let ch = content_hash(b"package p\n");
        let set = fps(&[("gci", "a"), ("gofumpt", "b"), ("goimports", "c")]);
        assert!(cache.get_multi(&set, &ch).is_none());
        let vals = vec![
            CachedCheck::Clean,
            CachedCheck::Lines(vec![3, 7]),
            CachedCheck::Lines(vec![]),
        ];
        cache.put_multi(&set, &ch, &vals);
        assert_eq!(cache.get_multi(&set, &ch), Some(vals.clone()));

        // Any change to the set, its options, its order or the source → miss.
        let other_src = content_hash(b"package q\n");
        assert!(cache.get_multi(&set, &other_src).is_none());
        let opts = fps(&[("gci", "a"), ("gofumpt", "B"), ("goimports", "c")]);
        assert!(cache.get_multi(&opts, &ch).is_none());
        let order = fps(&[("gofumpt", "b"), ("gci", "a"), ("goimports", "c")]);
        assert!(cache.get_multi(&order, &ch).is_none());
        let fewer = fps(&[("gci", "a"), ("gofumpt", "b")]);
        assert!(cache.get_multi(&fewer, &ch).is_none());

        // The combined record does not answer per-formatter lookups, and the
        // per-formatter records do not answer a one-formatter multi lookup.
        assert!(cache.get("gci", "a", &ch).is_none());
        cache.put("gci", "a", &ch, &CachedCheck::Lines(vec![9]));
        let one = fps(&[("gci", "a")]);
        assert!(cache.get_multi(&one, &ch).is_none());
        cache.put_multi(&one, &ch, &[CachedCheck::Clean]);
        assert_eq!(cache.get_multi(&one, &ch), Some(vec![CachedCheck::Clean]));
        assert_eq!(cache.get("gci", "a", &ch), Some(CachedCheck::Lines(vec![9])));
    }

    #[test]
    fn pack_roundtrip_rewrite_and_prune() {
        let tmp = tempdir().unwrap();
        let cache = FormatCheckCache::open(tmp.path()).unwrap();
        let set = fps(&[("gci", "a"), ("gofumpt", "b")]);
        let h = |i: usize| content_hash(format!("package p{i}\n").as_bytes());
        let vals = |i: usize| vec![CachedCheck::Clean, CachedCheck::Lines(vec![i as i64, 9])];

        // Empty at first; what a run adds is there for the next one.
        let pack = cache.pack(&set);
        assert!(pack.get(&h(1)).is_none());
        pack.add(&h(1), vals(1));
        pack.add(&h(2), vec![CachedCheck::Lines(vec![]), CachedCheck::Clean]);
        pack.finish();
        let pack = cache.pack(&set);
        assert_eq!(pack.get(&h(1)), Some(vals(1)));
        assert_eq!(pack.get(&h(2)), Some(vec![CachedCheck::Lines(vec![]), CachedCheck::Clean]));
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
        let vals = vec![CachedCheck::Lines(vec![1, 22, 333]), CachedCheck::Clean];
        let rec = encode_multi_record(&vals);
        assert_eq!(rec, b"MULTI 2\nLINES 1 22 333\nOK\nEND\n".to_vec());
        assert_eq!(parse_multi_record(&rec, 2), Some(vals));
        // Every strict prefix is a miss, never a shorter answer.
        for cut in 0..rec.len() {
            assert_eq!(parse_multi_record(&rec[..cut], 2), None, "cut at {cut}");
        }
        assert_eq!(parse_multi_record(&rec, 3), None);
        assert_eq!(parse_multi_record(b"OK\n", 1), None);
        assert_eq!(parse_multi_record(b"MULTI 1\nLINES x\nEND\n", 1), None);
        assert_eq!(parse_multi_record(b"MULTI 1\nOK\nEND\nOK\n", 1), None);
        assert_eq!(
            parse_multi_record(b"MULTI 1\nLINES\nEND\n", 1),
            Some(vec![CachedCheck::Lines(vec![])])
        );
    }
}
