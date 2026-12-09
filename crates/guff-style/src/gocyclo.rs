//! Port of [`github.com/fzipp/gocyclo`](https://github.com/fzipp/gocyclo)
//! (golangci-lint wrapper in `pkg/golinters/gocyclo`).
//!
//! Default matches golangci-lint: `min-complexity=30`.
//!
//! `//gocyclo:ignore` in a declaration's doc comment drops the function from
//! the stats (upstream `directives.go`).

use std::collections::HashSet;
use std::sync::OnceLock;

use guff::ast::{CommentGroup, Decl, Expr, File, FuncDecl, Spec};
use guff_analysis::comments::{file_source_contains, reparse_with_comments};
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};

use crate::options::GocycloOptions;

fn recv_string(expr: &Expr) -> String {
    match expr {
        Expr::Ident(id) => id.name.clone(),
        Expr::StarExpr(s) => format!("*{}", recv_string(&s.x)),
        Expr::IndexExpr(i) => recv_string(&i.x),
        Expr::IndexListExpr(i) => recv_string(&i.x),
        _ => "BADRECV".into(),
    }
}

fn func_name(fn_: &FuncDecl) -> String {
    if let Some(recv) = &fn_.recv {
        if let Some(field) = recv.list.first() {
            if let Some(ty) = &field.ty {
                return format!("({}).{}", recv_string(ty), fn_.name.name);
            }
        }
    }
    fn_.name.name.clone()
}

/// Upstream `parseDirectives(doc).HasIgnore()`: a comment whose text starts
/// with `//gocyclo:` (no space) and whose remainder, `strings.TrimSpace`d, is
/// exactly `ignore`.
fn has_ignore_directive(doc: Option<&CommentGroup>) -> bool {
    doc.is_some_and(|doc| {
        doc.list.iter().any(|c| {
            c.text
                .strip_prefix("//gocyclo:")
                .is_some_and(|rest| rest.trim() == "ignore")
        })
    })
}

/// Declarations whose doc carries the directive, keyed by the analysis
/// position of the FuncDecl's `func` keyword / the GenDecl's token. The
/// analysis AST has no comments, so a file that mentions `//gocyclo:` at all
/// is reparsed with them (as `gocognit` does).
///
/// The raw-byte guard misses a `\r` inside the prefix (`//gocy\rclo:ignore`),
/// which Go's scanner strips from `//` comments; gocognit shares the hole.
fn ignored_decls(pass: &Pass<'_>, file: &File) -> HashSet<i64> {
    let mut out = HashSet::new();
    if !file_source_contains(pass, file, b"//gocyclo:") {
        return out;
    }
    let Some(r) = reparse_with_comments(pass, file) else {
        return out;
    };
    for decl in &r.file.decls {
        let (doc, pos) = match decl {
            Decl::FuncDecl(f) => (f.doc.as_ref(), f.ty.pos()),
            Decl::GenDecl(g) => (g.doc.as_ref(), g.tok_pos),
            _ => continue,
        };
        if has_ignore_directive(doc) {
            out.insert(r.rebase(pos).0);
        }
    }
    out
}

fn complexity(root: NodeRef<'_>) -> usize {
    let mut complexity = 1usize;
    walk::inspect(root, |n| {
        let Some(n) = n else {
            return true;
        };
        match n {
            NodeRef::IfStmt(_) | NodeRef::ForStmt(_) | NodeRef::RangeStmt(_) => {
                complexity += 1;
            }
            NodeRef::CaseClause(c) if !c.list.is_empty() => {
                complexity += 1;
            }
            NodeRef::CommClause(c) if c.comm.is_some() => {
                complexity += 1;
            }
            NodeRef::BinaryExpr(b) if b.op == Token::LAND || b.op == Token::LOR => {
                complexity += 1;
            }
            _ => {}
        }
        true
    });
    complexity
}

fn report_if_high(
    name: &str,
    pos: u32,
    root: NodeRef<'_>,
    min_complexity: usize,
    pending: &mut Vec<(u32, String)>,
) {
    let c = complexity(root);
    if c > min_complexity {
        pending.push((
            pos,
            format!(
                "cyclomatic complexity {c} of func {} is high (> {min_complexity})",
                guff_analysis::golinters::format_code(name)
            ),
        ));
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "gocyclo requires inspect analyzer".to_string())?;

    let options = pass
        .settings::<GocycloOptions>("gocyclo")
        .copied()
        .unwrap_or_default();
    let min_complexity = options.min_complexity;

    let mut pending = Vec::new();
    for file in pass.files() {
        let ignored = ignored_decls(pass, file);
        for decl in &file.decls {
            match decl {
                Decl::FuncDecl(f) => {
                    if ignored.contains(&f.ty.pos().0) {
                        continue;
                    }
                    report_if_high(
                        &func_name(f),
                        // `addStatIfNotIgnored(decl, …)` records `node.Pos()`.
                        f.ty.pos().0 as u32,
                        NodeRef::FuncDecl(f),
                        min_complexity,
                        &mut pending,
                    );
                }
                Decl::GenDecl(g) => {
                    // Upstream passes `decl.Doc` — the GenDecl's, never the
                    // spec's — for every literal in the declaration, so a
                    // directive on a spec inside `var ( … )` does nothing.
                    if ignored.contains(&g.tok_pos.0) {
                        continue;
                    }
                    for spec in &g.specs {
                        let Spec::ValueSpec(vs) = spec else {
                            continue;
                        };
                        for value in &vs.values {
                            let Expr::FuncLit(lit) = value else {
                                continue;
                            };
                            let name = vs
                                .names
                                .first()
                                .map(|n| n.name.as_str())
                                .unwrap_or("<func lit>");
                            // The *name* comes from the ValueSpec, but the
                            // position does not: upstream passes the FuncLit as
                            // `node` and records `node.Pos()`.
                            let pos = lit.ty.pos().0 as u32;
                            report_if_high(name, pos, NodeRef::FuncLit(lit), min_complexity, &mut pending);
                        }
                    }
                }
                _ => {}
            }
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
        name: "gocyclo",
        doc: "computes and checks the cyclomatic complexity of functions",
        url: "https://github.com/fzipp/gocyclo",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}
