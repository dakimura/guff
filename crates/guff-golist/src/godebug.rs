//! `//go:debug` validation: `cmd/go`'s `(*Builder).checkDirectives`,
//! `load.ParseGoDebug` and `modload.CheckGodebug`.
//!
//! `go list -compiled` (which go/packages runs for golangci-lint) builds each
//! listed package far enough to fail on an invalid `//go:debug` line, and the
//! failure becomes the package's `Error`:
//!
//! ```text
//! # example.com/m
//! ./main.go:1:1: invalid //go:debug: unknown //go:debug setting "foo"
//! ./main.go:3:1: repeated //go:debug for panicnil
//! 	./main.go:2:1: previous //go:debug
//! ```
//!
//! golangci-lint reports that as one `typecheck` issue, which then deletes
//! every other finding in the run. Go 1.27 removed eight GODEBUG settings
//! (`asynctimerchan`, `gotypesalias`, the TLS ones), so a repository that
//! still pins an old value hits this on upgrade.
//!
//! # The table comes from GOROOT
//!
//! What is known, what is removed and which values of a removed setting are
//! "old" is `internal/godebugs/table.go` of the toolchain — and it moves within
//! a minor release (go1.27.4 added `httpservecontentmaxranges`; go1.26 had no
//! `Old` predicate at all and rejected any value of a removed setting). An
//! error here deletes the whole report, so a table that disagrees with the
//! user's toolchain is worse than no check. The file is read from the GOROOT
//! the lister already uses; when it cannot be read or parsed, nothing is
//! checked.

use std::path::Path;

/// `x/mod`'s reading of one `godebug` entry: exactly one token, no quote or
/// comma (`usage: godebug key=value`), split at the first `=`.
///
/// The lexer ends a token at anything `isIdent` refuses — space, `( ) [ ] { }
/// ,`, a non-printable rune — so such a character makes a second token (a
/// usage error) or an `unexpected input character`, and `/*` is an error of
/// its own. Every one of those is `None` here: the caller only needs to know
/// that `cmd/go` refuses the line, never why.
pub fn mod_entry_syntax(entry: &str) -> Option<(&str, &str)> {
    let arg = entry.trim_matches([' ', '\t', '\r']);
    let ident = |c: char| {
        !matches!(c, ' ' | '(' | ')' | '[' | ']' | '{' | '}' | ',')
            && !c.is_whitespace()
            && !c.is_control()
    };
    if arg.is_empty() || !arg.chars().all(ident) || arg.contains("/*") {
        return None;
    }
    if arg.contains(['"', '`', '\'']) {
        return None;
    }
    arg.split_once('=')
}

/// `godebugs.Info` reduced to what `CheckGodebug` reads, plus `Removed`.
#[derive(Debug, Default)]
pub struct GodebugTable {
    /// `All[i].Name`.
    known: Vec<String>,
    removed: Vec<RemovedInfo>,
    /// `gover.Local()`: the toolchain version without `go`.
    local: String,
}

#[derive(Debug)]
struct RemovedInfo {
    name: String,
    removed: String,
    /// `Old` as the set of values it accepts. `None` is the go1.26 form of
    /// the table (no `Old` field), where every value is rejected.
    old: Option<Vec<String>>,
}

impl GodebugTable {
    /// Reads `$GOROOT/src/internal/godebugs/table.go`. `goroot_version` is
    /// the first line of `$GOROOT/VERSION` (`go1.27.1`).
    pub fn load(goroot: &Path, goroot_version: &str) -> Option<Self> {
        let path = goroot.join("src/internal/godebugs/table.go");
        let src = std::fs::read_to_string(path).ok()?;
        // `$GOROOT/VERSION` has a `time …` line after the version.
        let local = goroot_version.lines().next()?.trim().strip_prefix("go")?;
        if !guff_gover::is_valid(local) {
            return None;
        }
        Self::parse(&src, local)
    }

    fn parse(src: &str, local: &str) -> Option<Self> {
        let all = block(src, "var All = []Info{")?;
        let removed = block(src, "var Removed = []RemovedInfo{")?;
        // One entry per line. An entry this reader cannot take apart (wrapped
        // over lines, `Name` not first) refuses the whole table: a dropped
        // name would make every use of that setting "unknown".
        let mut known = Vec::new();
        for line in entries(all) {
            known.push(field_string(line, "Name:")?);
        }
        let mut out = Vec::new();
        for line in entries(removed) {
            let name = field_string(line, "Name:")?;
            let removed = field_word(line, "Removed:")?;
            let old = match line.find("Old:") {
                None => None,
                Some(i) => {
                    let expr = line[i + "Old:".len()..].trim_start();
                    // Strip the trailing `}, // Old: "1"` comment before
                    // reading literals out of the expression.
                    let expr = expr.split("//").next().unwrap_or(expr);
                    let values = if expr.starts_with("func") {
                        old_values(expr)?
                    } else {
                        // A named predicate: `one`, `zero`.
                        let ident: String = expr
                            .chars()
                            .take_while(|c| c.is_alphanumeric() || *c == '_')
                            .collect();
                        let decl = src
                            .lines()
                            .find(|l| l.starts_with(&format!("func {ident}(")))?;
                        old_values(decl)?
                    };
                    if values.is_empty() {
                        return None;
                    }
                    Some(values)
                }
            };
            out.push(RemovedInfo { name, removed, old });
        }
        if known.is_empty() {
            return None;
        }
        Some(Self {
            known,
            removed: out,
            local: local.to_string(),
        })
    }

    /// `modload.CheckGodebug`.
    fn check(&self, verb: &str, k: &str, v: &str) -> Result<(), String> {
        let space = |s: &str| s.contains([' ', '\t']);
        if space(k) {
            return Err("key contains space".into());
        }
        if space(v) {
            return Err("value contains space".into());
        }
        if k.contains(',') {
            return Err("key contains comma".into());
        }
        if v.contains(',') {
            return Err("value contains comma".into());
        }
        if k == "default" {
            let Some(ver) = v.strip_prefix("go").filter(|ver| guff_gover::is_valid(ver)) else {
                return Err("value for default= must be goVERSION".into());
            };
            if guff_gover::compare(ver, &self.local) > 0 {
                return Err(format!("default={v} too new (toolchain is go{})", self.local));
            }
            return Ok(());
        }
        if self.known.iter().any(|n| n == k) {
            return Ok(());
        }
        if let Some(info) = self.removed.iter().find(|r| r.name == k) {
            return match &info.old {
                Some(old) if old.iter().any(|o| o == v) => Err(format!(
                    "removed GODEBUG {} set to old value {} (https://go.dev/doc/godebug#go-1{})",
                    go_quote(k),
                    go_quote(v),
                    info.removed
                )),
                // go.dev/issue/76163: a non-old value of a removed setting is fine.
                Some(_) => Ok(()),
                None => Err(format!(
                    "use of removed {verb} {}, see https://go.dev/doc/godebug#go-1{}",
                    go_quote(k),
                    info.removed
                )),
            };
        }
        Err(format!("unknown {verb} {}", go_quote(k)))
    }

    /// Whether `cmd/go` accepts one `godebug` entry of `go.mod` / `go.work`
    /// (`entry` as [`guff_build::ModFile::godebugs`] keeps it): `x/mod`'s
    /// parse ([`mod_entry_syntax`]) and then `CheckGodebug`.
    pub fn accepts_mod_entry(&self, entry: &str) -> bool {
        mod_entry_syntax(entry).is_some_and(|(k, v)| self.check("godebug", k, v).is_ok())
    }

    /// `load.ParseGoDebug`. `Ok(None)` is `ErrNotGoDebug`.
    fn parse_go_debug(&self, text: &str) -> Result<Option<(String, String)>, String> {
        let Some(after) = text.strip_prefix("//go:debug") else {
            return Ok(None);
        };
        let Some(i) = after.find([' ', '\t']) else {
            if text.trim() == "//go:debug" {
                return Err("missing key=value".into());
            }
            return Ok(None);
        };
        let Some((k, v)) = go_trim_space(&after[i..]).split_once('=') else {
            return Err("missing key=value".into());
        };
        self.check("//go:debug setting", k, v)?;
        Ok(Some((k.to_string(), v.to_string())))
    }

    /// `(*Builder).checkDirectives` for one package: the error text
    /// `reportCmd` builds, or `None` when every directive is valid.
    ///
    /// `pos_dir` is the package directory as `reportCmd` rewrites it
    /// (`base.ShortPath`, `.` for the listing directory itself); `desc` is
    /// `p.Desc()` — the import path, or the test variant's ID.
    pub fn check_directives(
        &self,
        directives: &[guff_build::Directive],
        pos_dir: &str,
        desc: &str,
    ) -> Option<String> {
        let mut msg = String::new();
        let mut seen: Vec<(String, String)> = Vec::new();
        for d in directives {
            if !d.text.starts_with("//go:debug") {
                continue;
            }
            let pos = format!("{pos_dir}/{}:{}:{}", d.file, d.line, d.column);
            let key = match self.parse_go_debug(&d.text) {
                Err(e) => {
                    msg.push_str(&format!("{pos}: invalid //go:debug: {e}\n"));
                    continue;
                }
                // `ErrNotGoDebug` falls through with the empty key, so two
                // `//go:debugX` lines are "repeated" — upstream's quirk, kept.
                Ok(None) => String::new(),
                Ok(Some((k, _))) => k,
            };
            if let Some((_, prev)) = seen.iter().find(|(k, _)| *k == key) {
                msg.push_str(&format!(
                    "{pos}: repeated //go:debug for {key}\n\t{prev}: previous //go:debug\n"
                ));
                continue;
            }
            seen.push((key, pos));
        }
        if msg.is_empty() {
            return None;
        }
        // `cmdError.Error`; the trailing newline is gone by the time
        // golangci-lint prints the issue.
        Some(format!("# {desc}\n{}", msg.trim_end_matches('\n')))
    }
}

/// The entry lines of a table block: `\t{Name: "…", …},`.
fn entries(block: &str) -> impl Iterator<Item = &str> {
    block.lines().filter(|l| l.trim_start().starts_with('{'))
}

/// The values an `Old` predicate accepts, when it is one line of the form
/// `func[ name](s string) bool { return s == "a" || s == "b" }`. Any other
/// body (`!=`, `strings.HasPrefix`, …) is `None`: reading its literals as the
/// accepted set would invert or widen the check.
fn old_values(decl: &str) -> Option<Vec<String>> {
    let open = decl.find('(')?;
    let close = open + decl[open..].find(')')?;
    let param = decl[open + 1..close].trim().strip_suffix("string")?.trim();
    if param.is_empty() || !param.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let body = decl[close + 1..].trim_start().strip_prefix("bool")?.trim_start();
    let body = body.strip_prefix('{')?.trim_start().strip_prefix("return ")?;
    let body = body[..body.find('}')?].trim();
    let mut values = Vec::new();
    for term in body.split("||") {
        let lit = term.trim().strip_prefix(param)?.trim_start().strip_prefix("==")?.trim();
        let lit = lit.strip_prefix('"')?.strip_suffix('"')?;
        if lit.contains('"') || lit.contains('\\') {
            return None;
        }
        values.push(lit.to_string());
    }
    Some(values)
}

/// The text between `opener` and the first line that is exactly `}`.
fn block<'a>(src: &'a str, opener: &str) -> Option<&'a str> {
    let start = src.find(opener)? + opener.len();
    let rest = &src[start..];
    let end = rest.find("\n}")?;
    Some(&rest[..end])
}

/// The string literal after `field` on `line`: `Name: "x509sha1"`.
fn field_string(line: &str, field: &str) -> Option<String> {
    let i = line.find(field)?;
    string_literals(&line[i + field.len()..]).into_iter().next()
}

/// The word after `field`: `Removed: 27,` → `27`.
fn field_word(line: &str, field: &str) -> Option<String> {
    let i = line.find(field)?;
    let w: String = line[i + field.len()..]
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    (!w.is_empty()).then_some(w)
}

/// Every `"…"` literal in `s` (the table holds no escapes).
fn string_literals(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find('"') {
        let after = &rest[i + 1..];
        let Some(j) = after.find('"') else { break };
        out.push(after[..j].to_string());
        rest = &after[j + 1..];
    }
    out
}

/// `strings.TrimSpace` (ASCII white space plus the Unicode spaces Go trims).
fn go_trim_space(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace())
}

/// `%q` for the strings `CheckGodebug` formats: printable ASCII stays as is,
/// `"` and `\` are escaped, everything else goes through `strconv.Quote`'s
/// escapes.
fn go_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x0b' => out.push_str("\\v"),
            c if (c as u32) < 0x20 || c == '\x7f' => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE_127: &str = r#"
var All = []Info{
	{Name: "allowmultiplevcs", Package: "cmd/go"},
	{Name: "panicnil", Package: "runtime", Changed: 21, Old: "1"},
}

var Removed = []RemovedInfo{
	{Name: "x509sha1", Removed: 24, Old: one},                                                       // Old: "1"
	{Name: "gotypesalias", Removed: 27, Old: zero},                                                  // Old: "0"
	{Name: "asynctimerchan", Removed: 27, Old: func(s string) bool { return s == "1" || s == "2" }}, // Old: "1" or "2"
}

func zero(s string) bool { return s == "0" }
func one(s string) bool  { return s == "1" }
"#;

    const TABLE_126: &str = r#"
var All = []Info{
	{Name: "panicnil", Package: "runtime", Changed: 21, Old: "1"},
}

var Removed = []RemovedInfo{
	{Name: "x509sha1", Removed: 24},
}
"#;

    fn d(file: &str, line: usize, text: &str) -> guff_build::Directive {
        guff_build::Directive {
            text: text.into(),
            file: file.into(),
            line,
            column: 1,
        }
    }

    #[test]
    fn mod_entries_follow_x_mod_parse_then_check_godebug() {
        let t = GodebugTable::parse(TABLE_127, "1.27.1").unwrap();
        for ok in ["panicnil=1", " panicnil=1\t", "default=go1.21", "default=go1.27.1", "asynctimerchan=0", "panicnil=whatever"] {
            assert!(t.accepts_mod_entry(ok), "{ok}");
        }
        for bad in [
            "foo=1",
            "asynctimerchan=1",
            "gotypesalias=0",
            "default=go1.999",
            "default=1.21",
            "panicnil",
            "panicnil=1 x=2",
            "panicnil=\"1\"",
            "panicnil=1,2",
            "(panicnil=1",
            "panicnil=[1]",
            "panicnil=1)",
            "panicnil=1/*x",
            "panicnil=1\u{b}",
            "godebug panicnil=1",
            "",
        ] {
            assert!(!t.accepts_mod_entry(bad), "{bad}");
        }
    }

    #[test]
    fn refuses_a_table_it_cannot_read_exactly() {
        // A predicate whose literals are not the accepted set.
        let neq = TABLE_127.replace(r#"return s == "0""#, r#"return s != "0""#);
        assert!(GodebugTable::parse(&neq, "1.27.1").is_none());
        let prefix = TABLE_127.replace(
            r#"func(s string) bool { return s == "1" || s == "2" }"#,
            r#"func(s string) bool { return strings.HasPrefix(s, "1") }"#,
        );
        assert!(GodebugTable::parse(&prefix, "1.27.1").is_none());
        // An entry wrapped over two lines would silently lose its name.
        let wrapped = TABLE_127.replace(
            r#"	{Name: "panicnil", Package"#,
            "\t{\n\t\tName: \"panicnil\", Package",
        );
        assert!(GodebugTable::parse(&wrapped, "1.27.1").is_none());
    }

    #[test]
    fn parses_the_go127_table() {
        let t = GodebugTable::parse(TABLE_127, "1.27.1").unwrap();
        assert_eq!(t.known, ["allowmultiplevcs", "panicnil"]);
        let old: Vec<_> = t.removed.iter().map(|r| (&*r.name, r.old.clone().unwrap())).collect();
        assert_eq!(
            old,
            [
                ("x509sha1", vec!["1".to_string()]),
                ("gotypesalias", vec!["0".to_string()]),
                ("asynctimerchan", vec!["1".to_string(), "2".to_string()]),
            ]
        );
    }

    #[test]
    fn check_godebug_follows_cmd_go_127() {
        let t = GodebugTable::parse(TABLE_127, "1.27.1").unwrap();
        let c = |k: &str, v: &str| t.check("//go:debug setting", k, v);
        assert_eq!(c("panicnil", "1"), Ok(()));
        assert_eq!(c("asynctimerchan", "0"), Ok(()));
        assert_eq!(
            c("asynctimerchan", "2"),
            Err(r#"removed GODEBUG "asynctimerchan" set to old value "2" (https://go.dev/doc/godebug#go-127)"#.into())
        );
        assert_eq!(c("foo", "1"), Err(r#"unknown //go:debug setting "foo""#.into()));
        assert_eq!(c("default", "go1.21"), Ok(()));
        assert_eq!(c("default", "go1.27.1"), Ok(()));
        assert_eq!(
            c("default", "go1.27.2"),
            Err("default=go1.27.2 too new (toolchain is go1.27.1)".into())
        );
        assert_eq!(c("default", "1.21"), Err("value for default= must be goVERSION".into()));
        assert_eq!(c("a b", "1"), Err("key contains space".into()));
        assert_eq!(c("a,b", "1"), Err("key contains comma".into()));
        assert_eq!(c("panicnil", "1,2"), Err("value contains comma".into()));
    }

    #[test]
    fn go126_rejects_every_value_of_a_removed_setting() {
        let t = GodebugTable::parse(TABLE_126, "1.26.5").unwrap();
        assert_eq!(
            t.check("//go:debug setting", "x509sha1", "0"),
            Err(r#"use of removed //go:debug setting "x509sha1", see https://go.dev/doc/godebug#go-124"#.into())
        );
    }

    #[test]
    fn check_directives_renders_report_cmd() {
        let t = GodebugTable::parse(TABLE_127, "1.27.1").unwrap();
        let dirs = [
            d("a.go", 1, "//go:debugfoo x=1"),
            d("a.go", 2, "//go:debugbar"),
            d("a.go", 3, "//go:debugbaz"),
            d("a.go", 4, "//go:debug panicnil=1"),
            d("b.go", 1, "//go:debug\tpanicnil=0"),
            d("b.go", 2, "//go:debug"),
            d("b.go", 3, "//go:debug panicnil"),
            d("b.go", 4, "//go:build ignore"),
        ];
        assert_eq!(
            t.check_directives(&dirs, ".", "example.com/m").unwrap(),
            "# example.com/m\n\
             ./a.go:1:1: invalid //go:debug: unknown //go:debug setting \"x\"\n\
             ./a.go:3:1: repeated //go:debug for \n\t./a.go:2:1: previous //go:debug\n\
             ./b.go:1:1: repeated //go:debug for panicnil\n\t./a.go:4:1: previous //go:debug\n\
             ./b.go:2:1: invalid //go:debug: missing key=value\n\
             ./b.go:3:1: invalid //go:debug: missing key=value"
        );
        assert_eq!(t.check_directives(&dirs[3..4], "cmd/x", "m"), None);
    }

    #[test]
    fn an_unreadable_table_checks_nothing() {
        assert!(GodebugTable::parse("package godebugs\n", "1.27.1").is_none());
        let broken = TABLE_127.replace("func one(", "func uno(");
        assert!(GodebugTable::parse(&broken, "1.27.1").is_none());
    }
}

