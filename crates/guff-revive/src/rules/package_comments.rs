//! `package-comments` — package comments should exist and follow conventions.
//!
//! Load uses `Mode::NONE` (no `PARSE_COMMENTS`), so `File.doc` is empty on the
//! type-checked AST. Re-parse with comments (same pattern as `blank-imports`)
//! and match upstream revive: a comment above the package clause of *any* file
//! silences the missing-comment warning for the whole package.

use std::sync::Arc;

use guff::ast::{CommentGroup, File};
use guff::position::FileSet;
use guff_analysis::Pass;

use crate::failure::Failure;
use crate::util::Reparsed;
use crate::util::reparse_decls_with_comments;

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let paths = &pass.pkg().compiled_go_files;
    let mut files: Vec<(usize, Arc<Reparsed>)> = Vec::new();
    let mut tests = Vec::new();
    for (i, report) in pass.files().iter().enumerate() {
        let Some(path) = paths.get(i) else {
            continue;
        };
        // `lintPackage` drops generated files before building the package, so
        // a generated file neither carries the package comment nor is the
        // file the missing one is reported on (golangci-lint then filters the
        // generated file's findings, and the report would be lost with them).
        if crate::typecheck::file_is_generated(pass, i, &path.to_string_lossy()) {
            continue;
        }
        if path.to_string_lossy().ends_with("_test.go") {
            tests.push(i);
            continue;
        }
        // Only `File.doc` and the comments before the package clause are read,
        // so the reparse may skip function bodies (PERF_TASKS_V9 §V9-51).
        match reparse_decls_with_comments(path, pass.pkg().source_bytes(i)) {
            Some(rp) => files.push((i, rp)),
            // Fall back to the type-checked AST (docs likely missing).
            None => files.push((
                i,
                Arc::new(Reparsed {
                    fset: Arc::clone(pass.fset()),
                    file: report.clone(),
                }),
            )),
        }
    }
    if files.is_empty() {
        return Vec::new();
    }

    let pkg_name = &pass.pkg().name;
    let prefix = format!("Package {pkg_name} ");
    let mut failures = Vec::new();

    // Detached / form checks are per-file (upstream walks each file).
    let mut reached_missing_check = false;
    for (fi, rp) in &files {
        reached_missing_check |= check_file_shape(
            pass,
            *fi,
            &rp.file,
            &rp.fset,
            pkg_name,
            &prefix,
            &mut failures,
        );
    }

    // Missing package comment: once per package, and only if **no file has a
    // doc at all**. Upstream's `checkPackageComment` tests `file.AST.Doc !=
    // nil`, not whether the doc says anything: a comment group that holds only
    // directives still silences the package, even though `isEmptyDoc` — which
    // reads `Doc.Text()`, and `go/ast` drops directives from that — calls it
    // empty a few lines earlier. datadog-agent's `cmd/cluster-agent/klog.go`
    // carries `//nolint:revive // TODO(CINT) Fix revive linter` right above its
    // `package main`, and that alone is why upstream says nothing about the
    // package's missing comment.
    //
    // And only if some file asked: upstream calls `checkPackageComment` from a
    // file whose doc is empty, after the detached check has already returned
    // for a file that has a detached comment. A package whose only file has a
    // detached comment gets that one finding, not a second "missing".
    if !reached_missing_check || files.iter().any(|(_, rp)| rp.file.doc.is_some()) {
        return failures;
    }

    // `Pkg.Files()` holds the test files too: a doc on one of them silences the
    // package, and one of them can be the file reported.
    let mut all = files;
    for &i in &tests {
        let path = &paths[i];
        if let Some(rp) = reparse_decls_with_comments(path, pass.pkg().source_bytes(i)) {
            if rp.file.doc.is_some() {
                return failures;
            }
            all.push((i, rp));
        }
    }
    // Upstream means to prefer `doc.go` and `$package.go`, but it compares
    // those with the names golangci-lint passes, which are full paths. What is
    // left is the smallest path.
    let Some((fi, rp)) = all.iter().min_by_key(|(i, _)| paths[*i].as_os_str()) else {
        return failures;
    };
    let report = &pass.files()[*fi];
    failures.push(Failure {
        rule: "package-comments",
        // Upstream reports the whole package clause (`file.AST.Name` is wrapped in
        // a failure whose node is the file), which lands on the `package` keyword,
        // not on the package name.
        pos: remap_pos(pass, report, &rp.fset, rp.file.package.0 as u32),
        message: "should have a package comment".into(),
        end: Some(remap_pos(pass, report, &rp.fset, rp.file.name.end().0 as u32)),
        ..Failure::default()
    });
    failures
}

fn check_file_shape(
    pass: &Pass<'_>,
    fi: usize,
    file: &File,
    comments_fset: &FileSet,
    pkg_name: &str,
    prefix: &str,
    failures: &mut Vec<Failure>,
) -> bool {
    let report = &pass.files()[fi];

    if let Some(detached) = detached_package_comment(file, comments_fset, prefix) {
        failures.push(Failure {
            rule: "package-comments",
            pos: remap_pos(pass, report, comments_fset, detached),
            message: "package comment is detached; there should be no blank lines between it and the package statement".into(),
            ..Failure::default()
        });
        return false;
    }

    if is_empty_doc(file.doc.as_ref()) {
        // Missing comment is handled package-wide in `apply`.
        return true;
    }

    let text = file.doc.as_ref().map(|d| d.text()).unwrap_or_default();
    // (`isDirectiveComment(s)` never holds: `Text()` has dropped directives and
    // comment markers.)
    if pkg_name != "main" && !text.starts_with(prefix) {
        let (pos, end) = match file.doc.as_ref() {
            Some(d) => (d.pos().0 as u32, d.end().0 as u32),
            None => (file.package.0 as u32, file.package.0 as u32),
        };
        failures.push(Failure {
            rule: "package-comments",
            pos: remap_pos(pass, report, comments_fset, pos),
            message: format!(r#"package comment should be of the form "{prefix}...""#),
            end: Some(remap_pos(pass, report, comments_fset, end)),
            ..Failure::default()
        });
    }
    false
}


/// The pass position of `pos`, a position in the reparse `comments_fset`: by
/// byte offset, the only coordinate the two parses share (a line would be the
/// `//line`-adjusted one, which lands elsewhere in a file whose directives
/// move it — the `//line gen.y:1` ahead of a package clause shifts every line).
fn remap_pos(pass: &Pass<'_>, report: &File, comments_fset: &FileSet, pos: u32) -> u32 {
    // When comments_fset is the package FileSet, positions already match.
    if std::ptr::eq(comments_fset as *const FileSet, pass.fset().as_ref() as *const FileSet) {
        return pos;
    }
    crate::util::map_reparsed_pos(pass, report, comments_fset, i64::from(pos)).unwrap_or(pos)
}

fn is_empty_doc(doc: Option<&CommentGroup>) -> bool {
    doc.is_none_or(|d| d.text().trim().is_empty())
}

fn detached_package_comment(file: &File, fset: &FileSet, prefix: &str) -> Option<u32> {
    let mut last_before_pkg: Option<&CommentGroup> = None;
    for cg in &file.comments {
        if cg.pos().0 > file.package.0 {
            break;
        }
        last_before_pkg = Some(cg);
    }
    let cg = last_before_pkg?;
    if !cg.text().starts_with(prefix) {
        return None;
    }
    // revive v1.17.0 `commentGroupEndLine`: the last comment's first line plus
    // the newlines in its text. Not `cg.end()`: the scanner strips carriage
    // returns from comment text, so on CRLF sources `End()` falls short of a
    // block comment's real end (go.dev/issue/41197, revive issue 607).
    let last = cg.list.last()?;
    let end_line =
        fset.position(last.slash).line as usize + last.text.matches('\n').count();
    let pkg_line = fset.position(file.package).line as usize;
    if end_line + 1 < pkg_line {
        // Upstream anchors at `{Line: endLine + 1, Column: 1}`: the first of
        // the blank lines between the doc and the package statement.
        let ft = fset.file(file.pos())?;
        // The position has no offset, and golangci-lint takes one from a
        // `//line` file's name back to this file by offset: its start.
        if fset.position(file.package).filename != ft.name() {
            return Some(ft.pos(0).0 as u32);
        }
        let end_line = ft.line_for(last.slash, false) as usize + last.text.matches('\n').count();
        Some(ft.line_start(end_line + 1).0 as u32)
    } else {
        None
    }
}
