//! One declaration-level comment reparse per package, shared by ST1020,
//! ST1021 and ST1022.
//!
//! The production load parses with `Mode::NONE`, so the declaration docs those
//! three checks read are not on the shared AST and each of them re-parsed every
//! non-test file of the package with full `PARSE_COMMENTS` (bodies, object
//! resolution, node ids) — the same file three times over, for a result that
//! only looks at top-level `FuncDecl`/`GenDecl` docs (PERF_TASKS_V9 §V9-108).
//!
//! Upstream never enters a function body in any of the three: ST1020 visits
//! `FuncDecl`s, ST1021/ST1022 return `false` on `FuncDecl`/`FuncLit`. So the
//! reparse skips bodies byte by byte ([`SKIP_FUNC_BODIES`], as revive's
//! `reparse_decls_with_comments`, godot and gocritic do): docs of top-level
//! declarations and their specs come out the same, and the doc group of the
//! next declaration is still formed after the body's `}`.
//!
//! The body skipper does not register a `//line` directive inside a body, which
//! only moves *line* numbers of the scratch `FileSet`. Positions are mapped back
//! by byte offset ([`remap_reparsed_pos`]), so cgo's cooked files and other
//! `//line` files map exactly.
//!
//! [`remap_reparsed_pos`]: guff_analysis::code::remap_reparsed_pos

use std::fs;
use std::sync::{Arc, OnceLock};

use guff::ast::File;
use guff::parser::{parse_file, Mode, COMMENTS_ONLY, SKIP_FUNC_BODIES, SKIP_STAMP_NODE_IDS};
use guff::position::{FileSet, Pos};
use guff_analysis::code::{is_in_test_at, remap_reparsed_pos};
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};

const DOC_REPARSE_MODE: Mode =
    Mode(COMMENTS_ONLY.0 | SKIP_FUNC_BODIES.0 | SKIP_STAMP_NODE_IDS.0);

/// One reparsed file. Positions belong to `fset`, not to the pass's FileSet:
/// report through [`DocReparse::map_pos`].
pub struct Reparsed {
    pub fset: Arc<FileSet>,
    pub file: File,
}

/// The reparse of every pass file, indexed like `pass.files()`. `None` for a
/// test file (all three checks skip them, upstream's `code.IsInTest`) and for
/// a file whose bytes could not be read or parsed.
pub struct DocReparse {
    pub files: Vec<Option<Reparsed>>,
}

impl DocReparse {
    /// Map `pos` of the reparse of file `i` into the pass's FileSet.
    pub fn map_pos(&self, pass: &Pass<'_>, i: usize, pos: Pos) -> Option<u32> {
        let re = self.files.get(i)?.as_ref()?;
        let orig = pass.files().get(i)?;
        remap_reparsed_pos(pass.fset(), orig.pos(), &re.fset, pos).map(|p| p.0 as u32)
    }
}

/// Re-parse the bytes the pass was built from: `cached` is
/// `Package::source_bytes`, which for a cgo package is the cooked file. The
/// file on disk is the original, whose offsets do not line up with the pass
/// file's, so it is read only when the bytes were not retained.
fn reparse(path: &std::path::Path, cached: Option<&[u8]>) -> Option<Reparsed> {
    let owned;
    let src: &[u8] = match cached {
        Some(b) => b,
        None => {
            owned = fs::read(path).ok()?;
            &owned
        }
    };
    let name = path.file_name()?.to_str()?;
    let fset = FileSet::new();
    let file = parse_file(&fset, name, src, DOC_REPARSE_MODE).ok()?;
    Some(Reparsed { fset, file })
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let pass = &*pass;
    let paths = &pass.pkg().compiled_go_files;
    let files = (0..pass.files().len())
        .map(|i| {
            let path = paths.get(i)?;
            if is_in_test_at(pass, pass.files()[i].package.0 as u32) {
                return None;
            }
            reparse(path, pass.pkg().source_bytes(i))
        })
        .collect();
    Ok(Some(Box::new(DocReparse { files })))
}

fn doc_reparse_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "stylecheck_doc_reparse",
        doc: "declaration-level comment reparse shared by ST1020, ST1021 and ST1022",
        url: "",
        run: run as RunFn,
        // Every dependent has `run_despite_errors: false`, so this never runs
        // on a package they would not.
        run_despite_errors: false,
        requires: vec![],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(doc_reparse_analyzer_impl)
}

/// The shared reparse, for a dependent analyzer.
pub fn result<'p>(pass: &'p Pass<'_>) -> Result<&'p DocReparse, RunError> {
    pass.result_of::<DocReparse>(analyzer())
        .ok_or_else(|| "stylecheck_doc_reparse result missing".to_string().into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff::ast::Decl;

    #[test]
    fn doc_reparse_validates() {
        assert!(guff_analysis::validate(&[analyzer()]).is_ok());
    }

    /// The docs the three checks read come out of the body-skipping parse
    /// exactly as out of a full `PARSE_COMMENTS` parse, including a doc right
    /// after a body that ends in a comment and one after a `//line` in a body.
    #[test]
    fn skipped_bodies_keep_top_level_docs() {
        let src = b"package p\n\n// F doc.\nfunc F() {\n\t// inner\n\tx := 1\n\t_ = x\n\t// trailing\n}\n// G doc.\nfunc G() {\n//line other.go:100\n}\n\n// T doc.\ntype T int\n\ntype (\n\t// U doc.\n\tU int\n)\n\n// V doc.\nvar V = func() int {\n\t// in lit\n\treturn 1\n}()\n\n/* C doc. */\nconst C = 1\n";
        let docs = |mode: Mode| {
            let fset = FileSet::new();
            let file = parse_file(&fset, "p.go", src, mode).expect("parse");
            let f = fset.file(file.pos()).expect("file");
            let mut out = Vec::new();
            for d in &file.decls {
                match d {
                    Decl::FuncDecl(fd) => {
                        out.push(fd.doc.as_ref().map(|g| (f.offset(g.pos()), g.text())));
                    }
                    Decl::GenDecl(g) => {
                        out.push(g.doc.as_ref().map(|g| (f.offset(g.pos()), g.text())));
                        for s in &g.specs {
                            if let guff::ast::Spec::TypeSpec(ts) = s {
                                out.push(ts.doc.as_ref().map(|g| (f.offset(g.pos()), g.text())));
                            }
                        }
                    }
                    _ => {}
                }
            }
            out
        };
        let full = docs(guff::parser::PARSE_COMMENTS);
        assert_eq!(full.iter().filter(|d| d.is_some()).count(), 7, "{full:?}");
        assert_eq!(docs(DOC_REPARSE_MODE), full);
    }
}
