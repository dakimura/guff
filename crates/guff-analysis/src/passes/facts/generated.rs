//! Generated-file fact analyzer.
//!
//! Port of `honnef.co/go/tools/analysis/facts/generated`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::OnceLock;

use crate::analyzer::{AnalysisResult, Analyzer, RunError, RunFn};
use crate::pass::Pass;
use crate::passes::inspect;

/// Known code generators we can detect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Generator {
    Unknown = 0,
    Goyacc = 1,
    Cgo = 2,
    Stringer = 3,
    ProtocGenGo = 4,
}

const PREFIX: &[u8] = b"// Code generated ";
const SUFFIX: &[u8] = b" DO NOT EDIT.";
const OLD_CGO: &[u8] = b"// Created by cgo - DO NOT EDIT";

/// Maps absolute file paths to their generator kind.
#[derive(Clone, Default)]
pub struct GeneratedResult {
    pub files: HashMap<String, Generator>,
}

/// What one line of a file says about its generator, line ending removed.
///
/// The comparison is on bytes, as upstream's is: whatever stands between the
/// prefix and the suffix, UTF-8 or not, makes the file generated.
fn classify_line(line: &[u8]) -> Option<Generator> {
    if line.starts_with(PREFIX) && line.ends_with(SUFFIX) {
        // The two may share the space between them (`// Code generated DO NOT
        // EDIT.`), which leaves no text.
        let end = line.len() - SUFFIX.len();
        let text = line.get(PREFIX.len()..end).unwrap_or_default();
        return Some(match text {
            b"by goyacc." => Generator::Goyacc,
            b"by cmd/cgo;" => Generator::Cgo,
            b"by protoc-gen-go." => Generator::ProtocGenGo,
            t if t.starts_with(b"by \"stringer ") => Generator::Stringer,
            t if t.starts_with(b"by goyacc ") => Generator::Goyacc,
            _ => Generator::Unknown,
        });
    }
    (line == OLD_CGO).then_some(Generator::Cgo)
}

/// The line starting at `at`, without its `\n` or `\r\n`. A `\r` that ends the
/// file with no `\n` after it stays, as it does upstream.
fn line_at(src: &[u8], at: usize) -> &[u8] {
    let rest = &src[at..];
    match memchr::memchr(b'\n', rest) {
        Some(nl) => rest[..nl].strip_suffix(b"\r").unwrap_or(&rest[..nl]),
        None => rest,
    }
}

/// The generator named by the first line of `src` that names one.
///
/// Only a line beginning with one of two fixed texts can, so those are
/// searched for instead of splitting every line off: a hand-written file, the
/// usual case, is read to its end.
fn is_generated_bytes(src: &[u8]) -> Option<Generator> {
    let first = |src: &[u8], start: &[u8]| {
        memchr::memmem::find_iter(src, start)
            .filter(|&at| at == 0 || src[at - 1] == b'\n')
            .find_map(|at| Some((at, classify_line(line_at(src, at))?)))
    };
    let header = first(src, PREFIX);
    // An old cgo line counts only when it comes before the header. Cutting
    // `src` at the header's line start leaves every earlier line whole.
    let before = header.map_or(src, |(at, _)| &src[..at]);
    first(before, OLD_CGO).or(header).map(|(_, generator)| generator)
}

/// honnef `isGenerated` for the package's `i`-th file: the retained source if
/// there is one, the file on disk otherwise.
pub(crate) fn scan_file(pass: &Pass<'_>, i: usize) -> Option<Generator> {
    if let Some(bytes) = pass.pkg().source_bytes(i) {
        return is_generated_bytes(bytes);
    }
    let path = pass.pkg().compiled_go_files.get(i)?;
    is_generated(path)
}

fn is_generated(path: &Path) -> Option<Generator> {
    let f = std::fs::File::open(path).ok()?;
    let mut br = BufReader::new(f);
    loop {
        let mut line = Vec::new();
        let n = br.read_until(b'\n', &mut line).ok()?;
        if line.ends_with(b"\r\n") {
            line.truncate(line.len() - 2);
        } else if line.ends_with(b"\n") {
            line.truncate(line.len() - 1);
        }
        if let Some(generator) = classify_line(&line) {
            return Some(generator);
        }
        if n == 0 {
            break;
        }
    }
    None
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "generated requires inspect analyzer".to_string())?;

    let mut result = GeneratedResult::default();
    for (i, _file) in pass.files().iter().enumerate() {
        let Some(path) = pass.pkg().compiled_go_files.get(i) else {
            continue;
        };
        if let Some(gen) = scan_file(pass, i) {
            result
                .files
                .insert(path.to_string_lossy().into_owned(), gen);
        }
    }
    Ok(Some(Box::new(result)))
}

fn generated_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "isgenerated",
        doc: "annotate file names that have been code generated",
        url: "https://staticcheck.dev/docs/checks/",
        run: run as RunFn,
        run_despite_errors: true,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    }
}

/// The `isgenerated` analyzer singleton.
pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(generated_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn detects_generated_header() {
        let dir = std::env::temp_dir().join(format!("guff-gen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("gen.go");
        let mut f = std::fs::File::create(&path).unwrap();
        writeln!(f, "// Code generated by protoc-gen-go. DO NOT EDIT.").unwrap();
        writeln!(f, "package p").unwrap();
        assert_eq!(is_generated(&path), Some(Generator::ProtocGenGo));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Upstream's loop, line by line: the reference for the search.
    fn by_lines(src: &[u8]) -> Option<Generator> {
        src.split_inclusive(|&b| b == b'\n').find_map(|line| {
            let line = line.strip_suffix(b"\r\n").unwrap_or(line);
            classify_line(line.strip_suffix(b"\n").unwrap_or(line))
        })
    }

    #[test]
    fn header_shapes() {
        use Generator::*;
        let long = [b"package p\n".repeat(460), b"// Code generated by m. DO NOT EDIT.".to_vec()].concat();
        let cases: &[(&[u8], Option<Generator>)] = &[
            (b"", None),
            (b"package p\n", None),
            (b"// Code generated by goyacc. DO NOT EDIT.\n", Some(Goyacc)),
            (b"// Code generated by goyacc -o y.go y.y. DO NOT EDIT.\n", Some(Goyacc)),
            (b"// Code generated by cmd/cgo; DO NOT EDIT.\n", Some(Cgo)),
            (b"// Code generated by protoc-gen-go. DO NOT EDIT.\n", Some(ProtocGenGo)),
            (b"// Code generated by \"stringer -type T\"; DO NOT EDIT.\n", Some(Stringer)),
            (b"// Code generated by mockgen. DO NOT EDIT.\n", Some(Unknown)),
            // Anywhere in the file, and on a last line with no newline.
            (&long, Some(Unknown)),
            // The prefix and the suffix share a space.
            (b"// Code generated DO NOT EDIT.\n", Some(Unknown)),
            (b"// Code generated  DO NOT EDIT.\n", Some(Unknown)),
            // Bytes, not text.
            (b"// Code generated by \xff. DO NOT EDIT.\n", Some(Unknown)),
            // Not at the start of a line; then one that is.
            (b"x // Code generated by m. DO NOT EDIT.\n", None),
            (b"\xef\xbb\xbf// Code generated by m. DO NOT EDIT.\n", None),
            (b"x // Code generated by m. DO NOT EDIT.\n// Code generated by goyacc. DO NOT EDIT.\n", Some(Goyacc)),
            // A prefix alone does not stop the search.
            (b"// Code generated by m.\n// Code generated by goyacc. DO NOT EDIT.\n", Some(Goyacc)),
            (b"// Code generated by m. DO NOT EDIT. \n", None),
            // CRLF goes; a lone `\r` ending the file does not.
            (b"// Code generated by goyacc. DO NOT EDIT.\r\n", Some(Goyacc)),
            (b"// Code generated by goyacc. DO NOT EDIT.\r", None),
            (b"// Code generated by goyacc. DO NOT EDIT.\r\r\n", None),
            // The old cgo line is matched whole.
            (b"// Created by cgo - DO NOT EDIT\r\n", Some(Cgo)),
            (b"// Created by cgo - DO NOT EDIT", Some(Cgo)),
            (b"// Created by cgo - DO NOT EDIT.\n", None),
            // Whichever comes first wins.
            (b"// Created by cgo - DO NOT EDIT\n// Code generated by goyacc. DO NOT EDIT.\n", Some(Cgo)),
            (b"// Code generated by goyacc. DO NOT EDIT.\n// Created by cgo - DO NOT EDIT\n", Some(Goyacc)),
        ];
        let dir = std::env::temp_dir().join(format!("guff-gen-shapes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("f.go");
        for (src, want) in cases {
            let text = String::from_utf8_lossy(&src[..src.len().min(120)]);
            assert_eq!(is_generated_bytes(src), *want, "{text:?}");
            assert_eq!(by_lines(src), *want, "reference: {text:?}");
            std::fs::write(&path, src).unwrap();
            assert_eq!(is_generated(&path), *want, "on disk: {text:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Random joins of the pieces a header is made of, against the reference.
    #[test]
    fn search_matches_line_by_line() {
        const PIECES: &[&[u8]] = &[
            b"\n", b"\n", b"\n", b"\r\n", b"\r", b" ", b"x", b"\xff", PREFIX, PREFIX, PREFIX,
            SUFFIX, SUFFIX, SUFFIX, OLD_CGO, OLD_CGO, b"by goyacc.", b"by goyacc ",
            b"by cmd/cgo;", b"by protoc-gen-go.", b"by \"stringer ", b"// Code generated",
            b"DO NOT EDIT.",
        ];
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as usize
        };
        let mut seen = std::collections::HashMap::new();
        for _ in 0..200_000 {
            let src: Vec<u8> = (0..next() % 14)
                .flat_map(|_| PIECES[next() % PIECES.len()])
                .copied()
                .collect();
            let want = by_lines(&src);
            assert_eq!(is_generated_bytes(&src), want, "{:?}", String::from_utf8_lossy(&src));
            *seen.entry(want).or_insert(0) += 1;
        }
        // Every answer has to have come up, or the pieces test nothing.
        assert_eq!(seen.len(), 6, "{seen:?}");
        assert!(seen.values().all(|&n| n >= 50), "{seen:?}");
    }
}
