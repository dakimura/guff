//! Native `gci` — PERF_TASKS Task 1e.
//!
//! Port of `github.com/daixiang0/gci` v0.13.7 `LoadFormat`: parse → extract
//! import byte ranges → assign to sections → reconstruct `import (` block →
//! native gofmt. Does not add/remove imports; only reorders groups.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use guff::ast::{Decl, Spec};
use guff::format::{self as go_format, FormatError as AstFormatError};
use guff::parser::{Mode as ParserMode, IMPORTS_ONLY, PARSE_COMMENTS, SKIP_OBJECT_RESOLUTION, SKIP_STAMP_NODE_IDS};
use guff::parser_interface;
use guff::token::Token;
use guff::{FileSet, Pos};

use crate::native::{gofmt_again, gofmt_twice, NativeOptions};
use crate::runner::FormatError;

/// No node ids (PERF_TASKS_V9 §V9-34): the AST is only rewritten and printed,
/// never type-checked, and nothing here keys on an id.
const PARSER_MODE: ParserMode =
    ParserMode(PARSE_COMMENTS.0 | SKIP_OBJECT_RESOLUTION.0 | SKIP_STAMP_NODE_IDS.0);
const C_IMPORT: &str = "\"C\"";

static STANDARD_PACKAGES: OnceLock<HashSet<&'static str>> = OnceLock::new();

/// golangci-lint's table (`pkg/goformatters/gci/internal/section`), not the
/// older one in gci itself: `uuid` and `crypto/hpke` are only in the former.
fn standard_packages() -> &'static HashSet<&'static str> {
    STANDARD_PACKAGES.get_or_init(|| {
        include_str!("gci_std_packages.txt")
            .lines()
            .filter(|l| !l.is_empty())
            .collect()
    })
}

/// Format `src` like golangci-lint's `gci` formatter, with sections / order
/// flags from `opts`: `gci.LoadFormat`, then `format.Source` whatever gci did.
/// gci itself returns a file with at most one import byte for byte, which
/// golangci-lint's wrapper calls an inconsistency and formats all the same.
pub fn format(src: &[u8], opts: &NativeOptions) -> Result<Vec<u8>, FormatError> {
    match format_inner(src, opts) {
        Ok(out) => Ok(out),
        Err(AstFormatError::Parse(e)) => Err(FormatError::Message {
            formatter: "native-gci".into(),
            path: path_label(opts),
            message: e.to_string(),
        }),
        Err(AstFormatError::Io(e)) => Err(FormatError::Io {
            formatter: "native-gci".into(),
            path: path_label(opts),
            source: e,
        }),
    }
}

fn path_label(opts: &NativeOptions) -> String {
    if opts.filename.is_empty() {
        "<standard input>".into()
    } else {
        opts.filename.clone()
    }
}

fn format_inner(src: &[u8], opts: &NativeOptions) -> Result<Vec<u8>, AstFormatError> {
    let sections = resolve_sections(opts)?;
    if opts.gofmted && gofmted_stands(src, opts, &sections) {
        return Ok(src.to_vec());
    }
    let fset = Arc::new(FileSet::new());
    let mut file = parse(&fset, src, &opts.filename, PARSER_MODE)?;
    let dist = match extract_imports(src, &fset, &file)? {
        // No imports: gci leaves the file alone, golangci-lint does not.
        None => None,
        Some(parsed) => reconstructed(src, &parsed, &sections)?,
    };
    match dist {
        // The tree at hand is that of the text to format.
        None => go_format::source_parsed(&fset, &mut file),
        Some(dist) if dist == src => {
            gofmt_again(src, go_format::source_parsed(&fset, &mut file)?)
        }
        Some(dist) => gofmt_twice(&dist),
    }
}

/// Whether gci leaves the gofmt'd `src` as it is: it has nothing to say about
/// the imports, or writes them as they stand, and gofmt then prints what it
/// was given. That `src` is gofmt'd means that the whole of it parses, so the
/// imports are all there is to read.
fn gofmted_stands(src: &[u8], opts: &NativeOptions, sections: &[Section]) -> bool {
    let mode = ParserMode(PARSER_MODE.0 | IMPORTS_ONLY.0);
    match parse_imports(src, &opts.filename, mode) {
        Ok(None) => true,
        Ok(Some(parsed)) => {
            reconstructed(src, &parsed, sections).is_ok_and(|dist| dist.is_none_or(|d| d == src))
        }
        Err(_) => false,
    }
}

/// What gci does to a file, decided from a parse shared with gofumpt and
/// goimports (B-10, PERF_TASKS_V9 §V9-94). Reads `file` against `src` without
/// rewriting it.
pub(crate) enum SharedPlan {
    /// gci leaves the file alone (`≤1` non-C import, or no imports), so only
    /// golangci-lint's wrapper formats it: the answer is `gofmt(src)` —
    /// [`go_format::source_parsed`] of the parse already held.
    Gofmt,
    /// The reconstructed import block is byte-identical to the source, so the
    /// answer is `gofmt(gofmt(src))` ([`gofmt_again`](super::gofmt_again)):
    /// gci formats what it reconstructed and the wrapper formats that. This is
    /// the overwhelmingly common case (an already-gci-clean file reconstructs
    /// to itself), and it used to cost a second full parse of every file with
    /// two or more imports.
    GofmtTwice,
    /// The rewritten source, still to be gofmt'd ([`gofmt_twice`]).
    Rewritten(Vec<u8>),
}

/// The gci half of [`super::format_shared`]: same steps as [`format_inner`],
/// minus the closing gofmt.
pub(crate) fn plan_shared(
    src: &[u8],
    fset: &FileSet,
    file: &guff::ast::File,
    opts: &NativeOptions,
) -> Result<SharedPlan, AstFormatError> {
    let sections = resolve_sections(opts)?;
    let Some(parsed) = extract_imports(src, fset, file)? else {
        return Ok(SharedPlan::Gofmt);
    };
    let Some(dist) = reconstructed(src, &parsed, &sections)? else {
        return Ok(SharedPlan::Gofmt);
    };
    crate::timing::add_gci_parse(dist == src);
    Ok(if dist == src {
        SharedPlan::GofmtTwice
    } else {
        SharedPlan::Rewritten(dist)
    })
}

/// Parser mode of the shared parse ([`PARSER_MODE`]).
pub(crate) const SHARED_PARSER_MODE: ParserMode = PARSER_MODE;

/// gci's rewritten source, before the closing gofmt — or `None` when gci leaves
/// the file alone (`≤1` non-C import).
fn reconstructed(
    src: &[u8],
    parsed: &ParsedImports,
    sections: &[Section],
) -> Result<Option<Vec<u8>>, AstFormatError> {
    // gci: do not reformat when ≤1 non-C import.
    if parsed.imports.len() <= 1 {
        return Ok(None);
    }
    let grouped = assign_sections(&parsed.imports, sections)?;
    let dist = reconstruct(src, parsed, sections, &grouped.sections);
    // Match gci: strip CR, then gofmt.
    Ok(Some(dist.into_iter().filter(|&b| b != b'\r').collect()))
}

// ---- section model ---------------------------------------------------------

#[derive(Debug, Clone)]
enum Section {
    Standard,
    Default,
    Prefix(String),
    Blank,
    Dot,
    Alias,
    LocalModule(String),
    NewLine,
}

impl Section {
    fn type_name(&self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Default => "default",
            Self::Prefix(_) => "custom",
            Self::Blank => "blank",
            Self::Dot => "dot",
            Self::Alias => "alias",
            Self::LocalModule(_) => "localmodule",
            Self::NewLine => "newline",
        }
    }

    fn key(&self) -> String {
        match self {
            Self::Standard => "standard".into(),
            Self::Default => "default".into(),
            Self::Prefix(p) => format!("prefix({p})"),
            Self::Blank => "blank".into(),
            Self::Dot => "dot".into(),
            Self::Alias => "alias".into(),
            Self::LocalModule(_) => "localmodule".into(),
            Self::NewLine => "newline".into(),
        }
    }

    fn default_order_rank(&self) -> i32 {
        match self {
            Self::Standard => 0,
            Self::Default => 1,
            Self::Prefix(_) => 2,
            Self::Blank => 3,
            Self::Dot => 4,
            Self::Alias => 5,
            Self::LocalModule(_) => 6,
            Self::NewLine => 7,
        }
    }

    fn match_specificity(&self, imp: &GciImport) -> Specificity {
        match self {
            Self::Standard => {
                if standard_packages().contains(imp.path.as_str()) {
                    Specificity::Standard
                } else {
                    Specificity::Mismatch
                }
            }
            Self::Default => Specificity::Default,
            Self::Prefix(prefixes) => {
                let mut best = 0usize;
                let mut matched = false;
                for prefix in prefixes.split(',') {
                    let prefix = prefix.trim();
                    if prefix.is_empty() {
                        continue;
                    }
                    if imp.path.starts_with(prefix) && prefix.len() > best {
                        best = prefix.len();
                        matched = true;
                    }
                }
                if matched {
                    Specificity::Match(best)
                } else {
                    Specificity::Mismatch
                }
            }
            Self::Blank => {
                if imp.name == "_" {
                    Specificity::Name
                } else {
                    Specificity::Mismatch
                }
            }
            Self::Dot => {
                if imp.name == "." {
                    Specificity::Name
                } else {
                    Specificity::Mismatch
                }
            }
            Self::Alias => {
                if !imp.name.is_empty() && imp.name != "." && imp.name != "_" {
                    Specificity::Name
                } else {
                    Specificity::Mismatch
                }
            }
            Self::LocalModule(path) => {
                let rest = imp.path.strip_prefix(path.as_str());
                if rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/')) {
                    Specificity::LocalModule
                } else {
                    Specificity::Mismatch
                }
            }
            Self::NewLine => Specificity::Mismatch,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Specificity {
    Mismatch,
    Default,
    Standard,
    Match(usize),
    Name,
    LocalModule,
}

impl Specificity {
    fn class(self) -> u8 {
        match self {
            Self::Mismatch => 0,
            Self::Default => 10,
            Self::Standard => 20,
            Self::Match(_) => 30,
            Self::Name => 40,
            Self::LocalModule => 50,
        }
    }

    fn is_more_specific(self, than: Self) -> bool {
        if self.class() != than.class() {
            return self.class() > than.class();
        }
        match (self, than) {
            (Self::Match(a), Self::Match(b)) => a > b,
            _ => false,
        }
    }

    fn equal(self, other: Self) -> bool {
        !self.is_more_specific(other) && !other.is_more_specific(self)
    }
}

fn resolve_sections(opts: &NativeOptions) -> Result<Vec<Section>, AstFormatError> {
    let raw = if opts.gci_sections.is_empty() {
        vec!["standard".into(), "default".into()]
    } else {
        opts.gci_sections.clone()
    };
    let mut sections = parse_section_strings(&raw, opts)?;
    if !opts.gci_custom_order {
        sections.sort_by(|a, b| {
            let ta = a.type_name();
            let tb = b.type_name();
            if opts.gci_no_lex_order || ta != tb {
                a.default_order_rank().cmp(&b.default_order_rank())
            } else {
                a.key().cmp(&b.key())
            }
        });
    }
    Ok(sections)
}

fn parse_section_strings(
    raw: &[String],
    opts: &NativeOptions,
) -> Result<Vec<Section>, AstFormatError> {
    let mut list = Vec::new();
    let mut err = String::new();
    for d in raw {
        let s = d.to_ascii_lowercase();
        if s.is_empty() {
            // `Parse` answers nil, for which its caller takes the defaults,
            // whatever stood before.
            return Ok(vec![Section::Standard, Section::Default]);
        }
        if s == "default" {
            list.push(Section::Default);
        } else if s == "standard" {
            list.push(Section::Standard);
        } else if s == "newline" {
            list.push(Section::NewLine);
        } else if s.starts_with("prefix(") && d.len() > 8 {
            list.push(Section::Prefix(d[7..d.len() - 1].to_string()));
        } else if s.starts_with("commentline(") && d.len() > 13 {
            // gci treats commentline(...) like a custom prefix section.
            list.push(Section::Prefix(d[12..d.len() - 1].to_string()));
        } else if s == "dot" {
            list.push(Section::Dot);
        } else if s == "blank" {
            list.push(Section::Blank);
        } else if s == "alias" {
            list.push(Section::Alias);
        } else if s == "localmodule" {
            let path = opts.gci_local_module.clone().or_else(local_module);
            list.push(Section::LocalModule(path.ok_or_else(|| io_err(NO_LOCAL_MODULE.into()))?));
        } else {
            err.push(' ');
            err.push_str(&s);
        }
    }
    if !err.is_empty() {
        return Err(io_err(format!("{INVALID_SECTIONS}{err}")));
    }
    Ok(list)
}

const INVALID_SECTIONS: &str = "invalid params:";

/// What `Parse` refuses `sections` with, before any file is looked at.
pub(crate) fn invalid_sections(sections: &[String]) -> Option<String> {
    let opts = NativeOptions { gci_local_module: Some(String::new()), ..Default::default() };
    match parse_section_strings(sections, &opts) {
        Err(AstFormatError::Io(e)) => Some(e.to_string()),
        _ => None,
    }
}

pub(crate) const NO_LOCAL_MODULE: &str = "could not find module path for `localModule` configuration";

/// The module that `localmodule` stands for: the one the working directory is
/// in, as golangci-lint asks `go` for once per run. Neither a nested module
/// that a file belongs to nor `GOMOD` in the environment has a say.
pub(crate) fn local_module() -> Option<String> {
    let root = guff_build::find_module_root(Path::new("."))?;
    module_path(&std::fs::read_to_string(root.join("go.mod")).ok()?)
}

/// `modfile.ModulePath`, and the `module ( … )` block that `go` accepts too.
fn module_path(go_mod: &str) -> Option<String> {
    let mut in_block = false;
    for line in go_mod.lines() {
        let line = line.split("//").next().unwrap_or("").trim();
        let rest = if in_block {
            line
        } else {
            match line.strip_prefix("module") {
                Some(rest) if rest.starts_with([' ', '\t', '"', '`', '(']) => rest.trim(),
                _ => continue,
            }
        };
        match rest {
            "" => {}
            "(" => in_block = true,
            ")" => return None,
            _ => return Some(rest.trim_matches(['"', '`']).to_string()),
        }
    }
    None
}

fn io_err(msg: String) -> AstFormatError {
    AstFormatError::Io(std::io::Error::new(std::io::ErrorKind::InvalidInput, msg))
}

// ---- parse -----------------------------------------------------------------

#[derive(Debug, Clone)]
struct GciImport {
    start: usize,
    end: usize,
    name: String,
    path: String,
}

#[derive(Debug)]
struct ParsedImports {
    imports: Vec<GciImport>,
    head_end: usize,
    tail_start: usize,
    c_start: usize,
    c_end: usize,
}

fn parse(
    fset: &Arc<FileSet>,
    src: &[u8],
    filename: &str,
    mode: ParserMode,
) -> Result<guff::ast::File, AstFormatError> {
    let name = if filename.is_empty() { "gci.go" } else { filename };
    Ok(parser_interface::parse_file(fset, name, Some(src), mode)?)
}

fn parse_imports(
    src: &[u8],
    filename: &str,
    mode: ParserMode,
) -> Result<Option<ParsedImports>, AstFormatError> {
    let fset = Arc::new(FileSet::new());
    let file = parse(&fset, src, filename, mode)?;
    extract_imports(src, &fset, &file)
}

fn extract_imports(
    src: &[u8],
    fset: &FileSet,
    file: &guff::ast::File,
) -> Result<Option<ParsedImports>, AstFormatError> {
    if file.imports.is_empty() {
        return Ok(None);
    }

    let f = fset
        .file(file.package)
        .ok_or_else(|| io_err("missing file in FileSet".into()))?;

    let mut head_end = 0usize;
    let mut tail_start = 0usize;
    let mut c_start = 0usize;
    let mut c_end = 0usize;
    let mut data: Vec<GciImport> = Vec::new();

    for (index, decl) in file.decls.iter().enumerate() {
        let Decl::GenDecl(gen) = decl else {
            continue;
        };
        if gen.tok != Some(Token::IMPORT) {
            continue;
        }

        if head_end == 0 {
            head_end = pos_to_start_byte(&f, gen.tok_pos);
        }
        // Match gci: int(decl.End()) with base=1 ⇒ offset(End)+1 exclusive? 
        // GenDecl.End is Pos(rparen+1) which is the Pos after `)`.
        // gci uses int(End) as 0-based exclusive when base=1 (= End.0 when base=1).
        tail_start = pos_to_gci_end_byte(&f, decl.end(), src.len());

        for spec in &gen.specs {
            let Spec::ImportSpec(imp) = spec else {
                continue;
            };
            if imp.path.value == C_IMPORT {
                if let Some(doc) = &gen.doc {
                    c_start = pos_to_start_byte(&f, doc.pos());
                    if index == 0 {
                        head_end = c_start;
                    }
                } else {
                    c_start = pos_to_start_byte(&f, gen.tok_pos);
                }
                c_end = pos_to_gci_end_byte(&f, decl.end(), src.len());
                continue;
            }

            let (start, end, name) = import_byte_range(&f, imp, src.len());
            let path = trim_quotes(&imp.path.value);
            data.push(GciImport {
                start,
                end,
                name,
                path,
            });
        }
    }

    data.sort_by(|a, b| match a.path.cmp(&b.path) {
        Ordering::Equal => a.name.cmp(&b.name),
        o => o,
    });

    Ok(Some(ParsedImports {
        imports: data,
        head_end,
        tail_start,
        c_start,
        c_end,
    }))
}

fn trim_quotes(v: &str) -> String {
    v.trim_matches('"').to_string()
}

fn pos_to_start_byte(file: &guff::File, pos: Pos) -> usize {
    file.offset(pos) as usize
}

/// gci uses `int(pos)` as exclusive end when FileSet base is 1, which is
/// `offset(pos) + 1` — intentionally including one byte past the AST end
/// (typically the trailing newline).
fn pos_to_gci_end_byte(file: &guff::File, pos: Pos, src_len: usize) -> usize {
    let end = file.offset(pos) as usize + 1;
    end.min(src_len)
}

fn import_byte_range(
    file: &guff::File,
    imp: &guff::ast::ImportSpec,
    src_len: usize,
) -> (usize, usize, String) {
    let start = if let Some(doc) = &imp.doc {
        pos_to_start_byte(file, doc.pos())
    } else if let Some(name) = &imp.name {
        pos_to_start_byte(file, name.pos())
    } else {
        pos_to_start_byte(file, imp.path.value_pos)
    };

    let name = imp
        .name
        .as_ref()
        .map(|n| n.name.clone())
        .unwrap_or_default();

    let end = if let Some(cg) = &imp.comment {
        pos_to_gci_end_byte(file, cg.end(), src_len)
    } else {
        pos_to_gci_end_byte(file, imp.path.end(), src_len)
    };

    (start, end, name)
}

// ---- assign / reconstruct --------------------------------------------------

/// The `(start, end)` of the imports of each section, in section order.
struct Grouped {
    sections: Vec<(String, Vec<(usize, usize)>)>,
    /// See [`tied_import`].
    tie: Option<String>,
}

fn assign_sections(
    imports: &[GciImport],
    sections: &[Section],
) -> Result<Grouped, AstFormatError> {
    // Preserve section order; map key → list of (start,end) blocks.
    let mut result: Vec<(String, Vec<(usize, usize)>)> =
        sections.iter().map(|s| (s.key(), Vec::new())).collect();

    for d in imports {
        let mut best_idx: Option<usize> = None;
        let mut best_spec = Specificity::Mismatch;
        for (i, section) in sections.iter().enumerate() {
            let spec = section.match_specificity(d);
            if spec != Specificity::Mismatch && spec.equal(best_spec) {
                // `format.Format` answers `nil, nil`: no section holds
                // anything, and the import block comes out empty.
                result.iter_mut().for_each(|(_, blocks)| blocks.clear());
                return Ok(Grouped { sections: result, tie: Some(d.path.clone()) });
            }
            if spec.is_more_specific(best_spec) {
                best_spec = spec;
                best_idx = Some(i);
            }
        }
        let Some(idx) = best_idx else {
            return Err(io_err(format!(
                "no matching section for import {}",
                d.path
            )));
        };
        result[idx].1.push((d.start, d.end));
    }
    Ok(Grouped { sections: result, tie: None })
}

/// The import that two sections match equally well, if `src` has one: gci
/// deletes every import of such a file. `[default]` is enough for it, which
/// golangci-lint reads as `[default, default]`.
pub(crate) fn tied_import(src: &[u8], opts: &NativeOptions) -> Option<String> {
    let sections = resolve_sections(opts).ok()?;
    let parsed = parse_imports(src, &opts.filename, PARSER_MODE).ok()??;
    if parsed.imports.len() <= 1 {
        return None;
    }
    assign_sections(&parsed.imports, &sections).ok()?.tie
}

fn reconstruct(
    src: &[u8],
    parsed: &ParsedImports,
    _sections: &[Section],
    grouped: &[(String, Vec<(usize, usize)>)],
) -> Vec<u8> {
    let mut body: Vec<u8> = Vec::new();

    for (_key, blocks) in grouped {
        if blocks.is_empty() {
            continue;
        }
        if !body.is_empty() {
            body.push(b'\n');
        }
        for &(start, end) in blocks {
            // Indent every spec, the first one included. gofmt re-indents the
            // block either way, so this does not change gci's output — but it
            // is what lets the caller notice that the reconstruction *is* the
            // source and skip the reparse (PERF_TASKS_V8 §V8-2). Leaving the
            // first spec at column 0 made `dist == src` impossible for every
            // file in the corpus.
            body.push(b'\t');
            let end = end.min(src.len());
            let start = start.min(end);
            body.extend_from_slice(&src[start..end]);
        }
    }

    let mut head = src[..parsed.head_end.min(src.len())].to_vec();
    if parsed.c_start != 0 {
        let cs = parsed.c_start.min(src.len());
        let ce = parsed.c_end.min(src.len()).max(cs);
        head.extend_from_slice(&src[cs..ce]);
        head.push(b'\n');
    }
    head.extend_from_slice(b"import (");
    head.push(b'\n');

    body.push(b')');
    body.push(b'\n');

    let tail_start = parsed.tail_start.min(src.len());
    let tail = &src[tail_start..];

    let mut dist = Vec::with_capacity(head.len() + body.len() + tail.len());
    dist.extend_from_slice(&head);
    dist.extend_from_slice(&body);
    dist.extend_from_slice(tail);
    dist
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Measured on golangci-lint 2.16.0, but for the raw string, which its
    /// `go` rejects.
    #[test]
    fn module_path_of_every_spelling() {
        for (go_mod, want) in [
            ("module ex.com/a\n\ngo 1.26\n", Some("ex.com/a")),
            ("// c\n\tmodule\tex.com/a // c\n", Some("ex.com/a")),
            ("module \"ex.com/a\"\n", Some("ex.com/a")),
            ("module (\n\tex.com/a\n)\n", Some("ex.com/a")),
            ("module `ex.com/a`\n", Some("ex.com/a")),
            ("modules ex.com/a\ngo 1.26\n", None),
            ("", None),
        ] {
            assert_eq!(module_path(go_mod).as_deref(), want, "{go_mod:?}");
        }
    }

    #[test]
    fn localmodule_is_the_given_module_and_what_is_below_it() {
        let src = b"package p\n\nimport (\n\t\"ex.com/a\"\n\t\"ex.com/a/x\"\n\t\"ex.com/ab\"\n)\n";
        let opts = NativeOptions {
            gci_sections: vec!["standard".into(), "default".into(), "localmodule".into()],
            gci_local_module: Some("ex.com/a".into()),
            ..Default::default()
        };
        let out = String::from_utf8(format(src, &opts).unwrap()).unwrap();
        let want = "import (\n\t\"ex.com/ab\"\n\n\t\"ex.com/a\"\n\t\"ex.com/a/x\"\n)\n";
        assert!(out.ends_with(want), "{out}");
    }

    fn opts(sections: &[&str]) -> NativeOptions {
        NativeOptions {
            gci_sections: sections.iter().map(|s| s.to_string()).collect(),
            filename: "p.go".into(),
            ..Default::default()
        }
    }

    #[test]
    fn shared_with_gofumpt_matches_separate_paths() {
        let src = br#"package p

import (
	"github.com/foo/bar"
	"fmt"
)

func f( a int ) {
	fmt.Println(a)
	_ = bar.X
}
"#;
        let gci_opts = opts(&["standard", "default"]);
        let fumpt_opts = NativeOptions {
            filename: "p.go".into(),
            extra_rules: false,
            match_golangci: true,
            ..Default::default()
        };
        let gci_alone = format(src, &gci_opts).unwrap();
        let fumpt_alone = super::super::gofumpt::format(src, &fumpt_opts).unwrap();
        let shared = super::super::format_shared(src, "p.go", Some(&gci_opts), Some(&fumpt_opts), None)
            .unwrap();
        assert_eq!(shared.gci.unwrap(), gci_alone);
        assert_eq!(shared.gofumpt.unwrap(), fumpt_alone);
        // Sanity: at least one formatter rewrites this fixture.
        assert!(gci_alone != src || fumpt_alone != src);
    }

    #[test]
    fn sorts_stdlib_before_third_party() {
        let src = br#"package p

import (
	"github.com/foo/bar"
	"fmt"
)

func f() {
	fmt.Println()
	_ = bar.X
}
"#;
        let out = format(src, &opts(&["standard", "default"])).unwrap();
        let s = String::from_utf8(out).unwrap();
        let fmt_pos = s.find("\"fmt\"").unwrap();
        let bar_pos = s.find("\"github.com/foo/bar\"").unwrap();
        assert!(fmt_pos < bar_pos, "got:\n{s}");
        assert!(
            s.contains("\"fmt\"\n\n\t\"github.com/foo/bar\""),
            "got:\n{s}"
        );
    }

    #[test]
    fn prefix_section_groups_local() {
        let src = br#"package p

import (
	"github.com/org/project/pkg"
	"github.com/foo/bar"
	"fmt"
)

func f() {}
"#;
        let out = format(
            src,
            &opts(&[
                "standard",
                "default",
                "prefix(github.com/org/project)",
            ]),
        )
        .unwrap();
        let s = String::from_utf8(out).unwrap();
        let fmt_pos = s.find("\"fmt\"").unwrap();
        let bar_pos = s.find("\"github.com/foo/bar\"").unwrap();
        let pkg_pos = s.find("\"github.com/org/project/pkg\"").unwrap();
        assert!(fmt_pos < bar_pos && bar_pos < pkg_pos, "got:\n{s}");
    }

    /// gci returns these byte for byte; golangci-lint formats them anyway.
    #[test]
    fn at_most_one_import_is_still_gofmted() {
        for (src, want) in [
            ("package p\n\nfunc f() { println( ) }\n", "package p\n\nfunc f() { println() }\n"),
            ("package p\n\nimport \"os\"\n\nvar _ =  os.Args\n", "package p\n\nimport \"os\"\n\nvar _ = os.Args\n"),
        ] {
            let o = opts(&["standard", "default"]);
            assert_eq!(String::from_utf8(format(src.as_bytes(), &o).unwrap()).unwrap(), want);
            let shared = crate::native::format_shared(
                src.as_bytes(),
                "a.go",
                Some(&o),
                Some(&NativeOptions::default()),
                None,
            )
            .unwrap();
            assert_eq!(String::from_utf8(shared.gci.unwrap()).unwrap(), want);
        }
    }

    #[test]
    fn single_import_unchanged() {
        let src = b"package p\n\nimport \"fmt\"\n\nfunc f() { fmt.Println() }\n";
        let out = format(src, &opts(&["standard", "default"])).unwrap();
        assert_eq!(out, src);
    }
}
