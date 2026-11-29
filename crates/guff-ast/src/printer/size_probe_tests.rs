//! `node_size` probes stop at their first newline (see
//! [`Printer::stop_at_newline`](super::printer::Printer)). Go prints the whole
//! node instead. These tests format the same sources both ways and require
//! byte-identical output, so the shortcut can never change what gofmt prints.

use std::path::{Path, PathBuf};

use super::printer::{FULL_SIZE_PROBES, STOPPED_SIZE_PROBES};
use crate::format;

fn format_both(src: &[u8]) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    FULL_SIZE_PROBES.with(|c| c.set(false));
    let stopped = format::source(src).ok();
    FULL_SIZE_PROBES.with(|c| c.set(true));
    let full = format::source(src).ok();
    FULL_SIZE_PROBES.with(|c| c.set(false));
    (stopped, full)
}

/// Strip indentation and collapse alignment runs: every expression list,
/// one-line body and field list has to be laid out again from scratch.
fn unformat(src: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(src);
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let mut prev_space = false;
        for ch in line.trim_start().chars() {
            if ch == ' ' && prev_space {
                continue;
            }
            prev_space = ch == ' ';
            out.push(ch);
        }
        out.push('\n');
    }
    out.into_bytes()
}

const CASES: &[&str] = &[
    // Call arguments that span lines: the func literal's probe stops at the
    // first newline of its body, nested probes inside it never run.
    r#"package p

func f() {
	t.Run("a", func(t *testing.T) {
		x := []T{{A: 1, B: map[string]int{"a": 1,
			"bb": 2}}, {A: 2}}
		g(x, func() { h(1,
			2) })
	})
}
"#,
    // Composite literal with key/value pairs whose values are multi-line,
    // mixed with single-line ones: the alignment ratio reads every size.
    r#"package p

var v = map[string]T{
	"a": {X: 1},
	"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb": {X: 2,
		Y: []int{1, 2,
			3}},
	"c": {X: 3}, "d": {X: func() int {
		return 4
	}()},
	"eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee": {},
	"f": {},
}
"#,
    // Raw strings with newlines inside an expression list, and a comment
    // between elements.
    "package p\n\nvar s = []string{`a\nb`, \"c\", // trailing\n\t`d`,\n\t\"e\"}\n",
    // One-line bodies (bodySize, maxSize 100) and one-line field lists
    // (maxSize 30) next to a multi-line literal in the same body.
    r#"package p

func a() int { return 1 }
func b() { x := struct{ f func(int) }{f: func(int) {}}; _ = x }
func c() { _ = []int{1,
	2} }
type S struct{ f interface{ M() } }
var w = struct{ a, b int }{1, 2}
var z = []func(){
	func() {
	}, nil}
"#,
    // Deep nesting: before the shortcut each level reprinted everything
    // below it.
    r#"package p

var d = [][][][]int{{{{1, 2}, {3,
	4}}, {{5}}}, {{{6,
	7}}}}
"#,
];

#[test]
fn size_probe_shortcut_matches_full_print_on_cases() {
    for (i, case) in CASES.iter().enumerate() {
        for src in [case.as_bytes().to_vec(), unformat(case.as_bytes())] {
            STOPPED_SIZE_PROBES.with(|c| c.set(0));
            let (stopped, full) = format_both(&src);
            // Every case has a multi-line list element, so the shortcut must
            // have fired (in the first, shortcut-enabled format).
            assert!(
                STOPPED_SIZE_PROBES.with(std::cell::Cell::get) > 0,
                "case {i}: no size probe stopped"
            );
            assert!(full.is_some(), "case {i} must parse");
            assert_eq!(
                stopped.as_deref().map(String::from_utf8_lossy),
                full.as_deref().map(String::from_utf8_lossy),
                "case {i}"
            );
        }
    }
}

fn go_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            go_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "go") {
            out.push(p);
        }
    }
}

/// Every Go file in the workspace's crate testdata, as written and unformatted.
#[test]
fn size_probe_shortcut_matches_full_print_on_crate_testdata() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    go_files(&crates, &mut files);
    files.sort();
    assert!(files.len() > 500, "found only {} Go files", files.len());
    let mut compared = 0usize;
    for path in &files {
        let Ok(src) = std::fs::read(path) else {
            continue;
        };
        for src in [src.clone(), unformat(&src)] {
            let (stopped, full) = format_both(&src);
            if full.is_some() {
                compared += 1;
            }
            assert!(stopped == full, "{}", path.display());
        }
    }
    assert!(compared > 500, "compared only {compared}");
}
