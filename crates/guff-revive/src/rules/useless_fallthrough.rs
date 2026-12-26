//! `useless-fallthrough` — warn on redundant `fallthrough` in switch cases.
//!
//! Port of revive v1.17.1 `rule/useless_fallthrough.go`. Only function
//! declarations are walked, and a switch with a tag is a dead end for the
//! walker except for the clauses it reports.

use std::collections::HashSet;

use guff::ast::{BranchStmt, Decl, File, Stmt, SwitchStmt};
use guff::commentmap::new_comment_map;
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;
use crate::util::{map_reparsed_pos, reparse_with_comments};

pub struct Checker<'a> {
    pass: &'a Pass<'a>,
    failures: Vec<Failure>,
}

impl<'a> Checker<'a> {
    pub fn new(pass: &'a Pass<'a>) -> Self {
        Self {
            pass,
            failures: Vec::new(),
        }
    }

    pub fn on_file(&mut self, index: usize, file: &File) {
        let mut found = Vec::new();
        for decl in &file.decls {
            let Decl::FuncDecl(f) = decl else {
                continue;
            };
            if let Some(body) = &f.body {
                collect(NodeRef::BlockStmt(body), &mut found);
            }
        }
        if found.is_empty() {
            return;
        }
        // Only a file with a finding pays for the comments.
        let commented = commented_branches(self.pass, index);
        for (pos, end) in found {
            self.failures.push(Failure {
                rule: "useless-fallthrough",
                pos,
                end: Some(end),
                // Someone wrote down why it is there: below golangci's
                // default confidence.
                confidence: commented.contains(&pos).then_some(0.5),
                message: r#"this "fallthrough" can be removed by consolidating this case clause with the next one"#.into(),
                ..Failure::default()
            });
        }
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut c = Checker::new(pass);
    for (index, file) in pass.files().iter().enumerate() {
        c.on_file(index, file);
    }
    c.into_failures()
}

fn collect(node: NodeRef<'_>, found: &mut Vec<(u32, u32)>) {
    walk::inspect(node, |n| match n {
        Some(NodeRef::SwitchStmt(sw)) if sw.tag.is_some() => {
            check_switch(sw, found);
            false
        }
        _ => true,
    });
}

fn check_switch(sw: &SwitchStmt, found: &mut Vec<(u32, u32)>) {
    for pair in sw.body.list.windows(2) {
        let [Stmt::CaseClause(case), Stmt::CaseClause(next)] = pair else {
            continue;
        };
        let [stmt @ Stmt::BranchStmt(BranchStmt {
            tok: Token::FALLTHROUGH,
            ..
        })] = case.body.as_slice()
        else {
            continue;
        };
        // `default:` next is a valid pattern.
        if next.list.is_empty() {
            continue;
        }
        found.push((stmt.pos().0 as u32, stmt.end().0 as u32));
        collect(NodeRef::CaseClause(case), found);
    }
}

/// The branch statements `ast.NewCommentMap` attaches a comment to.
fn commented_branches(pass: &Pass<'_>, index: usize) -> HashSet<u32> {
    let mut out = HashSet::new();
    let (Some(path), Some(file)) = (pass.pkg().compiled_go_files.get(index), pass.files().get(index)) else {
        return out;
    };
    let cached = pass.pkg().source_files.get(index).map(|b| &b[..]);
    let Some(reparsed) = reparse_with_comments(path, cached) else {
        return out;
    };
    let map = new_comment_map(
        &reparsed.fset,
        NodeRef::File(&reparsed.file),
        &reparsed.file.comments,
    );
    for (node, _) in map.iter() {
        if let NodeRef::BranchStmt(b) = node {
            out.extend(map_reparsed_pos(pass, file, &reparsed.fset, b.tok_pos.0));
        }
    }
    out
}
