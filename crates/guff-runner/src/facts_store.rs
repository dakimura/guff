//! The persisted facts of a working directory, one file per run (PERF V9-119).
//!
//! golangci stores the facts of every (package, analyzer) in an entry of its
//! own, the facts it inherited included. Written that way a cold run on
//! cert-manager made 1,998 files and 91 MB, 98% of it facts some dependency's
//! entry held already, and creating and renaming the files was 5% of its CPU.
//!
//! Here a run that produced facts writes one *segment*: every distinct fact
//! once, and per entry the numbers of the facts it holds. A run that needs
//! facts reads the directory's segments, newest first, on its first lookup.
//! The segment is written when the analysis is over. A run cut short before
//! that has stored no issues either, so the next one analyzes the same roots
//! again, and a root does not read its own facts from here.
//! Segments are immutable; once [`MAX_SEGMENTS`] have piled up the next one is
//! written with their contents merged in, keeping the newest entry of each
//! (package, analyzer), so the directory is bounded by the module's size
//! rather than by how often it was linted.

use crate::hash::HashMap;
use std::collections::hash_map::Entry;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use guff_analysis::WireFact;

/// How many segments a directory holds before a run merges them.
const MAX_SEGMENTS: usize = 8;

const MAGIC: &[u8] = b"GUFFACTS 1\n";
const EXT: &str = "seg";
const TMP_EXT: &str = "tmp";

type Facts = Arc<Vec<Arc<WireFact>>>;

/// The facts of one analyzer on one package, waiting for [`FactsStore::flush`].
struct Pending {
    pkg_id: String,
    analyzer: String,
    facts: Facts,
}

pub(crate) struct FactsStore {
    /// Read on the first lookup; dropped by every flush, so that the next
    /// `--watch` pass sees the segment it wrote and an idle one holds nothing.
    loaded: Mutex<Option<Arc<Loaded>>>,
    /// By entry key ([`entry_key`]).
    pending: Mutex<HashMap<String, Pending>>,
}

/// A directory's segments, newest first.
#[derive(Default)]
struct Loaded {
    segments: Vec<Segment>,
    /// Files that are not segments this build can read.
    damaged: Vec<PathBuf>,
}

/// One file, parsed as far as finding its parts goes: a fact is decoded when an
/// entry that holds it is asked for, once.
struct Segment {
    path: PathBuf,
    bytes: Vec<u8>,
    /// Per fact, its JSON in `bytes`.
    facts: Vec<(usize, usize)>,
    decoded: Vec<OnceLock<Option<Arc<WireFact>>>>,
    entries: HashMap<String, SegmentEntry>,
}

struct SegmentEntry {
    pkg_id: String,
    analyzer: String,
    /// Range in `bytes` of the entry's fact numbers, 4 bytes each.
    numbers: (usize, usize),
}

fn entry_key(action_id: &str, analyzer: &str) -> String {
    format!("{action_id}-{analyzer}")
}

impl FactsStore {
    pub(crate) fn new() -> Self {
        Self {
            loaded: Mutex::new(None),
            pending: Mutex::new(HashMap::default()),
        }
    }

    pub(crate) fn put(&self, action_id: &str, pkg_id: &str, analyzer: &str, facts: Facts) {
        let entry = Pending {
            pkg_id: pkg_id.to_string(),
            analyzer: analyzer.to_string(),
            facts,
        };
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(entry_key(action_id, analyzer), entry);
    }

    /// The facts stored under this key, or `None` when there is no entry or one
    /// of its facts cannot be read back.
    pub(crate) fn get(&self, dir: &Path, action_id: &str, analyzer: &str) -> Option<Facts> {
        let key = entry_key(action_id, analyzer);
        if let Some(p) = self
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
        {
            return Some(Arc::clone(&p.facts));
        }
        let loaded = Arc::clone(
            self.loaded
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get_or_insert_with(|| Arc::new(Loaded::read(dir))),
        );
        loaded
            .segments
            .iter()
            .find_map(|seg| seg.entries.get(&key).map(|e| (seg, e)))
            .and_then(|(seg, entry)| seg.numbers(entry).map(|n| seg.fact(n)).collect::<Option<_>>())
            .map(Arc::new)
    }

    /// Write what [`Self::put`] collected as a new segment of `dir`.
    pub(crate) fn flush(&self, dir: &Path) -> io::Result<()> {
        let pending =
            std::mem::take(&mut *self.pending.lock().unwrap_or_else(PoisonError::into_inner));
        let loaded = self
            .loaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if pending.is_empty() {
            return Ok(());
        }
        fs::create_dir_all(dir)?;

        let mut out = SegmentWriter::default();
        // Sorted, so that equal runs write equal files.
        let mut keys: Vec<&String> = pending.keys().collect();
        keys.sort();
        // One package's facts reach all its importers as one `Arc`.
        let mut by_ptr: HashMap<*const WireFact, u32> = HashMap::default();
        let mut newest: crate::hash::HashSet<(&str, &str)> = Default::default();
        for key in keys {
            let p = &pending[key];
            let mut numbers = Vec::with_capacity(p.facts.len());
            for wire in p.facts.iter() {
                let number = match by_ptr.entry(Arc::as_ptr(wire)) {
                    Entry::Occupied(e) => *e.get(),
                    Entry::Vacant(e) => {
                        let json = wire
                            .to_json()
                            .ok_or_else(|| io::Error::other("unencodable fact"))?;
                        *e.insert(out.fact(json.into()))
                    }
                };
                numbers.push(number);
            }
            newest.insert((&p.pkg_id, &p.analyzer));
            out.entry(key, &p.pkg_id, &p.analyzer, &numbers);
        }

        let old = if segment_paths(dir).len() >= MAX_SEGMENTS {
            loaded.unwrap_or_else(|| Arc::new(Loaded::read(dir)))
        } else {
            Arc::default()
        };
        for seg in &old.segments {
            for (key, entry) in &seg.entries {
                if !newest.insert((&entry.pkg_id, &entry.analyzer)) {
                    continue;
                }
                let numbers: Vec<u32> = seg
                    .numbers(entry)
                    .map(|n| {
                        let (start, end) = seg.facts[n];
                        out.fact(seg.bytes[start..end].into())
                    })
                    .collect();
                out.entry(key, &entry.pkg_id, &entry.analyzer, &numbers);
            }
        }

        write_segment(dir, &out.finish())?;
        // Only what was looked at: a segment that another run wrote meanwhile
        // stays.
        for path in old.segments.iter().map(|s| &s.path).chain(&old.damaged) {
            let _ = fs::remove_file(path);
        }
        if !old.segments.is_empty() || !old.damaged.is_empty() {
            remove_abandoned_temp_files(dir);
        }
        Ok(())
    }
}

impl Segment {
    fn numbers<'a>(&'a self, entry: &SegmentEntry) -> impl Iterator<Item = usize> + 'a {
        self.bytes[entry.numbers.0..entry.numbers.1]
            .chunks_exact(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    }

    fn fact(&self, number: usize) -> Option<Arc<WireFact>> {
        self.decoded[number]
            .get_or_init(|| {
                let (start, end) = self.facts[number];
                WireFact::from_json(&self.bytes[start..end]).map(Arc::new)
            })
            .clone()
    }
}

/// The segment files of `dir`, newest first (their names start with the time).
fn segment_paths(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == EXT))
        .collect();
    paths.sort_unstable_by(|a, b| b.cmp(a));
    paths
}

impl Loaded {
    /// A segment that a concurrent run has just merged away is as good as
    /// absent.
    fn read(dir: &Path) -> Self {
        let mut loaded = Self::default();
        for path in segment_paths(dir) {
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            match parse_segment(path.clone(), bytes) {
                Some(segment) => loaded.segments.push(segment),
                None => loaded.damaged.push(path),
            }
        }
        loaded
    }
}

/// Temp files of runs that were killed while writing: an hour is longer than
/// any write takes.
fn remove_abandoned_temp_files(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let old = || entry.metadata().ok()?.modified().ok()?.elapsed().ok();
        if entry.path().extension().is_some_and(|e| e == TMP_EXT)
            && old().is_some_and(|age| age.as_secs() > 3600)
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn write_segment(dir: &Path, bytes: &[u8]) -> io::Result<()> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let path = dir.join(format!("{nanos:032}-{}.{EXT}", std::process::id()));
    let tmp = path.with_extension(TMP_EXT);
    // A failed write (a full disk) or rename leaves no temp file behind.
    fs::write(&tmp, bytes)
        .and_then(|()| fs::rename(&tmp, &path))
        .inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
}

/// Builds a segment file: [`MAGIC`], the BLAKE3 of the rest, then the facts and
/// the entries, each a count and its items. Integers are 4 bytes, little
/// endian; byte strings are length-prefixed.
#[derive(Default)]
struct SegmentWriter {
    /// Fact number by JSON, so the same fact from two segments is one.
    numbers: HashMap<Box<[u8]>, u32>,
    facts: Vec<u8>,
    entries: Vec<u8>,
    entry_count: u32,
}

impl SegmentWriter {
    fn fact(&mut self, json: Box<[u8]>) -> u32 {
        let next = self.numbers.len() as u32;
        match self.numbers.entry(json) {
            Entry::Occupied(e) => *e.get(),
            Entry::Vacant(e) => {
                push_bytes(&mut self.facts, e.key());
                *e.insert(next)
            }
        }
    }

    fn entry(&mut self, key: &str, pkg_id: &str, analyzer: &str, numbers: &[u32]) {
        for s in [key, pkg_id, analyzer] {
            push_bytes(&mut self.entries, s.as_bytes());
        }
        push_u32(&mut self.entries, numbers.len());
        self.entries
            .extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
        self.entry_count += 1;
    }

    fn finish(self) -> Vec<u8> {
        let head = MAGIC.len() + blake3::OUT_LEN;
        let mut out = Vec::with_capacity(head + 8 + self.facts.len() + self.entries.len());
        out.extend_from_slice(MAGIC);
        out.resize(head, 0);
        push_u32(&mut out, self.numbers.len());
        out.extend_from_slice(&self.facts);
        push_u32(&mut out, self.entry_count as usize);
        out.extend_from_slice(&self.entries);
        let sum = blake3::hash(&out[head..]);
        out[MAGIC.len()..head].copy_from_slice(sum.as_bytes());
        out
    }
}

fn push_u32(out: &mut Vec<u8>, n: usize) {
    let n = u32::try_from(n).expect("a facts segment stays below 4 GiB");
    out.extend_from_slice(&n.to_le_bytes());
}

fn push_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    push_u32(out, bytes.len());
    out.extend_from_slice(bytes);
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn range(&mut self, len: usize) -> Option<(usize, usize)> {
        let start = self.at;
        let end = start.checked_add(len).filter(|&e| e <= self.bytes.len())?;
        self.at = end;
        Some((start, end))
    }

    fn u32(&mut self) -> Option<usize> {
        let (start, end) = self.range(4)?;
        let b: [u8; 4] = self.bytes[start..end].try_into().ok()?;
        Some(u32::from_le_bytes(b) as usize)
    }

    fn string(&mut self) -> Option<String> {
        let len = self.u32()?;
        let (start, end) = self.range(len)?;
        Some(std::str::from_utf8(&self.bytes[start..end]).ok()?.to_string())
    }
}

fn parse_segment(path: PathBuf, bytes: Vec<u8>) -> Option<Segment> {
    let body = MAGIC.len() + blake3::OUT_LEN;
    let sum = bytes.strip_prefix(MAGIC)?.get(..blake3::OUT_LEN)?;
    if blake3::hash(&bytes[body..]).as_bytes() != sum {
        return None;
    }
    let mut r = Reader {
        bytes: &bytes,
        at: body,
    };
    let mut facts = Vec::new();
    for _ in 0..r.u32()? {
        let len = r.u32()?;
        facts.push(r.range(len)?);
    }
    let mut entries = HashMap::default();
    for _ in 0..r.u32()? {
        let key = r.string()?;
        let pkg_id = r.string()?;
        let analyzer = r.string()?;
        let count = r.u32()?;
        let numbers = r.range(count.checked_mul(4)?)?;
        entries.insert(
            key,
            SegmentEntry {
                pkg_id,
                analyzer,
                numbers,
            },
        );
    }
    let segment = Segment {
        path,
        decoded: facts.iter().map(|_| OnceLock::new()).collect(),
        facts,
        entries,
        bytes,
    };
    segment
        .entries
        .values()
        .all(|e| segment.numbers(e).all(|n| n < segment.facts.len()))
        .then_some(segment)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::{ensure_builtin_fact_decoders, StringFact};
    use tempfile::TempDir;

    fn wire(pkg: &str, object: &str, s: &str) -> Arc<WireFact> {
        Arc::new(WireFact {
            pkg_path: pkg.into(),
            object_path: object.into(),
            fact: Box::new(StringFact(s.into())),
        })
    }

    fn rendered(facts: Option<Facts>) -> Option<Vec<String>> {
        facts.map(|facts| {
            facts
                .iter()
                .map(|w| String::from_utf8(w.to_json().unwrap()).unwrap())
                .collect()
        })
    }

    fn count(dir: &Path) -> usize {
        fs::read_dir(dir).unwrap().count()
    }

    /// One run storing `s` as the fact of `pkg`.
    fn run(dir: &Path, id: &str, pkg: &str, s: &str) {
        let store = FactsStore::new();
        store.put(id, pkg, "a", Arc::new(vec![wire(pkg, "V", s)]));
        store.flush(dir).unwrap();
    }

    fn lookup(dir: &Path, id: &str) -> Option<Vec<String>> {
        rendered(FactsStore::new().get(dir, id, "a"))
    }

    #[test]
    fn a_later_run_reads_every_entry_and_shares_its_facts() {
        ensure_builtin_fact_decoders();
        let tmp = TempDir::new().unwrap();
        let store = FactsStore::new();
        let shared = wire("example.com/q", "T.M0", "travels");
        let own = wire("example.com/p", "", "package");
        let p = Arc::new(vec![Arc::clone(&own), Arc::clone(&shared)]);
        store.put("id-q", "q", "a", Arc::new(vec![Arc::clone(&shared)]));
        store.put("id-p", "p", "a", Arc::clone(&p));
        store.put("id-p", "p", "b", Arc::default());
        store.flush(tmp.path()).unwrap();
        assert_eq!(count(tmp.path()), 1);
        for store in [store, FactsStore::new()] {
            let got = store.get(tmp.path(), "id-p", "a").unwrap();
            assert_eq!(rendered(Some(Arc::clone(&got))), rendered(Some(Arc::clone(&p))));
            let q = store.get(tmp.path(), "id-q", "a").unwrap();
            assert!(Arc::ptr_eq(&q[0], &got[1]));
            // No facts is an answer; no entry is not.
            assert_eq!(rendered(store.get(tmp.path(), "id-p", "b")), Some(vec![]));
            assert!(store.get(tmp.path(), "id-q", "b").is_none());
            assert!(store.get(tmp.path(), "other", "a").is_none());
        }
    }

    /// `--watch` keeps one store: a pass that has read the directory writes a
    /// segment, and the next pass has to see it.
    #[test]
    fn the_next_watch_pass_reads_what_this_one_wrote() {
        ensure_builtin_fact_decoders();
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        run(dir, "p1", "p", "first");
        let store = FactsStore::new();
        assert!(store.get(dir, "p1", "a").is_some());
        assert!(store.get(dir, "p2", "a").is_none());
        store.put("p2", "p", "a", Arc::new(vec![wire("p", "V", "second")]));
        store.flush(dir).unwrap();
        assert!(store.get(dir, "p2", "a").is_some());
        // Nothing new to write: the directory is still let go.
        store.flush(dir).unwrap();
        assert!(store.loaded.lock().unwrap().is_none());
    }

    /// What a merge deletes is what it read: a segment written after that, by
    /// another run, stays. Damaged files go, and so do old temp files.
    #[test]
    fn a_merge_removes_only_what_it_read() {
        ensure_builtin_fact_decoders();
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        run(dir, "p1", "p", "read");
        for i in 0..MAX_SEGMENTS {
            fs::write(dir.join(format!("{i}.{EXT}")), "damaged").unwrap();
        }
        let (old_tmp, new_tmp) = (dir.join("old.tmp"), dir.join("new.tmp"));
        fs::write(&old_tmp, "").unwrap();
        fs::write(&new_tmp, "").unwrap();
        fs::File::options()
            .write(true)
            .open(&old_tmp)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(7200))
            .unwrap();

        let store = FactsStore::new();
        assert!(store.get(dir, "p1", "a").is_some());
        // Written by another run, which has too few segments of its own to merge.
        let mut other = SegmentWriter::default();
        let n = other.fact(wire("q", "V", "other").to_json().unwrap().into());
        other.entry(&entry_key("q1", "a"), "q", "a", &[n]);
        write_segment(dir, &other.finish()).unwrap();
        store.put("r1", "r", "a", Arc::default());
        store.flush(dir).unwrap();

        assert_eq!(segment_paths(dir).len(), 2);
        assert!(!old_tmp.exists() && new_tmp.exists());
        for id in ["p1", "q1", "r1"] {
            assert!(lookup(dir, id).is_some(), "{id}");
        }
    }

    #[test]
    fn a_run_without_new_facts_writes_nothing() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("facts");
        FactsStore::new().flush(&dir).unwrap();
        assert!(!dir.exists());
    }

    #[test]
    fn segments_merge_into_the_newest_entry_of_each_package() {
        ensure_builtin_fact_decoders();
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        run(dir, "q1", "q", "q");
        for i in 1..MAX_SEGMENTS {
            run(dir, &format!("p{i}"), "p", &i.to_string());
        }
        assert_eq!(count(dir), MAX_SEGMENTS);
        assert!(lookup(dir, "p1").is_some());
        run(dir, "p-last", "p", "last");
        assert_eq!(count(dir), 1);
        assert_eq!(lookup(dir, "q1").unwrap(), [r#"["q","V","StringFact",{"s":"q"}]"#]);
        assert_eq!(lookup(dir, "p-last").unwrap(), [r#"["p","V","StringFact",{"s":"last"}]"#]);
        assert!(lookup(dir, "p1").is_none());
    }

    #[test]
    fn a_damaged_segment_is_absent_and_the_others_still_answer() {
        ensure_builtin_fact_decoders();
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        run(dir, "p1", "p", "kept");
        run(dir, "q1", "q", "damaged");
        let newest = segment_paths(dir).remove(0);
        let good = fs::read(&newest).unwrap();
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 1;
            assert!(parse_segment(PathBuf::new(), bad).is_none(), "byte {at}");
            assert!(parse_segment(PathBuf::new(), good[..at].to_vec()).is_none());
        }
        fs::write(&newest, &good[..good.len() - 1]).unwrap();
        assert!(lookup(dir, "q1").is_none());
        assert!(lookup(dir, "p1").is_some());
    }

    /// A fact whose type this build does not know makes the entry a miss: the
    /// package is analyzed again rather than taken to have fewer facts.
    #[test]
    fn an_unknown_fact_type_is_a_miss() {
        ensure_builtin_fact_decoders();
        let tmp = TempDir::new().unwrap();
        let mut out = SegmentWriter::default();
        let n = out.fact((*br#"["p","V","NoSuchFact",{}]"#).into());
        out.entry(&entry_key("p1", "a"), "p", "a", &[n]);
        write_segment(tmp.path(), &out.finish()).unwrap();
        assert!(lookup(tmp.path(), "p1").is_none());
    }
}
