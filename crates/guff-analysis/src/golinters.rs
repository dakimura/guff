//! Helpers golangci-lint's own linter wrappers share
//! (`pkg/golinters/internal`, `pkg/goanalysis`).

use guff::ast::File;
use guff::position::{FileSet, Pos};

/// `internal.FormatCode`: `%#q` — backquoted when that reads back unchanged,
/// a double-quoted Go string otherwise. A code holding a backquote is left
/// bare (upstream's own TODO).
///
/// Up to golangci-lint 2.12 this was always `` `code` ``; 2.14 switched to
/// `%#q`, which only differs for a control character, DEL or a BOM.
pub fn format_code(code: &str) -> String {
    if code.contains('`') {
        return code.to_string();
    }
    guff_gostd::strconv::quote_sharp(code)
}

/// `fmt.Sprintf("%#q", s)` — what misspell's and nolintlint's messages use
/// directly, without `FormatCode`'s backquote exception: a string holding a
/// backquote is double-quoted.
pub fn sharp_q(s: &str) -> String {
    guff_gostd::strconv::quote_sharp(s)
}

/// Port of golangci-lint's `fsutils.ShortestRelPath(path, "")`: the path
/// relative to the process working directory, with symlinks resolved
/// (`../a/b.go` for a file outside it). Falls back to the path as given when a
/// step fails, as there is nothing better to say.
pub fn shortest_rel_path(path: &str) -> String {
    let wd = std::env::current_dir().and_then(std::fs::canonicalize);
    let (Ok(wd), Ok(to)) = (wd, std::fs::canonicalize(path)) else {
        return path.to_string();
    };
    // `filepath.Rel`.
    let shared = wd.components().zip(to.components()).take_while(|(a, b)| a == b).count();
    if shared == 0 {
        return path.to_string();
    }
    let up = wd.components().skip(shared).map(|_| std::path::Component::ParentDir);
    let rel: std::path::PathBuf = up.chain(to.components().skip(shared)).collect();
    rel.to_string_lossy().into_owned()
}

/// `goanalysis.GetGoFilePosition` of a file's package clause, in the form the
/// wrappers that take it go on to use.
pub struct GoFilePosition {
    /// The `//line`-adjusted name when it ends in `.go`, else the physical one.
    pub filename: String,
    /// What `goanalysis.AdjustPos(line, nonAdj.Line, position.Line)` adds to a
    /// line: the package clause's physical line minus `position`'s line (0 when
    /// `position` fell back to the physical one).
    pub line_shift: i64,
}

/// `goanalysis.GetGoFilePosition(pass, file)`, `None` where it returns
/// `false` (neither the adjusted nor the physical name ends in `.go` — in a
/// cgo package, the build-cache files no `//line` maps anywhere).
///
/// The wrappers that use it (godox, nestif, lll, …) take a line their linter
/// computed with `fset.Position` — `//line`-adjusted — shift it by the
/// package clause's offset and report `f.LineStart` of that line *in the
/// pass's file*. For a cmd/cgo cooked file, whose one `//line` sits just above
/// the package clause, that lands back on the same source line; a `//line`
/// further down the file moves upstream's report off the line, and the port
/// moves it the same way.
pub fn go_file_position(fset: &FileSet, file: &File) -> Option<GoFilePosition> {
    // `f.Pos()` is the package clause.
    let ft = fset.file(file.package)?;
    let adjusted = ft.position_for(file.package, true);
    let physical = ft.position_for(file.package, false);
    let (filename, line_shift) = if is_go_name(&adjusted.filename) {
        (adjusted.filename, physical.line - adjusted.line)
    } else {
        (physical.filename, 0)
    };
    is_go_name(&filename).then_some(GoFilePosition { filename, line_shift })
}

/// `filepath.Ext(name) == ".go"`.
fn is_go_name(name: &str) -> bool {
    let base = name.rsplit('/').next().unwrap_or(name);
    base.rfind('.').is_some_and(|i| &base[i..] == ".go")
}

/// `f.LineStart(goanalysis.AdjustPos(line, …))` in the pass file holding
/// `file_pos`, `None` where upstream's `LineStart` would panic (a line outside
/// the file — e.g. a `//line x.txt:100` in a short file above a `TODO`).
/// Upstream's panic fails the whole run, so there is nothing to match; the
/// one finding is dropped.
pub fn adjusted_line_start(fset: &FileSet, file_pos: Pos, line: i64, shift: i64) -> Option<Pos> {
    let ft = fset.file(file_pos)?;
    let line = line + shift;
    if line < 1 || line as usize > ft.line_count() {
        return None;
    }
    Some(ft.line_start(line as usize))
}

#[cfg(test)]
mod tests {
    use super::format_code;

    #[test]
    fn format_code_matches_sharp_q() {
        assert_eq!(format_code("foo"), "`foo`");
        assert_eq!(format_code("a`b"), "a`b");
        assert_eq!(format_code("a\tb"), "`a\tb`");
        assert_eq!(format_code("a\nb"), "\"a\\nb\"");
        assert_eq!(format_code("\u{7f}"), "\"\\x7f\"");
        assert_eq!(super::sharp_q("a`b"), "\"a`b\"");
    }

    /// `filepath.Ext(name) == ".go"`: the extension of the last element only.
    #[test]
    fn is_go_name_is_filepath_ext() {
        use super::is_go_name;
        assert!(is_go_name("/a/b/x.go"));
        assert!(is_go_name("x.go"));
        assert!(is_go_name(".go"));
        assert!(!is_go_name("grammar.y"));
        assert!(!is_go_name("/cache/ab/abcdef-d"));
        assert!(!is_go_name("/a.go/b"));
        assert!(!is_go_name("x.go.txt"));
    }
}
