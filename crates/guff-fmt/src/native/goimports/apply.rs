//! What goimports does to the tree once it knows its fixes: port of `apply`
//! (`x/tools/internal/imports/fix.go`), `AddNamedImport` / `DeleteNamedImport`
//! / `Imports` (`x/tools/go/ast/astutil/imports.go`), `sortimports.go` and
//! `formatFile` / `addImportSpaces` (`imports.go`), all v0.53.0.
//!
//! Upstream moves import specs by giving them other positions, and removes
//! lines from the file's line table so that go/printer leaves no gap. The
//! comments follow only as far as their own positions are moved, so where one
//! ends up is decided by the arithmetic below, not by a layout rule. Keep it
//! literal.
//!
//! Two differences of representation: a spec's `doc` and `comment` are copies
//! here, not the groups in `File::comments`, so a group is identified by its
//! position (nothing moves a comment before the lookups that need it) and the
//! copies go stale once `sort_specs` has moved the originals (nothing reads
//! their positions after that, and the printer reads `File::comments`).

use std::cmp::Ordering;
use std::sync::Arc;

use guff::ast::{BasicLit, CommentGroup, Decl, File, GenDecl, Ident, ImportSpec, Spec};
use guff::directive::unquote;
use guff::format::{self as go_format, FormatError as AstFormatError};
use guff::gosort::sort_func;
use guff::printer::{Config, PrintNode, TAB_INDENT, USE_SPACES};
use guff::token::Token;
use guff::{FileSet, Pos, NO_POS};

use super::{import_group, ImportFix, ImportFixType};

/// `apply` followed by `formatFile`. `file` must be a parse of the source with
/// comments, registered in `fset`; both are modified.
pub(super) fn apply_and_format(
    fset: &Arc<FileSet>,
    file: &mut File,
    fixes: &[ImportFix],
    local: &str,
) -> Result<Vec<u8>, AstFormatError> {
    let Some(tok_file) = fset.file(file.package) else {
        return Err(super::io_err("missing file in FileSet".into()));
    };
    apply(fset, &tok_file, file, fixes);
    merge_imports(file);
    sort_imports(local, &tok_file, file);
    let spaces_before = spaces_before(fset, file, local);

    // `format.Source`, unlike this print, also normalizes number literals.
    let config = Config { mode: USE_SPACES | TAB_INDENT, tabwidth: 8, indent: 0 };
    let mut out = Vec::new();
    config.fprint(&mut out, fset, PrintNode::File(file))?;
    if !spaces_before.is_empty() {
        out = add_import_spaces(&out, &spaces_before);
    }
    go_format::source(&out)
}

/// Whether [`apply_and_format`] without fixes could print anything but
/// `gofmt(src)`: false when it would find nothing to merge, move or separate,
/// no duplicate, and no comment it would move or move away from.
pub(super) fn imports_need_work(fset: &FileSet, file: &File, local: &str) -> bool {
    let decls: Vec<&GenDecl> = import_decls(file).collect();
    if decls.is_empty() {
        return false;
    }
    let Some(tok_file) = fset.file(file.package) else {
        return true;
    };
    if decls.iter().any(|g| g.specs.is_empty())
        || decls.iter().filter(|g| !decl_imports(g, "C")).nth(1).is_some()
        || !spaces_before(fset, file, local).is_empty()
    {
        return true;
    }
    decls.iter().filter(|g| g.lparen.is_valid()).any(|g| {
        let gap = g.specs.last().is_some_and(|last| {
            tok_file.line_for(g.rparen, false) > tok_file.line_for(last.pos(), false) + 1
        });
        gap || runs(&tok_file, &g.specs).into_iter().any(|(i, j)| {
            let run = &g.specs[i..j];
            if run.len() < 2 {
                return false;
            }
            // Even a sorted run ends up on its first line. The comments up to
            // the end of its last line are moved, maybe one behind the paren;
            // and one on the next line is then two or more lines away, which
            // prints as a blank line. Lines are adjusted by `//line`, so that a
            // comment within the run can have any.
            let last_end = run[run.len() - 1].end();
            let last_line = tok_file.line(last_end);
            run.windows(2).any(|w| {
                cmp_spec(local, import_spec(&w[0]), import_spec(&w[1])) != Ordering::Less
            }) || file.comments.iter().any(|c| {
                let line = tok_file.line(c.pos());
                run[0].pos() <= c.pos()
                    && (c.pos() < last_end
                        || line <= last_line
                        || c.pos() < g.rparen && line == last_line + 1)
            })
        })
    })
}

/// The file's leading `import` declarations. The parser accepts no others.
fn import_decls(file: &File) -> impl Iterator<Item = &GenDecl> {
    file.decls.iter().map_while(as_import)
}

fn as_import(d: &Decl) -> Option<&GenDecl> {
    match d {
        Decl::GenDecl(g) if g.tok == Some(Token::IMPORT) => Some(g),
        _ => None,
    }
}

fn as_import_mut(d: &mut Decl) -> Option<&mut GenDecl> {
    match d {
        Decl::GenDecl(g) if g.tok == Some(Token::IMPORT) => Some(g),
        _ => None,
    }
}

fn import_spec(s: &Spec) -> &ImportSpec {
    match s {
        Spec::ImportSpec(i) => i,
        _ => unreachable!("import declaration with another spec"),
    }
}

fn import_spec_mut(s: &mut Spec) -> &mut ImportSpec {
    match s {
        Spec::ImportSpec(i) => i,
        _ => unreachable!("import declaration with another spec"),
    }
}

fn import_path(s: &ImportSpec) -> String {
    unquote(&s.path.value).unwrap_or_default()
}

fn import_name(s: &ImportSpec) -> &str {
    s.name.as_ref().map_or("", |n| n.name.as_str())
}

fn import_comment(s: &ImportSpec) -> String {
    s.comment.as_ref().map(CommentGroup::text).unwrap_or_default()
}

fn decl_imports(gen: &GenDecl, path: &str) -> bool {
    gen.specs.iter().any(|s| import_path(import_spec(s)) == path)
}

/// `updateBasicLitPos`: the literal's end moves along with its start.
fn update_basic_lit_pos(lit: &mut BasicLit, pos: Pos) {
    let len = lit.end().0 - lit.pos().0;
    lit.value_pos = pos;
    lit.value_end = Pos(pos.0 + len);
}

/// `File.MergeLine`, or false where that panics. `//line` directives can put
/// upstream's (adjusted) line numbers outside the table, and goimports then
/// crashes or, in `sortSpecs`, loops forever.
fn merge_line(tok_file: &guff::File, line: i64) -> bool {
    let ok = line >= 1 && (line as usize) < tok_file.line_count();
    if ok {
        tok_file.merge_line(line as usize);
    }
    ok
}

// ---------------------------------------------------------------------------
// fix.go, astutil/imports.go

fn apply(fset: &FileSet, tok_file: &guff::File, f: &mut File, fixes: &[ImportFix]) {
    for fix in fixes {
        let (name, path) = (fix.stmt.name.as_str(), fix.stmt.import_path.as_str());
        match fix.fix_type {
            ImportFixType::DeleteImport => delete_named_import(fset, tok_file, f, name, path),
            ImportFixType::AddImport => add_named_import(tok_file, f, name, path),
            ImportFixType::SetImportName => {
                for spec in f.decls.iter_mut().map_while(as_import_mut).flat_map(|g| &mut g.specs) {
                    let pos = spec.pos();
                    let spec = import_spec_mut(spec);
                    if spec.path.value.trim_matches('"') == path {
                        spec.name = Some(ident(name, pos));
                    }
                }
            }
        }
    }
}

fn ident(name: &str, pos: Pos) -> Ident {
    Ident { name_pos: pos, name: name.to_string(), ..Default::default() }
}

fn add_named_import(tok_file: &guff::File, f: &mut File, name: &str, path: &str) {
    if import_decls(f)
        .flat_map(|g| &g.specs)
        .map(import_spec)
        .any(|s| import_name(s) == name && import_path(s) == path)
    {
        return;
    }

    // The import with the longest shared path prefix, and its declaration.
    let is_third_party = path.contains('.');
    let mut best_match = -1i64;
    let mut last_import = None;
    let mut imp_decl = None;
    let mut imp_index = None;
    for (i, gen) in f.decls.iter().map_while(as_import).enumerate() {
        last_import = Some(i);
        // Do not add to import "C": its doc comment is the cgo preamble.
        if decl_imports(gen, "C") {
            continue;
        }
        if gen.specs.is_empty() && best_match == -1 {
            imp_decl = Some(i);
        }
        let mut seen_third_party = false;
        for (j, spec) in gen.specs.iter().enumerate() {
            let p = import_path(import_spec(spec));
            let n = match_len(&p, path);
            if n > best_match || (best_match == 0 && !seen_third_party && is_third_party) {
                best_match = n;
                imp_decl = Some(i);
                imp_index = Some(j);
            }
            seen_third_party = seen_third_party || p.contains('.');
        }
    }

    let decl_index = imp_decl.unwrap_or_else(|| {
        let tok_pos = match last_import {
            Some(i) => f.decls[i].end(),
            None => {
                // After the package clause and the comment on its line.
                let mut pos = f.package;
                let pkg_line = tok_file.line(f.package);
                for c in &f.comments {
                    if tok_file.line(c.pos()) > pkg_line {
                        break;
                    }
                    // +2 for a blank line
                    pos = Pos(c.end().0 + 2);
                }
                pos
            }
        };
        let at = last_import.map_or(0, |i| i + 1);
        let gen = GenDecl { tok: Some(Token::IMPORT), tok_pos, ..Default::default() };
        f.decls.insert(at, Decl::GenDecl(gen));
        at
    });
    let gen = as_import_mut(&mut f.decls[decl_index]).expect("import declaration");

    let insert_at = imp_index.map_or(0, |j| j + 1);
    let pos = match insert_at.checked_sub(1).map(|j| &gen.specs[j]) {
        None => gen.tok_pos,
        // Behind the comment of the import it follows, or else in the same
        // place as that import, so that both are in one block.
        Some(prev) => match &import_spec(prev).comment {
            Some(c) => c.end(),
            None => prev.pos(),
        },
    };
    let mut lit = BasicLit {
        value_pos: NO_POS,
        value_end: NO_POS,
        kind: Some(Token::STRING),
        value: format!("\"{path}\""),
        id: 0,
    };
    update_basic_lit_pos(&mut lit, pos);
    gen.specs.insert(
        insert_at,
        Spec::ImportSpec(ImportSpec {
            doc: None,
            name: (!name.is_empty()).then(|| ident(name, pos)),
            path: lit,
            comment: None,
            end_pos: pos,
            id: 0,
        }),
    );

    if gen.specs.len() == 1 {
        gen.lparen = NO_POS;
    } else if !gen.lparen.is_valid() {
        gen.lparen = gen.specs[0].pos();
    }

    merge_imports(f);
}

/// `matchLen`: the number of path segments `x` and `y` share.
fn match_len(x: &str, y: &str) -> i64 {
    let shared = x.bytes().zip(y.bytes()).take_while(|(a, b)| a == b);
    shared.filter(|&(a, _)| a == b'/').count() as i64
}

fn delete_named_import(
    fset: &FileSet,
    tok_file: &guff::File,
    f: &mut File,
    name: &str,
    path: &str,
) {
    let line = |pos: Pos| fset.line_for(pos, true);
    let mut del_comments: Vec<Pos> = Vec::new();
    let mut i = 0;
    'decls: while i < f.decls.len() {
        let Some(gen) = as_import_mut(&mut f.decls[i]) else {
            i += 1;
            continue;
        };
        let mut j = 0;
        while j < gen.specs.len() {
            let spec = import_spec(&gen.specs[j]);
            if import_name(spec) != name || import_path(spec) != path {
                j += 1;
                continue;
            }
            let removed = gen.specs.remove(j);
            let removed_pos = removed.pos();
            let removed = import_spec(&removed);

            if gen.specs.is_empty() {
                f.decls.remove(i);
                continue 'decls;
            }
            // The comment on the line of `pos`, in front of it.
            let before = |pos: Pos| {
                f.comments.iter().find(|c| c.end() < pos && line(c.end()) == line(pos))
            };
            if gen.specs.len() == 1 {
                del_comments.extend(removed.doc.as_ref().map(CommentGroup::pos));
                del_comments.extend(removed.comment.as_ref().map(CommentGroup::pos));
                del_comments.extend(before(removed_pos).map(CommentGroup::pos));

                // Move the documentation right after the import decl.
                let first = import_spec(&gen.specs[0]);
                let (spec_pos, doc) = (gen.specs[0].pos(), first.doc.as_ref().map(|d| d.pos()));
                let close_up = |pos: Pos| {
                    while line(gen.tok_pos) + 1 < line(pos)
                        && merge_line(tok_file, line(gen.tok_pos))
                    {}
                };
                if let Some(doc) = doc {
                    close_up(doc);
                }
                if before(spec_pos).is_some() {
                    close_up(spec_pos);
                }
            }
            if j > 0 {
                let last_pos = import_spec(&gen.specs[j - 1]).path.value_pos;
                let last_line = fset.line_for(last_pos, false);
                let line = fset.line_for(removed.path.value_pos, false);
                // Close the hole, unless a blank line precedes it.
                if line - last_line <= 1 && gen.rparen.is_valid() {
                    merge_line(tok_file, line);
                }
            }
        }
        i += 1;
    }
    f.comments.retain(|c| !del_comments.contains(&c.pos()));
}

/// `astutil.Imports` and the loop over it in `formatFile`: the paths that need
/// a blank line in front, because the import before them, in the same block of
/// lines, is of another group.
fn spaces_before(fset: &FileSet, f: &File, local: &str) -> Vec<String> {
    let mut out = Vec::new();
    for gen in import_decls(f) {
        let mut last_line = 0;
        let mut last_group = -1;
        for spec in &gen.specs {
            let spec = import_spec(spec);
            let pos = spec.path.value_pos;
            let line = fset.line_for(pos, true);
            if last_line > 0 && pos.0 > 0 && line - last_line > 1 {
                last_group = -1;
            }
            let path = import_path(spec);
            let group = import_group(local, &path);
            if group != last_group && last_group != -1 {
                out.push(path);
            }
            last_group = group;
            last_line = line;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// sortimports.go

/// `mergeImports`: every import declaration goes into the first one, except
/// those that import "C".
fn merge_imports(f: &mut File) {
    let mut first: Option<usize> = None;
    let mut i = 0;
    while i < f.decls.len() {
        let Some(gen) = as_import(&f.decls[i]).filter(|g| !decl_imports(g, "C")) else {
            i += 1;
            continue;
        };
        let Some(first) = first else {
            first = Some(i);
            i += 1;
            continue;
        };
        let mut specs = gen.specs.clone();
        f.decls.remove(i);
        let into = as_import_mut(&mut f.decls[first]).expect("import declaration");
        into.lparen = into.tok_pos;
        for spec in &mut specs {
            update_basic_lit_pos(&mut import_spec_mut(spec).path, into.tok_pos);
        }
        into.specs.append(&mut specs);
    }
}

/// `sortImports`' runs of specs on successive lines, as index ranges.
fn runs(tok_file: &guff::File, specs: &[Spec]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    for j in 1..specs.len() {
        if tok_file.line(specs[j].pos()) > 1 + tok_file.line(specs[j - 1].end()) {
            out.push((i, j));
            i = j;
        }
    }
    out.push((i, specs.len()));
    out
}

fn sort_imports(local: &str, tok_file: &guff::File, f: &mut File) {
    let mut i = 0;
    while i < f.decls.len() {
        let Some(gen) = as_import_mut(&mut f.decls[i]) else {
            break;
        };
        i += 1;
        if gen.specs.is_empty() {
            // Upstream deletes from the slice it ranges over, so the
            // declaration that moves up is not looked at.
            f.decls.remove(i - 1);
            continue;
        }
        if !gen.lparen.is_valid() {
            continue;
        }

        // Upstream asks for the lines while sorting: a run that has been sorted
        // may have lost lines, which moves everything behind it by as many.
        let specs = std::mem::take(&mut gen.specs);
        let mut sorted = Vec::with_capacity(specs.len());
        let mut start = 0;
        for j in 1..=specs.len() {
            if j == specs.len()
                || tok_file.line(specs[j].pos()) > 1 + tok_file.line(specs[j - 1].end())
            {
                sorted.extend(sort_specs(local, tok_file, &mut f.comments, &specs[start..j]));
                start = j;
            }
        }
        gen.specs = sorted;

        // Deduping can leave a blank line before the rparen; clean that up.
        if let Some(last) = gen.specs.last() {
            let rparen_line = tok_file.line_for(gen.rparen, false);
            if rparen_line > tok_file.line_for(last.pos(), false) + 1 {
                merge_line(tok_file, rparen_line - 1);
            }
        }
    }
}

fn cmp_spec(local: &str, a: &ImportSpec, b: &ImportSpec) -> Ordering {
    let (a_path, b_path) = (import_path(a), import_path(b));
    import_group(local, &a_path)
        .cmp(&import_group(local, &b_path))
        .then_with(|| a_path.cmp(&b_path))
        .then_with(|| import_name(a).cmp(import_name(b)))
        .then_with(|| import_comment(a).cmp(&import_comment(b)))
}

/// `collapse`: whether `prev` may be removed, leaving only `next`.
fn collapse(prev: &ImportSpec, next: &ImportSpec) -> bool {
    import_path(prev) == import_path(next)
        && import_name(prev) == import_name(next)
        && prev.comment.is_none()
}

fn sort_specs(
    local: &str,
    tok_file: &guff::File,
    comments: &mut [CommentGroup],
    specs: &[Spec],
) -> Vec<Spec> {
    if specs.len() <= 1 {
        return specs.to_vec();
    }
    let mut pos: Vec<(Pos, Pos)> = specs.iter().map(|s| (s.pos(), s.end())).collect();

    // Any comment from the first spec to the final line counts.
    let last_line = tok_file.line(pos[pos.len() - 1].1);
    let mut cstart = comments.len();
    let mut cend = comments.len();
    for (i, g) in comments.iter().enumerate() {
        if g.pos() < pos[0].0 {
            continue;
        }
        cstart = cstart.min(i);
        if tok_file.line(g.end()) > last_line {
            cend = i;
            break;
        }
    }

    // Assign each comment to the import spec preceding it.
    let mut specs: Vec<(ImportSpec, Vec<usize>)> =
        specs.iter().map(|s| (import_spec(s).clone(), Vec::new())).collect();
    let mut spec_index = 0;
    for ci in cstart..cend {
        while spec_index + 1 < specs.len() && pos[spec_index + 1].0 <= comments[ci].pos() {
            spec_index += 1;
        }
        specs[spec_index].1.push(ci);
    }

    sort_func(&mut specs, |a, b| cmp_spec(local, &a.0, &b.0));

    // Dedup adjacent imports.
    let mut deduped = Vec::with_capacity(specs.len());
    let mut iter = specs.into_iter().peekable();
    while let Some(s) = iter.next() {
        match iter.peek() {
            Some(next) if collapse(&s.0, &next.0) => {
                let p = s.0.name.as_ref().map_or(s.0.path.value_pos, |n| n.name_pos);
                merge_line(tok_file, tok_file.line(p));
            }
            _ => deduped.push(s),
        }
    }

    // Fix up comment positions.
    let n = deduped.len();
    let mut out = Vec::with_capacity(n);
    for (i, (mut s, own)) in deduped.into_iter().enumerate() {
        let (start, end) = pos[i];
        if let Some(name) = &mut s.name {
            name.name_pos = start;
        }
        update_basic_lit_pos(&mut s.path, start);
        s.end_pos = end;
        let mut next_spec_pos = end;
        for ci in own {
            for c in &mut comments[ci].list {
                c.slash = end;
                next_spec_pos = c.end();
            }
        }
        if i + 1 < n {
            pos[i + 1] = (next_spec_pos, next_spec_pos);
        }
        out.push(Spec::ImportSpec(s));
    }
    sort_func(&mut comments[cstart..cend], |a, b| a.pos().cmp(&b.pos()));

    // The moved specs are on lines of their own again; put them all on the
    // first one's, so that no blank line is left between them.
    let first_line = tok_file.line(out[0].pos());
    for s in &out[1..] {
        let mut previous = tok_file.line(s.pos()) - 1;
        while previous >= first_line && merge_line(tok_file, previous) {
            previous -= 1;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// imports.go

/// `addImportSpaces`: a blank line in front of each import line that names the
/// next of `breaks`.
fn add_import_spaces(src: &[u8], breaks: &[String]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len() + breaks.len());
    let mut breaks = breaks.iter().peekable();
    let mut in_imports = false;
    let mut done = false;
    for line in src.split_inclusive(|&b| b == b'\n') {
        if !in_imports && !done && line.starts_with(b"import") {
            in_imports = true;
        }
        let ends = [&b"var"[..], b"func", b"const", b"type"];
        if in_imports && ends.iter().any(|kw| line.starts_with(kw)) {
            done = true;
            in_imports = false;
        }
        if in_imports && breaks.peek().is_some_and(|b| imp_line(line) == Some(b.as_bytes())) {
            out.push(b'\n');
            breaks.next();
        }
        out.extend_from_slice(line);
    }
    out
}

/// `impLine`: `^\s+(?:[\w\.]+\s+)?"(.+?)"`, the submatch.
fn imp_line(line: &[u8]) -> Option<&[u8]> {
    let skip = |s: &[u8], class: fn(u8) -> bool| s.iter().take_while(|&&b| class(b)).count();
    let space = |b: u8| matches!(b, b'\t' | b'\n' | b'\x0c' | b'\r' | b' ');
    let word = |b: u8| b == b'_' || b == b'.' || b.is_ascii_alphanumeric();
    let mut at = skip(line, space);
    if at == 0 {
        return None;
    }
    let name = skip(&line[at..], word);
    if name > 0 {
        let gap = skip(&line[at + name..], space);
        if gap == 0 {
            return None;
        }
        at += name + gap;
    }
    let path = line.get(at..)?.strip_prefix(b"\"")?;
    let end = 1 + path.get(1..)?.iter().position(|&b| b == b'"')?;
    Some(&path[..end])
}
