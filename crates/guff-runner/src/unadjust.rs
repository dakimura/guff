//! golangci-lint's `FilenameUnadjuster`: where an issue in a file with
//! `//line` directives is reported.
//!
//! Shared by the issue builder (`guff-lint`'s `collect_issues`) and the issue
//! cache ([`crate::IssueCache::put`]). golangci runs `FilenameUnadjuster` on
//! cached issues too; guff's warm path rebuilds issues from the entry without
//! going through `collect_issues`, so the entry has to hold the position a
//! cold run reports, not the `//line`-adjusted one.

use std::collections::HashMap;
use std::path::Path;

use guff::position::FileSet;

/// The position an issue is reported at, with a `//line` directive's filename
/// mapped back to the file that actually holds the code.
///
/// Port of golangci-lint's `FilenameUnadjuster` processor, whose own comment is
/// the reason it exists:
///
/// > A lot of linters use `fset.Position(f.Pos())` to get filename, and they
/// > return adjusted filename (e.g. `*.qtpl`) for an issue. We need restore
/// > real `.go` filename to properly output it, parse it, etc.
///
/// quicktemplate, goyacc and ragel all emit `//line` directives, and every
/// finding in the generated file then carries the *template's* name. Upstream
/// maps it back before anything else looks at the issue — which is also what
/// makes `exclusions.generated` work there, since the "Code generated … DO NOT
/// EDIT." header is in the `.go` file and not in the template. guff reported
/// `app/vmalert/app/vmalert/web.qtpl:194` on VictoriaMetrics where upstream
/// reports nothing at all.
///
/// Upstream registers the mapping per *file*, keyed on the filename the file's
/// own `Pos()` — its `package` clause — resolves to. An issue is mapped back
/// only when its adjusted name is that one: a `//line` that appears only
/// *after* the package clause (loggercheck's nilness testdata points one at a
/// `generated.go` that does not exist) leaves its issues on the adjusted name
/// and position, column 0 and all.
///
/// The `.go` suffix guard is upstream's, and it is what keeps cgo's
/// `/caches/cgo-…` files from replacing a real path.
pub fn unadjusted_position(
    fset: &FileSet,
    pos: guff::Pos,
    package_clause_names: &mut HashMap<String, Option<String>>,
) -> guff::position::Position {
    let adjusted = fset.position(pos);
    let raw = fset.position_for(pos, false);
    // `goanalysis.GetFilePositionFor`, before any processor: a position
    // adjusted to a non-`.go` file (a template) reverts to the real one.
    if Path::new(&adjusted.filename).extension().is_none_or(|e| e != "go") {
        return raw;
    }
    if raw.filename == adjusted.filename || !raw.filename.ends_with(".go") {
        return adjusted;
    }
    let clause_name = package_clause_names
        .entry(raw.filename.clone())
        .or_insert_with(|| package_clause_adjusted_name(fset, pos, &raw.filename));
    if clause_name.as_deref() == Some(adjusted.filename.as_str()) {
        raw
    } else {
        adjusted
    }
}

/// The name `fset.PositionFor(file.Pos(), true)` gives the file holding
/// `pos`: the `package` keyword's adjusted filename. `None` when the file
/// cannot be read or has no package clause.
fn package_clause_adjusted_name(fset: &FileSet, pos: guff::Pos, filename: &str) -> Option<String> {
    let file = fset.file(pos)?;
    let src = std::fs::read(filename).ok()?;
    let off = package_keyword_offset(&src)?;
    Some(fset.position(guff::Pos(file.base() + off as i64)).filename)
}

/// Offset of the `package` keyword: the first token after whitespace and
/// comments.
pub fn package_keyword_offset(src: &[u8]) -> Option<usize> {
    let mut i = 0;
    while i < src.len() {
        match src[i] {
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            b'/' if src.get(i + 1) == Some(&b'/') => {
                while i < src.len() && src[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if src.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < src.len() && !(src[i] == b'*' && src[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
            }
            _ => return src[i..].starts_with(b"package").then_some(i),
        }
    }
    None
}
