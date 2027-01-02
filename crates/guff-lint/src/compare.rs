//! `guff compare`: run golangci-lint and guff on the same packages with the
//! same config, and print the findings only one of them reports.
//!
//! This is the "check it on your own repository" path for new users. Both
//! tools write JSON to a file (`--output.json.path` upstream, `--out-format
//! json:<path>` here) so the config's own printers and the stats footer stay
//! out of the comparison; findings are matched on linter, file, line, column
//! and text.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::registry::known_partial;

/// Where users should send a difference.
pub const ISSUES_URL: &str = "https://github.com/dakimura/guff/issues/new";
/// The per-linter status table.
pub const COMPATIBILITY_URL: &str =
    "https://github.com/dakimura/guff/blob/main/docs/COMPATIBILITY.md";

/// One reported finding, reduced to what both tools must agree on.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub linter: String,
    pub file: String,
    pub line: u64,
    pub column: u64,
    pub text: String,
}

/// Parse the `Issues` array of a golangci-lint JSON report (`null` when empty).
pub fn parse_findings(json: &str) -> Result<Vec<Finding>, String> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("not a JSON report: {e}"))?;
    let issues = match v.get("Issues") {
        Some(serde_json::Value::Array(a)) => a.as_slice(),
        Some(serde_json::Value::Null) | None => &[],
        Some(_) => return Err("`Issues` is not an array".into()),
    };
    let mut out = Vec::with_capacity(issues.len());
    for issue in issues {
        let s = |v: Option<&serde_json::Value>| v.and_then(|x| x.as_str()).unwrap_or("").to_string();
        let n = |v: Option<&serde_json::Value>| v.and_then(|x| x.as_u64()).unwrap_or(0);
        let pos = issue.get("Pos");
        out.push(Finding {
            linter: s(issue.get("FromLinter")),
            file: s(pos.and_then(|p| p.get("Filename"))),
            line: n(pos.and_then(|p| p.get("Line"))),
            column: n(pos.and_then(|p| p.get("Column"))),
            text: s(issue.get("Text")),
        });
    }
    Ok(out)
}

/// Per-linter counts.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LinterCounts {
    pub same: usize,
    pub only_upstream: usize,
    pub only_guff: usize,
}

/// The two finding sets, split three ways. Duplicates are counted: two
/// identical findings upstream against one in guff leave one `only_upstream`.
#[derive(Debug, Default)]
pub struct Diff {
    pub same: usize,
    pub only_upstream: Vec<Finding>,
    pub only_guff: Vec<Finding>,
    pub by_linter: BTreeMap<String, LinterCounts>,
}

impl Diff {
    pub fn is_identical(&self) -> bool {
        self.only_upstream.is_empty() && self.only_guff.is_empty()
    }
}

pub fn diff_findings(upstream: &[Finding], guff: &[Finding]) -> Diff {
    // (upstream count, guff count) per distinct finding.
    let mut counts: BTreeMap<&Finding, (usize, usize)> = BTreeMap::new();
    for f in upstream {
        counts.entry(f).or_default().0 += 1;
    }
    for f in guff {
        counts.entry(f).or_default().1 += 1;
    }
    let mut d = Diff::default();
    for (f, (ups, gus)) in counts {
        let same = ups.min(gus);
        let c = d.by_linter.entry(f.linter.clone()).or_default();
        c.same += same;
        c.only_upstream += ups - same;
        c.only_guff += gus - same;
        d.same += same;
        d.only_upstream.extend(std::iter::repeat_n(f.clone(), ups - same));
        d.only_guff.extend(std::iter::repeat_n(f.clone(), gus - same));
    }
    d
}

/// What one tool's run produced.
#[derive(Debug, Clone)]
pub struct Side {
    pub version: String,
    pub count: usize,
    pub elapsed: Duration,
}

fn finding_line(f: &Finding) -> String {
    let partial = if known_partial(&f.linter) { "*" } else { "" };
    format!("  {}{partial}  {}:{}:{}  {}", f.linter, f.file, f.line, f.column, f.text)
}

/// Render the report. `limit` caps how many findings each side lists.
pub fn render(diff: &Diff, upstream: &Side, guff: &Side, pin: &str, limit: usize) -> String {
    let mut s = String::new();
    let secs = |d: Duration| d.as_secs_f64();
    let _ = writeln!(
        s,
        "golangci-lint {}: {} issues in {:.1}s",
        upstream.version, upstream.count, secs(upstream.elapsed)
    );
    let speed = if guff.elapsed.as_secs_f64() > 0.0 {
        format!(" ({:.1}x)", secs(upstream.elapsed) / secs(guff.elapsed))
    } else {
        String::new()
    };
    let _ = writeln!(
        s,
        "guff {}: {} issues in {:.1}s{speed}",
        guff.version, guff.count, secs(guff.elapsed)
    );
    let _ = writeln!(s, "(wall time, with each tool's cache as it was)");
    if upstream.version != pin {
        let _ = writeln!(
            s,
            "note: guff matches golangci-lint {pin}; with {} some differences are expected.",
            upstream.version
        );
    }
    let _ = writeln!(s);

    if diff.is_identical() {
        let _ = writeln!(s, "Same findings: guff and golangci-lint both report these {} issues.", diff.same);
        return s;
    }

    let _ = writeln!(s, "Same findings: {}", diff.same);
    let list = |s: &mut String, title: &str, items: &[Finding]| {
        if items.is_empty() {
            return;
        }
        let _ = writeln!(s, "{title}: {}", items.len());
        for f in items.iter().take(limit) {
            let _ = writeln!(s, "{}", finding_line(f));
        }
        if items.len() > limit {
            let _ = writeln!(s, "  ... and {} more (--limit 0 lists all)", items.len() - limit);
        }
    };
    list(&mut s, "Only golangci-lint reports (guff misses these)", &diff.only_upstream);
    list(&mut s, "Only guff reports", &diff.only_guff);

    let _ = writeln!(s);
    let _ = writeln!(s, "By linter (only the ones that differ):");
    let width = diff.by_linter.keys().map(|k| k.len() + 1).max().unwrap_or(6).max(6);
    let _ = writeln!(s, "  {:<width$}  {:>6}  {:>13}  {:>9}", "linter", "same", "only-golangci", "only-guff");
    let mut any_partial = false;
    for (name, c) in &diff.by_linter {
        if c.only_upstream == 0 && c.only_guff == 0 {
            continue;
        }
        let shown = if known_partial(name) {
            any_partial = true;
            format!("{name}*")
        } else {
            name.clone()
        };
        let _ = writeln!(
            s,
            "  {shown:<width$}  {:>6}  {:>13}  {:>9}",
            c.same, c.only_upstream, c.only_guff
        );
    }
    if any_partial {
        let _ = writeln!(s, "  * a linter with known gaps: {COMPATIBILITY_URL}");
    }

    let _ = writeln!(s);
    let _ = writeln!(
        s,
        "Every difference is a guff bug unless golangci-lint itself changes between runs \
         (a few linters do; run compare again to check)."
    );
    let _ = writeln!(
        s,
        "Please report it: {ISSUES_URL}\n\
         Paste this output and the linters/settings part of your config. A small Go file \
         that shows the difference helps most; do not paste anything private."
    );
    s
}

/// Both tools run without the per-linter and same-text caps. With a cap, each
/// tool keeps the first N findings in its own processing order, so the same
/// finding set shows up as two different truncated lists.
const UNCAPPED: [&str; 2] = ["--max-issues-per-linter=0", "--max-same-issues=0"];

/// Options for [`run_compare`].
pub struct CompareOptions {
    pub golangci_lint: PathBuf,
    pub guff: PathBuf,
    pub config: Option<PathBuf>,
    pub no_config: bool,
    /// `--build-tags` values, each passed on as it was written.
    pub build_tags: Vec<String>,
    pub patterns: Vec<String>,
    pub limit: usize,
}

/// A fresh private directory for the two reports.
fn scratch_dir() -> Result<PathBuf, String> {
    let base = std::env::temp_dir();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    for i in 0..100u32 {
        let dir = base.join(format!("guff-compare-{}-{nanos}-{i}", std::process::id()));
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("cannot create {}: {e}", dir.display())),
        }
    }
    Err("cannot create a temporary directory".into())
}

fn upstream_version(bin: &Path) -> Result<String, String> {
    let out = Command::new(bin)
        .args(["version", "--short"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run {}: {e} (install golangci-lint or pass --golangci-lint)", bin.display()))?;
    if !out.status.success() {
        return Err(format!(
            "`{} version --short` failed: {}",
            bin.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let v = String::from_utf8_lossy(&out.stdout).trim().trim_start_matches('v').to_string();
    if !v.starts_with('2') {
        return Err(format!("golangci-lint {v} is not v2; guff compares against golangci-lint v2"));
    }
    Ok(v)
}

fn run_side(mut cmd: Command, report: &Path, who: &str) -> Result<(Vec<Finding>, Duration), String> {
    let start = Instant::now();
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run {who}: {e}"))?;
    let elapsed = start.elapsed();
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: Vec<&str> = err.lines().rev().take(15).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        return Err(format!(
            "{who} failed (exit {}):\n{}",
            out.status.code().map_or("signal".to_string(), |c| c.to_string()),
            tail.join("\n")
        ));
    }
    let json = std::fs::read_to_string(report)
        .map_err(|e| format!("{who} wrote no JSON report ({}): {e}", report.display()))?;
    let findings = parse_findings(&json).map_err(|e| format!("{who}: {e}"))?;
    Ok((findings, elapsed))
}

/// The two runs, golangci-lint's first. Whatever selects the code to analyse
/// goes to both.
fn commands(opts: &CompareOptions, up_report: &Path, guff_report: &Path) -> (Command, Command) {
    let mut up = Command::new(&opts.golangci_lint);
    up.arg("run")
        .arg(format!("--output.json.path={}", up_report.display()))
        .args(UNCAPPED)
        .args(["--issues-exit-code=0", "--show-stats=false"]);
    let mut gu = Command::new(&opts.guff);
    gu.arg("run")
        .arg("--out-format")
        .arg(format!("json:{}", guff_report.display()))
        .args(UNCAPPED)
        .args(["--issues-exit-code", "0", "--show-stats=false"]);
    for cmd in [&mut up, &mut gu] {
        if opts.no_config {
            cmd.arg("--no-config");
        } else if let Some(c) = &opts.config {
            cmd.arg("-c").arg(c);
        }
        cmd.args(opts.build_tags.iter().map(|t| format!("--build-tags={t}")));
        cmd.args(&opts.patterns);
    }
    (up, gu)
}

/// Run both tools, print the report, and return the exit code: 0 when the
/// findings are the same, 1 when they differ.
pub fn run_compare(opts: &CompareOptions, pin: &str, guff_version: &str) -> Result<(i32, String), String> {
    let up_version = upstream_version(&opts.golangci_lint)?;
    let dir = scratch_dir()?;
    let result = (|| {
        let up_report = dir.join("golangci-lint.json");
        let guff_report = dir.join("guff.json");

        let (up, gu) = commands(opts, &up_report, &guff_report);

        eprintln!("guff compare: running golangci-lint {up_version} ...");
        let (up_findings, up_elapsed) = run_side(up, &up_report, "golangci-lint")?;
        eprintln!("guff compare: running guff {guff_version} ...");
        let (guff_findings, guff_elapsed) = run_side(gu, &guff_report, "guff")?;

        let diff = diff_findings(&up_findings, &guff_findings);
        let limit = if opts.limit == 0 { usize::MAX } else { opts.limit };
        let text = render(
            &diff,
            &Side { version: up_version.clone(), count: up_findings.len(), elapsed: up_elapsed },
            &Side { version: guff_version.to_string(), count: guff_findings.len(), elapsed: guff_elapsed },
            pin,
            limit,
        );
        Ok((if diff.is_identical() { 0 } else { 1 }, text))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(linter: &str, line: u64, text: &str) -> Finding {
        Finding { linter: linter.into(), file: "a.go".into(), line, column: 1, text: text.into() }
    }

    #[test]
    fn parses_null_and_missing_issues() {
        assert!(parse_findings(r#"{"Issues":null,"Report":{}}"#).unwrap().is_empty());
        assert!(parse_findings(r#"{}"#).unwrap().is_empty());
        assert!(parse_findings("not json").is_err());
    }

    #[test]
    fn parses_an_issue() {
        let j = r#"{"Issues":[{"FromLinter":"errcheck","Text":"t","Pos":{"Filename":"a.go","Offset":48,"Line":6,"Column":11}}]}"#;
        assert_eq!(
            parse_findings(j).unwrap(),
            vec![Finding { linter: "errcheck".into(), file: "a.go".into(), line: 6, column: 11, text: "t".into() }]
        );
    }

    #[test]
    fn both_tools_get_the_build_tags_as_written() {
        let opts = CompareOptions {
            golangci_lint: "golangci-lint".into(),
            guff: "guff".into(),
            config: None,
            no_config: true,
            build_tags: vec!["a,b".into(), "\"c\"".into(), "".into()],
            patterns: vec!["./x".into()],
            limit: 0,
        };
        let (up, gu) = commands(&opts, Path::new("up.json"), Path::new("gu.json"));
        for cmd in [up, gu] {
            let args: Vec<&str> = cmd.get_args().map(|a| a.to_str().unwrap()).collect();
            let shared = ["--no-config", "--build-tags=a,b", "--build-tags=\"c\"", "--build-tags=", "./x"];
            assert!(args.ends_with(&shared), "{args:?}");
        }
    }

    #[test]
    fn splits_three_ways_and_counts_duplicates() {
        let up = vec![f("errcheck", 1, "x"), f("errcheck", 1, "x"), f("revive", 2, "y")];
        let gu = vec![f("errcheck", 1, "x"), f("govet", 3, "z")];
        let d = diff_findings(&up, &gu);
        assert_eq!(d.same, 1);
        assert_eq!(d.only_upstream, vec![f("errcheck", 1, "x"), f("revive", 2, "y")]);
        assert_eq!(d.only_guff, vec![f("govet", 3, "z")]);
        assert_eq!(d.by_linter["errcheck"], LinterCounts { same: 1, only_upstream: 1, only_guff: 0 });
        assert!(!d.is_identical());
    }

    #[test]
    fn identical_sets_render_one_line() {
        let up = vec![f("errcheck", 1, "x")];
        let d = diff_findings(&up, &up);
        assert!(d.is_identical());
        let side = Side { version: "2.16.0".into(), count: 1, elapsed: Duration::from_secs(1) };
        let out = render(&d, &side, &Side { version: "0.12.0".into(), ..side.clone() }, "2.16.0", 20);
        assert!(out.contains("both report these 1 issues"), "{out}");
        assert!(!out.contains("note:"), "{out}");
    }

    #[test]
    fn differences_render_with_the_report_link_and_version_note() {
        let d = diff_findings(&[f("errcheck", 1, "x")], &[]);
        let side = Side { version: "2.15.0".into(), count: 1, elapsed: Duration::from_secs(2) };
        let out = render(&d, &side, &Side { version: "0.12.0".into(), count: 0, elapsed: Duration::from_secs(1) }, "2.16.0", 20);
        assert!(out.contains("Only golangci-lint reports (guff misses these): 1"), "{out}");
        assert!(out.contains("errcheck  a.go:1:1  x"), "{out}");
        assert!(out.contains(ISSUES_URL), "{out}");
        assert!(out.contains("note: guff matches golangci-lint 2.16.0"), "{out}");
        assert!(out.contains("(2.0x)"), "{out}");
    }

    #[test]
    fn limit_truncates_the_list() {
        let up: Vec<Finding> = (1..=5).map(|i| f("errcheck", i, "x")).collect();
        let d = diff_findings(&up, &[]);
        let side = Side { version: "2.16.0".into(), count: 5, elapsed: Duration::from_secs(1) };
        let out = render(&d, &side, &side, "2.16.0", 2);
        assert!(out.contains("... and 3 more"), "{out}");
    }

    /// `docs/COMPATIBILITY.md` §1 and [`KNOWN_PARTIAL_LINTERS`] must name the
    /// same 🟡 linters, and the table must list every known linter.
    #[test]
    fn compatibility_doc_partial_rows_match_known_partial() {
        use crate::registry::{KNOWN_LINTER_NAMES, KNOWN_PARTIAL_LINTERS};
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/COMPATIBILITY.md");
        let doc = std::fs::read_to_string(path).unwrap().replace('\r', "");
        let section = doc
            .split("\n## 1. Linters")
            .nth(1)
            .and_then(|s| s.split("\n### 1.1").next())
            .expect("§1 of COMPATIBILITY.md");
        let mut listed = std::collections::BTreeSet::new();
        let mut partial = std::collections::BTreeSet::new();
        for line in section.lines() {
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
            if cells.len() < 4 || cells[1] == "linter" || cells[1].starts_with('-') {
                continue;
            }
            listed.insert(cells[1].to_string());
            if cells[2] == "🟡" {
                partial.insert(cells[1].to_string());
            }
        }
        let known: std::collections::BTreeSet<String> =
            KNOWN_LINTER_NAMES.iter().map(|s| s.to_string()).collect();
        assert_eq!(listed, known, "§1 must list every linter in KNOWN_LINTER_NAMES");
        let expected: std::collections::BTreeSet<String> =
            KNOWN_PARTIAL_LINTERS.iter().map(|s| s.to_string()).collect();
        assert_eq!(partial, expected, "🟡 rows and KNOWN_PARTIAL_LINTERS differ");
        let summary = format!(
            "{} ✅ and {} 🟡",
            known.len() - expected.len(),
            expected.len()
        );
        assert!(section.contains(&summary), "§1 summary should say {summary}");
    }
}
