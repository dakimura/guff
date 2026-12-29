//! Clone detection engine (port of `lib/lib.go`).

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::rc::Rc;

use guff::ast::File;
use guff::gosort::sort_func;
use guff::position::FileSet;

use crate::golang::transform_file;
use crate::suffixtree::STree;
use crate::syntax::{self, SyntaxNode};

/// golangci-lint default (`linters.settings.dupl.threshold`).
pub const DEFAULT_THRESHOLD: i32 = 150;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloneLoc {
    pub filename: String,
    pub line_start: i32,
    pub line_end: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplIssue {
    pub from: CloneLoc,
    pub to: CloneLoc,
}

/// One input file of [`run_sources`].
pub enum Source<'a> {
    /// Read and parse the file, as upstream's `syntax/golang.Parse` does
    /// (`parser.ParseFile(fset, filename, nil, 0)`).
    Path(&'a Path),
    /// A syntax tree the caller already parsed from this file's bytes on disk
    /// with an equivalent mode. The transform reads only node kinds and byte
    /// offsets (no comments, no object resolution), so the tree of the load
    /// gives the same nodes as parsing the file again.
    Parsed {
        path: &'a Path,
        fset: &'a FileSet,
        file: &'a File,
    },
}

/// Run dupl on the given source files.
pub fn run(paths: &[&Path], threshold: i32) -> Result<Vec<DuplIssue>, std::io::Error> {
    let sources: Vec<Source<'_>> = paths.iter().map(|p| Source::Path(p)).collect();
    run_sources(&sources, threshold)
}

/// Run dupl on files that are either read from disk or already parsed.
pub fn run_sources(sources: &[Source<'_>], threshold: i32) -> Result<Vec<DuplIssue>, std::io::Error> {
    let mut data: Vec<SyntaxNode> = Vec::new();
    // The suffix tree only reads `Token::val` (the node type), so it gets the
    // bare `i32`s; `data` keeps the rest for the unit search.
    let mut tree: STree<i32> = STree::new();

    for source in sources {
        match *source {
            Source::Path(path) => {
                let src = fs::read_to_string(path)?;
                let fset = FileSet::new();
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("input.go");
                let file =
                    guff::parser::parse_file(&fset, name, src.as_bytes(), guff::parser::Mode::NONE)
                        .map_err(|e| {
                            std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string())
                        })?;
                ingest_file(&mut data, &mut tree, &fset, path, &file);
            }
            Source::Parsed { path, fset, file } => {
                ingest_file(&mut data, &mut tree, fset, path, file);
            }
        }
    }

    // Upstream's end marker. It matches nothing, so no match reaches past `data`.
    tree.update(std::iter::once(-1));

    let mut groups: BTreeMap<Vec<u8>, Group> = BTreeMap::new();
    tree.find_dupl_over(threshold, |m| {
        if let Some(sm) = syntax::find_syntax_units(&data, &m, threshold) {
            groups.entry(sm.hash).or_default().add(&data, sm.frags);
        }
    });

    let mut lines = LineTables::default();
    let mut issues = Vec::new();
    for group in groups.into_values() {
        if group.frags.len() <= 1 {
            continue;
        }
        let clones = prepare_clones(&data, &group.frags, &mut lines)?;
        for i in 0..clones.len() {
            let from = clones[i].clone();
            let to = clones[(i + 1) % clones.len()].clone();
            issues.push(DuplIssue { from, to });
        }
    }
    Ok(issues)
}

fn ingest_file(
    data: &mut Vec<SyntaxNode>,
    tree: &mut STree<i32>,
    fset: &FileSet,
    path: &Path,
    file: &File,
) {
    let filename: Rc<str> = Rc::from(path.to_string_lossy().as_ref());
    let base = data.len();
    syntax::serialize(transform_file(fset, &filename, file), data);
    tree.update(data[base..].iter().map(|n| n.node_type));
}

/// The clones of one hash: upstream's `groups[k]` after `unique`, which keeps
/// the first fragment seen at each start position.
#[derive(Default)]
struct Group {
    seen: HashSet<(Rc<str>, i32)>,
    frags: Vec<(usize, usize)>,
}

impl Group {
    fn add(&mut self, data: &[SyntaxNode], frags: Vec<(usize, usize)>) {
        for frag in frags {
            let node = &data[frag.0];
            if self.seen.insert((Rc::clone(&node.filename), node.pos)) {
                self.frags.push(frag);
            }
        }
    }
}

fn prepare_clones(
    data: &[SyntaxNode],
    frags: &[(usize, usize)],
    lines: &mut LineTables,
) -> Result<Vec<CloneLoc>, std::io::Error> {
    let mut clones = Vec::with_capacity(frags.len());
    for &(first, last) in frags {
        let filename = &data[first].filename;
        let (line_start, line_end) =
            lines.get(filename)?.block_lines(data[first].pos, data[last].end);
        clones.push(CloneLoc {
            filename: filename.to_string(),
            line_start,
            line_end,
        });
    }
    // `sort.Sort`: clones that start on one line keep the order Go leaves them in.
    sort_func(&mut clones, |a, b| {
        a.filename
            .cmp(&b.filename)
            .then_with(|| a.line_start.cmp(&b.line_start))
    });
    Ok(clones)
}

#[cfg(test)]
mod engine_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn run_on_ok_fixture() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/testdata/dupl/ok.go");
        let issues = run(&[path.as_path()], 30).expect("run");
        assert!(issues.is_empty(), "{issues:?}");
    }

    /// Which occurrence of a match comes first decides what dupl reports:
    /// `find_syntax_units` cuts units on `ps[0]` only. Each variant is four
    /// files — `a2` is `u2` plus one more function, and `a1` / `u1` end in the
    /// same helper after a different first declaration, which sets the
    /// left-context key each occurrence is filed under. Upstream orders the
    /// occurrences by that key; guff sorted them by position. In v2 and v4 the
    /// two orders disagree: upstream's first occurrence is `u2`, whose File
    /// node is a complete unit the size check then drops (nothing reported),
    /// while position order made `a2` first and reported its functions. v1 and
    /// v3 are the control where both orders agree and upstream reports.
    ///
    /// Measured against golangci-lint 2.12.2 at threshold 50.
    #[test]
    fn occurrence_order_is_upstreams_not_positional() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/testdata/dupl/order");
        let issues = |v: &str| {
            let files: Vec<std::path::PathBuf> = ["a1.go", "a2.go", "u1.go", "u2.go"]
                .iter()
                .map(|f| dir.join(v).join(f))
                .collect();
            let refs: Vec<&Path> = files.iter().map(|p| p.as_path()).collect();
            let mut got: Vec<(String, i32, i32)> = run(&refs, 50)
                .expect("run")
                .into_iter()
                .map(|i| {
                    let name = i.from.filename.rsplit(['/', '\\']).next().unwrap_or("").to_string();
                    (name, i.from.line_start, i.from.line_end)
                })
                .collect();
            got.sort();
            got
        };
        let clone = vec![("a2.go".to_string(), 3, 29), ("u2.go".to_string(), 3, 29)];
        assert_eq!(issues("v1"), clone);
        assert_eq!(issues("v2"), vec![]);
        assert_eq!(issues("v3"), clone);
        assert_eq!(issues("v4"), vec![]);
    }

    /// The analyzer hands the engine the load's trees, which all live in one
    /// shared FileSet: every file after the first starts at a non-zero base,
    /// and a file parsed earlier (`pad.go`) shifts even the first. The nodes'
    /// offsets must be file-relative, so the result is exactly the one of
    /// reading each file from disk. Fixtures: every `order` variant (v1/v3
    /// report, v2/v4 do not) and the cross-file `loaded-ast/p` pair.
    #[test]
    fn parsed_sources_in_a_shared_fileset_match_reading_from_disk() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/testdata/dupl");
        let mut sets: Vec<Vec<std::path::PathBuf>> = ["v1", "v2", "v3", "v4"]
            .iter()
            .map(|v| {
                ["a1.go", "a2.go", "u1.go", "u2.go"]
                    .iter()
                    .map(|f| root.join("order").join(v).join(f))
                    .collect()
            })
            .collect();
        sets.push(vec![root.join("loaded-ast/p/a.go"), root.join("loaded-ast/p/b.go")]);

        let mut reported = 0;
        for files in &sets {
            let refs: Vec<&Path> = files.iter().map(|p| p.as_path()).collect();
            let from_disk = run(&refs, 30).expect("run");

            let fset = FileSet::new();
            guff::parser::parse_file(&fset, "pad.go", b"package pad\n\nvar x = 1\n", guff::parser::Mode::NONE)
                .expect("parse pad");
            let trees: Vec<File> = files
                .iter()
                .map(|p| {
                    let src = fs::read(p).expect("read");
                    guff::parser::parse_file(&fset, &p.to_string_lossy(), &src, guff::parser::Mode::NONE)
                        .expect("parse")
                })
                .collect();
            let sources: Vec<Source<'_>> = files
                .iter()
                .zip(&trees)
                .map(|(path, file)| Source::Parsed {
                    path: path.as_path(),
                    fset: &fset,
                    file,
                })
                .collect();
            let parsed = run_sources(&sources, 30).expect("run_sources");
            assert_eq!(parsed, from_disk, "{files:?}");
            reported += from_disk.len();
        }
        assert!(reported > 0, "no fixture reported anything");
    }

    /// `(from, to)` of every issue, each as `file.go:first line`.
    fn pairs(dir: &str, files: &[&str]) -> Vec<(String, String)> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/testdata/dupl").join(dir);
        let files: Vec<std::path::PathBuf> = files.iter().map(|f| dir.join(f)).collect();
        let refs: Vec<&Path> = files.iter().map(|p| p.as_path()).collect();
        let at = |c: &CloneLoc| {
            let name = c.filename.rsplit(['/', '\\']).next().unwrap_or("");
            format!("{name}:{}", c.line_start)
        };
        let mut got: Vec<_> = run(&refs, 25)
            .expect("run")
            .iter()
            .map(|i| (at(&i.from), at(&i.to)))
            .collect();
        got.sort();
        got
    }

    fn owned(want: &[(&str, &str)]) -> Vec<(String, String)> {
        want.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    /// Golden case `dupl-hash-last-node`.
    #[test]
    fn clones_that_differ_in_the_last_node_share_a_group() {
        assert_eq!(
            pairs("hash-last-node/differs", &["a.go"]),
            owned(&[
                ("a.go:15", "a.go:27"),
                ("a.go:27", "a.go:39"),
                ("a.go:3", "a.go:15"),
                ("a.go:39", "a.go:3"),
            ])
        );
        assert_eq!(
            pairs("hash-last-node/earlier", &["a.go"]),
            owned(&[
                ("a.go:15", "a.go:3"),
                ("a.go:27", "a.go:39"),
                ("a.go:3", "a.go:15"),
                ("a.go:39", "a.go:27"),
            ])
        );
    }

    /// Golden case `dupl-long-literal`.
    #[test]
    fn clones_after_a_literal_past_the_child_cap() {
        for (dir, first) in [("atcap", 206), ("pastcap", 207), ("farpast", 207)] {
            let (a, b) = (format!("a.go:{first}"), format!("a.go:{}", first + 12));
            assert_eq!(
                pairs(&format!("long-literal/{dir}"), &["a.go"]),
                owned(&[(&a, &b), (&b, &a)]),
                "{dir}"
            );
        }
        assert_eq!(
            pairs("long-literal/otherfile", &["a.go", "b.go"]),
            owned(&[("b.go:15", "b.go:3"), ("b.go:3", "b.go:15")])
        );
    }

    #[test]
    fn run_on_bad_fixture() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/testdata/dupl/bad.go");
        let issues = run(&[path.as_path()], 30).expect("run");
        assert!(!issues.is_empty(), "{issues:?}");
        // Match mibk/dupl / golangci: whole FuncDecl spans, not inner if/for blocks.
        assert!(
            issues.iter().any(|i| {
                i.from.line_start == 3
                    && i.from.line_end == 34
                    && i.to.line_start == 36
                    && i.to.line_end == 67
            }),
            "expected FuncDecl ranges 3-34 / 36-67, got {issues:?}"
        );
    }
}

/// The line tables of the files with clones. Upstream reads and scans the file
/// again for every clone.
#[derive(Default)]
struct LineTables(HashMap<Rc<str>, LineTable>);

impl LineTables {
    fn get(&mut self, filename: &Rc<str>) -> Result<&LineTable, std::io::Error> {
        match self.0.entry(Rc::clone(filename)) {
            Entry::Occupied(e) => Ok(e.into_mut()),
            Entry::Vacant(e) => Ok(e.insert(LineTable::new(&fs::read(&**filename)?))),
        }
    }
}

struct LineTable {
    len: usize,
    newlines: Vec<usize>,
}

impl LineTable {
    fn new(file: &[u8]) -> Self {
        let newlines = file.iter().enumerate().filter(|&(_, &b)| b == b'\n');
        Self {
            len: file.len(),
            newlines: newlines.map(|(i, _)| i).collect(),
        }
    }

    /// Upstream's `blockLines`: the lines of the bytes at `from` and `to - 1`,
    /// 0 for one the scan does not reach.
    fn block_lines(&self, from: i32, to: i32) -> (i32, i32) {
        let line = |offset: i32| match usize::try_from(offset) {
            Ok(o) if o < self.len => 1 + self.newlines.partition_point(|&n| n <= o) as i32,
            _ => 0,
        };
        (line(from), line(to - 1))
    }
}
