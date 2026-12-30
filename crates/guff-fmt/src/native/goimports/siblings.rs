//! The other files of a directory, as far as they have a say in a file's
//! imports: `parseOtherFiles` of `golang.org/x/tools/internal/imports`.
//!
//! Upstream parses them anew for each file that it formats, which takes time
//! that is quadratic in the size of a package. A run over many files keeps
//! what it needs of each in a [`SiblingMemo`] instead (PERF V9-146).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use guff::ast::{Decl, File, Spec, ValueSpec};
use guff::parser::{Mode as ParserMode, ALL_ERRORS, PARSE_COMMENTS, SKIP_OBJECT_RESOLUTION, SKIP_STAMP_NODE_IDS};
use guff::parser_interface;
use guff::FileSet;

use super::fix::{collect_imports, collect_references, ImportInfo, References};

const PARSER_MODE_SIBLING: ParserMode = ParserMode(
    PARSE_COMMENTS.0 | SKIP_OBJECT_RESOLUTION.0 | SKIP_STAMP_NODE_IDS.0 | ALL_ERRORS.0,
);

/// What a file tells about the imports of those next to it.
pub(super) struct Sibling {
    pub(super) package: String,
    /// `addGlobals`: the first name of each package-level `var` and `const`.
    pub(super) globals: Vec<String>,
    pub(super) imports: Vec<ImportInfo>,
    pub(super) refs: References,
}

impl Sibling {
    fn new(f: &File) -> Self {
        let mut globals = Vec::new();
        for decl in &f.decls {
            let Decl::GenDecl(gen) = decl else { continue };
            for spec in &gen.specs {
                let Spec::ValueSpec(ValueSpec { names, .. }) = spec else { continue };
                // x/tools only records Names[0].
                globals.extend(names.first().map(|n| n.name.clone()));
            }
        }
        Self {
            package: f.name.name.clone(),
            globals,
            imports: collect_imports(f),
            refs: collect_references(f),
        }
    }

    /// `None` for a file that cannot be read or does not parse.
    fn read(path: &Path) -> Option<Self> {
        let src = std::fs::read(path).ok()?;
        // A panic of the parser is a bailout, silenced by the caller.
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let fset = Arc::new(FileSet::new());
            let path = path.to_string_lossy();
            let file = parser_interface::parse_file(&fset, &path, Some(&src), PARSER_MODE_SIBLING);
            file.ok().map(|f| Sibling::new(&f))
        }))
        .ok()
        .flatten()
    }
}

struct Entry {
    name: String,
    path: PathBuf,
    sibling: OnceLock<Option<Arc<Sibling>>>,
}

impl Entry {
    fn is_test(&self) -> bool {
        self.name.ends_with("_test.go")
    }

    fn get(&self) -> Option<&Arc<Sibling>> {
        self.sibling.get_or_init(|| Sibling::read(&self.path).map(Arc::new)).as_ref()
    }
}

/// The `.go` files of a directory, each parsed when first asked for.
struct Dir {
    /// In the order of `os.ReadDir`, that of the names. It decides which of
    /// two imports is taken for a name that both provide.
    entries: Vec<Entry>,
    /// The first entry that no thread has set out to parse yet: for a file
    /// that is no test, and for one that is.
    unclaimed: [AtomicUsize; 2],
}

impl Dir {
    fn read(dir: &Path) -> Self {
        let mut entries: Vec<Entry> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| Entry {
                name: e.file_name().to_string_lossy().into_owned(),
                path: e.path(),
                sibling: OnceLock::new(),
            })
            .filter(|e| e.name.ends_with(".go"))
            .collect();
        entries.sort_by(|a, b| a.path.file_name().cmp(&b.path.file_name()));
        Self { entries, unclaimed: Default::default() }
    }

    /// Parses entries that no other thread is at, so that those formatting the
    /// files of one directory share the work rather than wait for the first.
    fn parse_unclaimed(&self, base: &str, tests: bool) {
        for (next, of_tests) in self.unclaimed.iter().zip([false, true]) {
            if of_tests && !tests {
                break;
            }
            while let Some(e) = self.entries.get(next.fetch_add(1, Ordering::Relaxed)) {
                if e.is_test() == of_tests && e.name != base {
                    e.get();
                }
            }
        }
    }

    fn siblings_of(&self, base: &str, tests: bool) -> Vec<Arc<Sibling>> {
        self.entries
            .iter()
            .filter(|e| e.name != base && (tests || !e.is_test()))
            .filter_map(|e| e.get().cloned())
            .collect()
    }
}

/// The directories that one run has come across. It is right for as long as no
/// file changes: whoever writes one has to [`clear`](Self::clear) it.
#[derive(Default)]
pub(crate) struct SiblingMemo(Mutex<HashMap<PathBuf, Arc<OnceLock<Dir>>>>);

thread_local! {
    static CURRENT: RefCell<Option<Arc<SiblingMemo>>> = const { RefCell::new(None) };
}

impl SiblingMemo {
    /// `f`, with what is formatted by it on this thread using the memo. What
    /// is formatted outside of any such call reads the files again.
    pub(crate) fn with<R>(self: &Arc<Self>, f: impl FnOnce() -> R) -> R {
        struct Restore(Option<Arc<SiblingMemo>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                CURRENT.with(|c| *c.borrow_mut() = self.0.take());
            }
        }
        let _restore = Restore(CURRENT.with(|c| c.borrow_mut().replace(self.clone())));
        f()
    }

    /// Forgets everything. More than the directory of the file written, since
    /// others may hold a link to it.
    pub(crate) fn clear(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn dir(&self, dir: &Path) -> Arc<OnceLock<Dir>> {
        let mut dirs = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(known) = dirs.get(dir) {
            return known.clone();
        }
        dirs.entry(dir.to_path_buf()).or_default().clone()
    }
}

/// The files in `src_dir` other than `filename` that parse; tests among them
/// only if it is a test itself.
pub(super) fn siblings(src_dir: &Path, filename: &str) -> Vec<Arc<Sibling>> {
    let tests = filename.ends_with("_test.go");
    let base = Path::new(filename).file_name().and_then(|s| s.to_str()).unwrap_or("");
    let Some(memo) = CURRENT.with(|c| c.borrow().clone()) else {
        return Dir::read(src_dir).siblings_of(base, tests);
    };
    let dir = memo.dir(src_dir);
    let dir = dir.get_or_init(|| Dir::read(src_dir));
    dir.parse_unclaimed(base, tests);
    dir.siblings_of(base, tests)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rayon::prelude::*;

    fn tree() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, src) in [
            ("b.go", "package p\n\nimport \"os\"\n\nvar one, two = os.Args, 1\n"),
            ("C.go", "package q\n\nconst (\n\tthree = 1\n\tfour = 2\n)\n"),
            ("a.go", "package a\n"),
            ("a_test.go", "package a_test\n"),
            ("_d.go", "package d\n"),
            ("bad.go", "package bad\n\nfunc {\n"),
            ("notes.txt", "package notes\n"),
        ] {
            std::fs::write(dir.path().join(name), src).unwrap();
        }
        // It is listed but cannot be read.
        std::fs::create_dir(dir.path().join("dir.go")).unwrap();
        dir
    }

    fn packages(dir: &Path, filename: &str) -> Vec<String> {
        siblings(dir, filename).iter().map(|s| s.package.clone()).collect()
    }

    const WANT: [(&str, &[&str]); 4] = [
        ("a.go", &["q", "d", "p"]),
        ("C.go", &["d", "a", "p"]),
        ("a_test.go", &["q", "d", "a", "p"]),
        ("new_test.go", &["q", "d", "a", "a_test", "p"]),
    ];

    #[test]
    fn in_the_order_of_their_names_and_tests_for_tests_only() {
        let tree = tree();
        for (file, want) in WANT {
            assert_eq!(packages(tree.path(), file), want, "{file}");
        }
        let all = siblings(tree.path(), "x.go");
        assert_eq!(all[0].globals, ["three", "four"]);
        assert_eq!(all[3].globals, ["one"]);
        assert_eq!(all[3].imports[0].import_path, "os");
        assert!(all[3].refs["os"].contains("Args"));
    }

    #[test]
    fn a_memo_gives_the_same_to_every_thread() {
        let tree = tree();
        let memo = Arc::new(SiblingMemo::default());
        (0..400).into_par_iter().for_each(|i| {
            let (file, want) = WANT[i % WANT.len()];
            assert_eq!(memo.with(|| packages(tree.path(), file)), want, "{file}");
        });
        assert!(CURRENT.with(|c| c.borrow().is_none()));
    }

    #[test]
    fn a_memo_is_used_inside_with_and_until_cleared() {
        let tree = tree();
        let memo = Arc::new(SiblingMemo::default());
        let first = |memo: &Arc<SiblingMemo>| memo.with(|| packages(tree.path(), "a.go"))[0].clone();
        assert_eq!(first(&memo), "q");
        std::fs::write(tree.path().join("C.go"), "package changed\n").unwrap();
        assert_eq!(first(&memo), "q");
        assert_eq!(packages(tree.path(), "a.go")[0], "changed");
        memo.clear();
        assert_eq!(first(&memo), "changed");
    }
}
