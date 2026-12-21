//! ST1021 — documentation of an exported type should start with the type's name.
//!
//! Port of `honnef.co/go/tools/stylecheck/st1021`. Non-default in upstream.
//! Reads the declaration docs off [`crate::doc_reparse`] because load uses `Mode::NONE`.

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
            if gen.tok != Some(Token::TYPE) {
                continue;
            }
            for spec in &gen.specs {
                let Spec::TypeSpec(ts) = spec else {
                    continue;
                };
                if !is_exported(&ts.name.name) {
                    continue;
                }

                let (doc, text) = if let Some(doc) = &ts.doc {
                    match doc_text(doc) {
                        Some(t) => (doc, t),
                        None => continue,
                    }
                } else {
                    if gen.specs.len() != 1 {
                        continue;
                    }
                    if gen.lparen.is_valid() {
                        continue;
                    }
                    let Some(doc) = &gen.doc else {
                        continue;
                    };
                    match doc_text(doc) {
                        Some(t) => (doc, t),
                        None => continue,
                    }
                };

                let name = ts.name.name.as_str();
                if text.starts_with(&format!("{name} ")) {
                    continue;
                }

                let mut s = text.as_str();
                for article in ["A ", "An ", "The "] {
                    if let Some(rest) = s.strip_prefix(article) {
                        s = rest;
                        break;
                    }
                }
                if s.starts_with(&format!("{name} ")) {
                    continue;
                }

                let Some(mapped) = shared.map_pos(pass, i, doc.pos()) else {
                    continue;
                };
                pending.push((
                    mapped,
                    format!(
                        "comment on exported type {name} should be of the form \"{name} ...\" (with optional leading article)"
                    ),
                ));
            }
        }
    }

    for (pos, message) in pending {
        pass.report_unless_generated(pos, message);
    }
    Ok(None)
}

fn st1021_analyzer_impl() -> Analyzer {
    Analyzer {
        name: "ST1021",
        doc: "the documentation of an exported type should start with the type's name",
        url: "https://staticcheck.dev/docs/checks/#ST1021",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![doc_reparse::analyzer()],
        fact_types: vec![],
    }
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(st1021_analyzer_impl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guff_analysis::validate;

    #[test]
    fn st1021_validates() {
        assert!(validate(&[analyzer()]).is_ok());
    }
}
