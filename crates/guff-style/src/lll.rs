//! Port of golangci-lint's `lll` (`pkg/golinters/lll`).
//!
//! Defaults match golangci-lint: `line-length=120`, `tab-width=1`.

use std::sync::OnceLock;

use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};

use crate::options::LllOptions;

const GO_COMMENT_DIRECTIVE_PREFIX: &[u8] = b"//go:";

/// `bufio.MaxScanTokenSize`: the longest line (without its `\n`) upstream's
/// `bufio.Scanner` reads is one byte shorter.
const MAX_SCAN_TOKEN_SIZE: usize = 64 * 1024;

/// What scanning one file found, by line of the file read (1-based).
#[derive(Debug, PartialEq, Eq)]
enum Finding {
    Long { line: usize, len: usize },
    /// `bufio.ErrTooLong`, reported at the last line read before it (0 when it
    /// was the first) — the scan stops there.
    TooLong { line: usize },
}

/// `utf8.RuneCountInString`: every byte outside a valid encoding is one rune.
fn rune_count(b: &[u8]) -> usize {
    b.utf8_chunks()
        .map(|c| c.valid().chars().count() + c.invalid().len())
        .sum()
}

/// The lines `bufio.ScanLines` reads, split at `\n` with no empty last line
/// after a final `\n` (the trailing `\r` it drops is still on).
fn scan_lines(src: &[u8]) -> impl Iterator<Item = &[u8]> {
    let body = src.strip_suffix(b"\n").unwrap_or(src);
    let lines = if src.is_empty() { None } else { Some(body.split(|&b| b == b'\n')) };
    lines.into_iter().flatten()
}

/// `getLLLIssuesForFile`'s scan of the file it opened. `Err` is the scanner
/// error upstream returns (a line too long for `bufio.Scanner` when the limit
/// is not below `MaxScanTokenSize`).
fn check_file(src: &[u8], line_length: usize, tab_width: usize) -> Result<Vec<Finding>, String> {
    let tab_spaces = " ".repeat(tab_width);
    let mut multi_import = false;
    let mut out = Vec::new();

    for (idx, read) in scan_lines(src).enumerate() {
        // The scanner's buffer holds at most MaxScanTokenSize bytes, the `\n`
        // (or the read that finds EOF) included.
        if read.len() >= MAX_SCAN_TOKEN_SIZE {
            if line_length < MAX_SCAN_TOKEN_SIZE {
                out.push(Finding::TooLong { line: idx });
                return Ok(out);
            }
            return Err("bufio.Scanner: token too long".to_string());
        }
        let raw = read.strip_suffix(b"\r").unwrap_or(read);
        let line_number = idx + 1;
        let line: Vec<u8> = if raw.contains(&b'\t') {
            let mut l = Vec::with_capacity(raw.len());
            for &b in raw {
                if b == b'\t' {
                    l.extend_from_slice(tab_spaces.as_bytes());
                } else {
                    l.push(b);
                }
            }
            l
        } else {
            raw.to_vec()
        };

        if line.starts_with(GO_COMMENT_DIRECTIVE_PREFIX) {
            continue;
        }

        if line.starts_with(b"import") {
            multi_import = line.ends_with(b"(");
            continue;
        }

        if multi_import {
            if line == b")" {
                multi_import = false;
            }
            continue;
        }

        let line_len = rune_count(&line);
        if line_len > line_length {
            out.push(Finding::Long { line: line_number, len: line_len });
        }
    }
    Ok(out)
}

/// golangci-lint's lll does not read the pass's file. It opens the file named
/// by the package clause's position (`goanalysis.GetGoFilePosition`): the
/// `//line`-adjusted name when that ends in `.go`, else the physical one, and
/// no file at all when neither does. In a cgo package the pass holds cmd/cgo's
/// cooked copies, whose `//line` names the original `x.go`, so upstream
/// measures `C.f(x)` as written — guff measured `_Cfunc_f` and its
/// pointer-check closure, and the build-cache files (`_cgo_gotypes.go`) too.
///
/// Each line of the file read is reported at the start of the pass file's line
/// shifted by the package clause's offset (`goanalysis.AdjustPos`), which the
/// cooked file's `//line` directives map back for display.
fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "lll requires inspect analyzer".to_string())?;

    let options = pass
        .settings::<LllOptions>("lll")
        .copied()
        .unwrap_or_default();

    let mut pending = Vec::new();
    let fset = pass.fset().clone();
    let pkg = pass.pkg();

    for (i, file) in pass.files().iter().enumerate() {
        let Some(ft) = fset.file(file.pos()) else {
            continue;
        };
        let adjusted = ft.position_for(file.package, true);
        let physical = ft.position_for(file.package, false);
        let (name, line_shift) = if adjusted.filename.ends_with(".go") {
            (adjusted.filename, physical.line - adjusted.line)
        } else {
            (physical.filename, 0)
        };
        if !name.ends_with(".go") {
            continue;
        }
        // The pass's own file is the one already loaded; only a `//line`
        // naming another file sends upstream (and guff) to read that one.
        let own = name == ft.name();
        let read;
        let content: &[u8] = match pkg.source_bytes(i) {
            Some(bytes) if own => bytes,
            _ => {
                let path = if own {
                    match pkg.compiled_go_files.get(i) {
                        Some(p) => p.clone(),
                        None => continue,
                    }
                } else {
                    std::path::PathBuf::from(&name)
                };
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        read = bytes;
                        &read
                    }
                    // Upstream fails the pass (`can't open file`); a file
                    // that is not there has nothing to measure.
                    Err(_) => continue,
                }
            }
        };
        let findings = check_file(content, options.line_length, options.tab_width)
            .map_err(|e| format!("can't scan file {name}: {e}"))?;
        for finding in findings {
            let (line, message) = match finding {
                Finding::Long { line, len } => (
                    line,
                    format!(
                        "The line is {len} characters long, which exceeds the maximum of {} characters.",
                        options.line_length
                    ),
                ),
                Finding::TooLong { line } => {
                    (line, format!("line is more than {MAX_SCAN_TOKEN_SIZE} characters"))
                }
            };
            // `ft.LineStart` panics out of range upstream; nothing to report.
            let target = line as i64 + line_shift;
            if target < 1 || target as usize > ft.line_count() {
                continue;
            }
            pending.push((ft.line_start(target as usize).0 as u32, message));
        }
    }

    for (pos, message) in pending {
        pass.reportf(pos, message);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "lll",
        doc: "reports long lines",
        url: "https://github.com/golangci/golangci-lint",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long(line: usize, len: usize) -> Finding {
        Finding::Long { line, len }
    }

    // Measured against golangci-lint 2.16.0 (line-length 60): a 65535-byte
    // line is measured; a 65536-byte one stops the scan with "line is more
    // than 65536 characters" at the line before it, and nothing after it is
    // read — with or without a final `\n`.
    #[test]
    fn a_line_too_long_for_the_scanner_stops_the_file() {
        let mut src = b"package a\n\n// ".to_vec();
        src.extend(std::iter::repeat_n(b'x', MAX_SCAN_TOKEN_SIZE - 1 - 3));
        src.extend(b"\n\n// ");
        src.extend(std::iter::repeat_n(b'y', MAX_SCAN_TOKEN_SIZE - 3));
        src.extend(b"\n\nvar _ = \"after the too-long line, longer than sixty characters\"\n");
        assert_eq!(
            check_file(&src, 60, 1).unwrap(),
            vec![long(3, MAX_SCAN_TOKEN_SIZE - 1), Finding::TooLong { line: 4 }]
        );

        let mut eof = b"package d\n\n// ".to_vec();
        eof.extend(std::iter::repeat_n(b'w', MAX_SCAN_TOKEN_SIZE - 3));
        assert_eq!(check_file(&eof, 60, 1).unwrap(), vec![Finding::TooLong { line: 2 }]);

        // Upstream returns the scanner's error when the limit is not below
        // the scanner's.
        assert!(check_file(&eof, MAX_SCAN_TOKEN_SIZE, 1).is_err());
    }

    // `bufio.ScanLines` drops the `\r` of a CRLF line before it is measured.
    #[test]
    fn crlf_lines_are_measured_without_the_cr() {
        let mut src = b"package c\r\n\r\n// ".to_vec();
        src.extend([b'q'; 57]);
        src.extend(b"\r\n// ");
        src.extend([b'r'; 58]);
        src.extend(b"\r\n");
        assert_eq!(check_file(&src, 60, 1).unwrap(), vec![long(4, 61)]);
    }

    #[test]
    fn rune_count_counts_each_invalid_byte() {
        assert_eq!(rune_count("héllo".as_bytes()), 5);
        assert_eq!(rune_count(b"a\xe2\x82b"), 4);
        assert_eq!(rune_count(b"\xed\xa0\x80"), 3);
    }
}
