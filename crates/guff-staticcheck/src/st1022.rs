//! ST1022 — documentation of an exported variable or constant should start with its name.
//!
//! Port of `honnef.co/go/tools/stylecheck/st1022`. Non-default in upstream.
//! Reads the declaration docs off [`crate::doc_reparse`] because load uses `Mode::NONE`.
//! Only package-level decls are checked (does not descend into functions).

use std::sync::OnceLock;

use guff::ast::{CommentGroup, Decl, Spec};
use guff::token::Token;
use crate::doc_reparse;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};

fn is_exported(name: &str) -> bool {
    name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

fn doc_text(doc: &CommentGroup) -> Option<String> {
    let text = doc.text().trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let mut pending: Vec<(u32, String)> = Vec::new();
    let shared = doc_reparse::result(pass)?;

    for (i, re) in shared.files.iter().enumerate() {
        let Some(re) = re else {
            continue;
        };
        let parsed = &re.file;

        for decl in &parsed.decls {
            let Decl::GenDecl(gen) = decl else {
                continue;
            };
            if gen.tok != Some(Token::VAR) && gen.tok != Some(Token::CONST) {
                continue;
            }
            // Parenthesized or multi-name specs: don't guess intention.
            if gen.lparen.is_valid() {
                continue;
            }
            if gen.specs.len() != 1 {
                continue;
            }
            let Spec::ValueSpec(vs) = &gen.specs[0] else {
                continue;
            };
            if vs.names.len() != 1 {
                continue;
            }
            let name = vs.names[0].name.as_str();
            if !is_exported(name) {
                continue;
            }
            let Some(doc) = &gen.doc else {
                continue;
            };
            let Some(text) = doc_text(doc) else {
                continue;
            };
            let prefix = format!("{name} ");
            if text.starts_with(&prefix) {
                continue;
            }

            let kind = if gen.tok == Some(Token::CONST) {
                "const"
            } else {
                "var"
            };
            let Some(mapped) = shared.map_pos(pass, i, doc.pos()) else {
                continue;
            };
            pending.push((
                mapped,
                format!(
                    "comment on exported {kind} {name} should be of the form \"{prefix}...\""
                ),
            ));
        }
    }

    for (pos, message) in pending {
        pass.report_unless_generated(pos, message);
    }
    Ok(None)
}

fn st1022_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "ST1022",
        doc: "the documentation of an exported variable or constant should start with variable's name",
        url: "https://staticcheck.dev/docs/checks/#ST1022",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![doc_reparse::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(st1022_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn st1022_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
