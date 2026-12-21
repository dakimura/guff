//! `dupl` analyzer — detects duplicate code fragments.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use guff::ast::File;
use guff::position::{FileSet, Pos};

use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn};

use crate::engine::{self, DEFAULT_THRESHOLD};

/// Per-linter options (`linters.settings.dupl`).
#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub threshold: i32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            threshold: DEFAULT_THRESHOLD,
        }
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "dupl requires inspect analyzer".to_string())?;

    let options = pass
        .settings::<Options>("dupl")
        .copied()
        .unwrap_or_default();

    let plan = plan_inputs(pass);
    if plan.is_empty() {
        return Ok(None);
    }
    let fset_owned = std::sync::Arc::clone(pass.fset());
    let fset: &FileSet = &fset_owned;
    let files = pass.files();
    let compiled = &pass.pkg().compiled_go_files;
    let sources: Vec<engine::Source<'_>> = plan
        .iter()
        .map(|input| match input {
            Input::Loaded(i) => engine::Source::Parsed {
                path: compiled[*i].as_path(),
                fset,
                file: &files[*i],
            },
            Input::Reread { path, file } => engine::Source::Parsed {
                path: path.as_path(),
                fset,
                file,
            },
            Input::Disk(path) => engine::Source::Path(path.as_path()),
        })
        .collect();
    // Where each file dupl read starts in the pass's FileSet, for the issue's
    // position (a file read from disk by the fallback has none).
    let starts: HashMap<String, Pos> = sources
        .iter()
        .filter_map(|s| match s {
            engine::Source::Parsed { path, file, .. } => {
                Some((path.to_string_lossy().into_owned(), file.pos()))
            }
            engine::Source::Path(_) => None,
        })
        .collect();

    let issues = engine::run_sources(&sources, options.threshold)
        .map_err(|e| format!("dupl: {e}"))?;

    for issue in issues {
        let pos = starts
            .get(&issue.from.filename)
            .and_then(|&start| line_start_pos(fset, start, issue.from.line_start))
            .unwrap_or_else(|| line_pos(pass, &issue.from.filename, issue.from.line_start));
        // Upstream: `fsutils.ShortestRelPath(i.To.Filename(), "")` — the path
        // relative to the working directory, not the basename. The difference
        // is invisible until a config excludes by `text`: gitea drops dupl
        // findings matching `(?i)webhook`, which its `services/webhook/*.go`
        // duplicates carry only because the *path* is in the message. Eight
        // findings golangci-lint does not report.
        let to_name = guff_analysis::golinters::shortest_rel_path(&issue.to.filename);
        let dupl = format!(
            "{}:{}-{}",
            to_name, issue.to.line_start, issue.to.line_end
        );
        let msg = format!(
            "{}-{} lines are duplicate of {}",
            issue.from.line_start,
            issue.from.line_end,
            guff_analysis::golinters::format_code(&dupl)
        );
        pass.report(Diagnostic {
            pos,
            // Upstream builds `token.Position{Filename, Line}` and never sets
            // Column, so golangci prints column 0. Deriving it from the offset
            // gives 1, which is a difference the finding-set diff does not key
            // on and the check-level golden does.
            column: Some(0),
            // `LineRange: &result.Range{From: LineStart, To: LineEnd}`: the
            // whole fragment becomes the issue's `SourceLines`.
            line_range: Some(guff_analysis::LineRange {
                from: issue.from.line_start as i64,
                to: issue.from.line_end as i64,
            }),
            message: msg,
            ..Diagnostic::default()
        });
    }

    Ok(None)
}

/// One file dupl reads, and the syntax tree it gets for it.
enum Input {
    /// The pass's own tree for `compiled_go_files[i]`: the load parsed those
    /// bytes with the mode upstream's reparse uses, and the transform reads
    /// only node kinds and byte offsets, so parsing again gives the same nodes.
    Loaded(usize),
    /// The file the package clause's `//line` names (in a cgo package, the
    /// original source of a cooked file), parsed into the pass's FileSet.
    Reread { path: PathBuf, file: File },
    /// Read and parsed by the engine, as before (the load dropped a file).
    Disk(PathBuf),
}

/// The files golangci-lint hands dupl: `internal.GetGoFileNames(pass)`, the
/// name of each file's package clause, `//line`-adjusted when that ends in
/// `.go` (`goanalysis.GetGoFilePosition`), files whose name does not end in
/// `.go` left out. In a cgo package the pass holds `cmd/cgo`'s cooked copies,
/// whose `//line` maps the package clause back to the original `x.go`, so
/// dupl reads and reports the original — guff read the cooked copy and gave
/// its lines and its build-cache path.
///
/// When the load dropped a file (a syntax error), the trees no longer line up
/// with `compiled_go_files`; every file is then read from disk, as before.
fn plan_inputs(pass: &Pass<'_>) -> Vec<Input> {
    let pkg = pass.pkg();
    let files = pass.files();
    if !pkg.errors.is_empty() || files.len() != pkg.compiled_go_files.len() {
        return pkg
            .compiled_go_files
            .iter()
            .filter(|p| p.is_file())
            .map(|p| Input::Disk(p.clone()))
            .collect();
    }
    let fset = pass.fset();
    let mut out = Vec::with_capacity(files.len());
    for (i, file) in files.iter().enumerate() {
        let Some(physical) = fset.file(file.pos()).map(|f| f.name().to_string()) else {
            continue;
        };
        let adjusted = fset.position(file.package).filename;
        let name = if adjusted.ends_with(".go") { adjusted } else { physical.clone() };
        if !name.ends_with(".go") {
            continue;
        }
        if name == physical {
            out.push(Input::Loaded(i));
            continue;
        }
        // Upstream's `job.Parse` logs a file it cannot read or parse and goes
        // on without it.
        let Ok(src) = std::fs::read(&name) else {
            continue;
        };
        if let Ok(file) = guff::parser::parse_file(fset, &name, &src, guff::parser::Mode::NONE) {
            out.push(Input::Reread { path: PathBuf::from(name), file });
        }
    }
    out
}

/// The position of the start of `line` in the file that starts at `start`.
fn line_start_pos(fset: &FileSet, start: Pos, line: i32) -> Option<u32> {
    let ft = fset.file(start)?;
    if line >= 1 && line <= ft.line_count() as i32 {
        Some(ft.line_start(line as usize).0 as u32)
    } else {
        None
    }
}

fn line_pos(pass: &Pass<'_>, filename: &str, line: i32) -> u32 {
    let fset = pass.fset();
    for (i, file) in pass.files().iter().enumerate() {
        let Some(path) = pass.pkg().compiled_go_files.get(i) else {
            continue;
        };
        if path.to_string_lossy() == filename
            || path.file_name().and_then(|s| s.to_str()) == Some(filename)
        {
            let file_pos = file.pos();
            let Some(ft) = fset.file(file_pos) else {
                break;
            };
            if line >= 1 && line <= ft.line_count() as i32 {
                return ft.line_start(line as usize).0 as u32;
            }
        }
    }
    pass.files()
        .first()
        .map(|f| f.pos().0 as u32)
        .unwrap_or(0)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "dupl",
        doc: "Detects duplicate fragments of code",
        url: "https://github.com/mibk/dupl",
        run: run as RunFn,
        run_despite_errors: true,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}
