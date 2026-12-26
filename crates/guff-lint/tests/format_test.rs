//! R6–R8: formatter abstraction + `--out-format` variants.

use std::process::Command;

use guff_lint::{
    print_issues, resolve_out_formats, CheckstyleFormatter, Formatter, GithubActionsFormatter,
    Issue, JsonFormatter, OutputFormatKind, OutputSpec, SarifFormatter, TabFormatter,
    TextFormatter,
};
use guff_analysis::Diagnostic;
use serde_json::Value;

/// A JSON report on stdout and the `output.show-stats` summary golangci-lint
/// prints after it (`N issues:` / `* linter: n`, or `0 issues.`).
fn json_then_stats(stdout: &str) -> (Value, String) {
    let mut stream = serde_json::Deserializer::from_str(stdout).into_iter::<Value>();
    let v = stream.next().expect("JSON on stdout").expect("valid JSON on stdout");
    let rest = stdout[stream.byte_offset()..].trim_start_matches('\n').to_string();
    assert!(
        rest.chars().next().is_some_and(|c| c.is_ascii_digit()) && rest.contains(" issues"),
        "summary after the JSON: {rest:?}"
    );
    (v, rest)
}

fn sample_issue() -> Issue {
    Issue {
        from_linter: "errcheck".into(),
        analyzer: "errcheck".into(),
        text: "Error return value is not checked".into(),
        severity: String::new(),
        filename: "/tmp/bad.go".into(),
        line: 3,
        column: 1,
        source_lines: None,
        line_range: None,
        hunk_pos: 0,
        fixes: Vec::new(),
        diagnostic: Diagnostic {
            message: "Error return value is not checked".into(),
            ..Diagnostic::default()
        },
    }
}

#[test]
fn out_format_text_matches_print_text() {
    let issues = vec![sample_issue()];
    let mut via_trait = Vec::new();
    TextFormatter::new()
        .print(&issues, &mut via_trait)
        .unwrap();

    let mut via_print_issues = Vec::new();
    print_issues(
        &[OutputSpec::new(OutputFormatKind::Text)],
        &issues,
        &mut via_print_issues,
    )
    .unwrap();

    assert_eq!(via_trait, via_print_issues);
    let s = String::from_utf8(via_trait).unwrap();
    assert_eq!(
        s,
        "/tmp/bad.go:3:1: Error return value is not checked (errcheck)\n"
    );
}

#[test]
fn out_format_json_keys_match_golangci() {
    let issues = vec![sample_issue()];
    let mut buf = Vec::new();
    JsonFormatter::new().print(&issues, &mut buf).unwrap();

    let v: Value = serde_json::from_slice(&buf).unwrap();
    assert!(v.get("Issues").unwrap().is_array());
    assert!(v.get("Report").unwrap().is_null());

    let issue = &v["Issues"][0];
    for key in [
        "FromLinter",
        "Text",
        "Severity",
        "SourceLines",
        "Pos",
        "ExpectNoLint",
        "ExpectedNoLintLinter",
    ] {
        assert!(issue.get(key).is_some(), "missing key {key}");
    }
    assert_eq!(issue["FromLinter"], "errcheck");
    assert_eq!(issue["Text"], "Error return value is not checked");
    assert!(issue["SourceLines"].is_null());
    assert_eq!(issue["Pos"]["Filename"], "/tmp/bad.go");
    assert_eq!(issue["Pos"]["Line"], 3);
    assert_eq!(issue["Pos"]["Column"], 1);
}

#[test]
fn out_format_checkstyle_is_valid_xml() {
    let issues = vec![sample_issue()];
    let mut buf = Vec::new();
    CheckstyleFormatter::new().print(&issues, &mut buf).unwrap();
    let s = String::from_utf8(buf).unwrap();
    assert!(s.starts_with("<?xml"));
    assert!(s.contains(r#"<checkstyle version="5.0">"#));
    assert!(s.contains(r#"source="errcheck""#));
    assert!(s.contains(r#"message="Error return value is not checked""#));
}

#[test]
fn out_format_sarif_schema() {
    let issues = vec![sample_issue()];
    let mut buf = Vec::new();
    SarifFormatter::new().print(&issues, &mut buf).unwrap();
    let v: Value = serde_json::from_slice(&buf).unwrap();
    assert_eq!(v["version"], "2.1.0");
    assert_eq!(v["runs"][0]["tool"]["driver"]["name"], "guff");
    assert_eq!(v["runs"][0]["results"][0]["ruleId"], "errcheck");
}

#[test]
fn out_format_github_actions_annotation() {
    let issues = vec![sample_issue()];
    let mut buf = Vec::new();
    GithubActionsFormatter::new()
        .print(&issues, &mut buf)
        .unwrap();
    assert_eq!(
        String::from_utf8(buf).unwrap(),
        "::error file=/tmp/bad.go,line=3,col=1::Error return value is not checked (errcheck)\n"
    );
}

#[test]
fn out_format_tab_columns() {
    let issues = vec![sample_issue()];
    let mut buf = Vec::new();
    TabFormatter::new().print(&issues, &mut buf).unwrap();
    let s = String::from_utf8(buf).unwrap();
    assert!(s.contains("errcheck"));
    assert!(s.contains("Error return value is not checked"));
    assert!(s.contains("/tmp/bad.go:3:1"));
}

#[test]
fn resolve_out_formats_defaults_to_text() {
    assert_eq!(
        resolve_out_formats(&[]).unwrap(),
        vec![OutputSpec::new(OutputFormatKind::Text)]
    );
    assert_eq!(
        resolve_out_formats(&["text".into()]).unwrap(),
        vec![OutputSpec::new(OutputFormatKind::Text)]
    );
    assert_eq!(
        resolve_out_formats(&["line-number".into()]).unwrap(),
        vec![OutputSpec::new(OutputFormatKind::Text)]
    );
    assert_eq!(
        resolve_out_formats(&["colored-line-number".into()]).unwrap(),
        vec![OutputSpec::new(OutputFormatKind::Colored)]
    );
    assert_eq!(
        resolve_out_formats(&["json".into()]).unwrap(),
        vec![OutputSpec::new(OutputFormatKind::Json)]
    );
    assert_eq!(
        resolve_out_formats(&["checkstyle".into()]).unwrap(),
        vec![OutputSpec::new(OutputFormatKind::Checkstyle)]
    );
    assert_eq!(
        resolve_out_formats(&["sarif".into()]).unwrap(),
        vec![OutputSpec::new(OutputFormatKind::Sarif)]
    );
    assert_eq!(
        resolve_out_formats(&["tab".into()]).unwrap(),
        vec![OutputSpec::new(OutputFormatKind::Tab)]
    );
    assert_eq!(
        resolve_out_formats(&["github-actions".into()]).unwrap(),
        vec![OutputSpec::new(OutputFormatKind::GithubActions)]
    );
    assert_eq!(
        resolve_out_formats(&["json:/tmp/out.json".into()]).unwrap(),
        vec![OutputSpec::with_path(OutputFormatKind::Json, "/tmp/out.json")]
    );
}

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_guff")
}

fn fixture_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/testdata/run/unchecked_error")
}

#[test]
fn cli_out_format_text_writes_same_style_as_default() {
    let dir = fixture_dir();

    let default = Command::new(bin())
        .args([
            "run",
            "--no-config",
            "--enable",
            "errcheck",
            "--sequential",
            "--timeout",
            "0",
            "--issues-exit-code",
            "0",
            ".",
        ])
        .current_dir(&dir)
        .output()
        .expect("spawn default");

    let with_flag = Command::new(bin())
        .args([
            "run",
            "--no-config",
            "--enable",
            "errcheck",
            "--sequential",
            "--timeout",
            "0",
            "--issues-exit-code",
            "0",
            "--out-format",
            "text",
            ".",
        ])
        .current_dir(&dir)
        .output()
        .expect("spawn --out-format text");

    assert!(
        default.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&default.stderr)
    );
    assert!(
        with_flag.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&with_flag.stderr)
    );

    let a = String::from_utf8_lossy(&default.stdout);
    let b = String::from_utf8_lossy(&with_flag.stdout);
    assert_eq!(a, b, "default vs --out-format text must match");
    assert!(a.contains("bad.go"), "expected path in output: {a}");
}

#[test]
fn cli_out_format_json_writes_golangci_schema() {
    let dir = fixture_dir();
    let out = Command::new(bin())
        .args([
            "run",
            "--no-config",
            "--enable",
            "errcheck",
            "--sequential",
            "--timeout",
            "0",
            "--issues-exit-code",
            "0",
            "--out-format",
            "json",
            ".",
        ])
        .current_dir(&dir)
        .output()
        .expect("spawn --out-format json");

    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );

    let stdout = String::from_utf8_lossy(&out.stdout);
    let (v, stats) = json_then_stats(&stdout);
    assert!(stats.contains(" issues:\n* errcheck: "), "summary after the JSON: {stats}");
    assert!(v["Issues"].is_array(), "Issues array missing: {stdout}");
    assert!(!v["Issues"].as_array().unwrap().is_empty());
    assert!(v["Report"].is_null());

    let first = &v["Issues"][0];
    assert_eq!(first["FromLinter"], "errcheck");
    assert!(first["Text"].as_str().unwrap().contains("Error") || !first["Text"].as_str().unwrap().is_empty());
    assert!(first["Pos"]["Filename"]
        .as_str()
        .unwrap()
        .contains("bad.go"));
    assert!(first["Pos"]["Line"].as_i64().unwrap() > 0);
}

#[test]
fn cli_out_format_checkstyle_writes_xml() {
    let dir = fixture_dir();
    let out = Command::new(bin())
        .args([
            "run",
            "--no-config",
            "--enable",
            "errcheck",
            "--sequential",
            "--timeout",
            "0",
            "--issues-exit-code",
            "0",
            "--out-format",
            "checkstyle",
            ".",
        ])
        .current_dir(&dir)
        .output()
        .expect("spawn --out-format checkstyle");

    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains(r#"<checkstyle version="5.0">"#), "{stdout}");
    assert!(stdout.contains(r#"source="errcheck""#), "{stdout}");
}

#[test]
fn cli_out_format_sarif_writes_schema() {
    let dir = fixture_dir();
    let out = Command::new(bin())
        .args([
            "run",
            "--no-config",
            "--enable",
            "errcheck",
            "--sequential",
            "--timeout",
            "0",
            "--issues-exit-code",
            "0",
            "--out-format",
            "sarif",
            ".",
        ])
        .current_dir(&dir)
        .output()
        .expect("spawn --out-format sarif");

    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let (v, _stats) = json_then_stats(&String::from_utf8_lossy(&out.stdout));
    assert_eq!(v["version"], "2.1.0");
    assert_eq!(v["runs"][0]["tool"]["driver"]["name"], "guff");
    assert!(!v["runs"][0]["results"].as_array().unwrap().is_empty());
}

#[test]
fn cli_out_format_github_actions_writes_annotations() {
    let dir = fixture_dir();
    let out = Command::new(bin())
        .args([
            "run",
            "--no-config",
            "--enable",
            "errcheck",
            "--sequential",
            "--timeout",
            "0",
            "--issues-exit-code",
            "0",
            "--out-format",
            "github-actions",
            ".",
        ])
        .current_dir(&dir)
        .output()
        .expect("spawn --out-format github-actions");

    assert!(
        out.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("::error file="), "{stdout}");
    assert!(stdout.contains("(errcheck)"), "{stdout}");
}

#[test]
fn cli_out_format_unknown_exits_3() {
    let dir = fixture_dir();
    let out = Command::new(bin())
        .args([
            "run",
            "--no-config",
            "--enable",
            "errcheck",
            "--out-format",
            "not-a-format",
            ".",
        ])
        .current_dir(&dir)
        .output()
        .expect("spawn");
    assert_eq!(out.status.code(), Some(3));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("unknown output format") || err.contains("not-a-format"),
        "stderr={err}"
    );
}

#[test]
fn cli_out_format_path_writes_json_file_not_stdout() {
    let dir = fixture_dir();
    let tmp = tempfile::tempdir().unwrap();
    let out_path = tmp.path().join("report.json");
    let format_arg = format!("json:{}", out_path.display());

    let out = Command::new(bin())
        .args([
            "run",
            "--no-config",
            "--enable",
            "errcheck",
            "--out-format",
            &format_arg,
            ".",
        ])
        .current_dir(&dir)
        .output()
        .expect("spawn --out-format json:path");

    assert!(
        out.status.success() || out.status.code() == Some(1),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The report goes to the file; stdout carries only the
    // `output.show-stats` summary, as golangci-lint prints it.
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains(" issues:\n* errcheck: ") && !stdout.contains('{'),
        "file destination must leave only the summary on stdout, got {stdout}"
    );
    let contents = std::fs::read_to_string(&out_path).expect("json file written");
    let v: Value = serde_json::from_str(&contents).unwrap();
    assert!(v["Issues"].is_array());
    assert!(!v["Issues"].as_array().unwrap().is_empty());
    assert_eq!(v["Issues"][0]["FromLinter"], "errcheck");
}

fn run_out_format(format: &str) -> String {
    let dir = fixture_dir();
    let out = Command::new(bin())
        .args([
            "run",
            "--no-config",
            "--enable",
            "errcheck",
            "--sequential",
            "--timeout",
            "0",
            "--issues-exit-code",
            "0",
            "--show-stats=false",
            "--out-format",
            format,
            ".",
        ])
        .current_dir(&dir)
        .output()
        .unwrap_or_else(|e| panic!("spawn --out-format {format}: {e}"));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr={stderr}");
    assert!(!stderr.contains("unknown output format"), "stderr={stderr}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn cli_out_format_teamcity_writes_service_messages() {
    let stdout = run_out_format("teamcity");
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines.len() >= 2, "{stdout}");
    assert_eq!(
        lines[0],
        "##teamcity[inspectionType id='errcheck' name='errcheck' description='errcheck' category='Golangci-lint reports']"
    );
    assert!(lines[1..].iter().all(|l| l.starts_with("##teamcity[inspection typeId='errcheck' ")
        && l.contains(" file='bad.go' ")
        && l.ends_with(" SEVERITY='ERROR']")), "{stdout}");
}

#[test]
fn cli_out_format_junit_xml_writes_testsuites() {
    let stdout = run_out_format("junit-xml");
    assert!(stdout.starts_with("<testsuites>\n  <testsuite name=\"bad.go\" "), "{stdout}");
    assert!(stdout.contains(r#"<testcase name="errcheck" classname="bad.go:"#), "{stdout}");
    assert!(stdout.ends_with("</testsuites>"), "{stdout}");
}

#[test]
fn cli_out_format_code_climate_writes_json_array() {
    let stdout = run_out_format("code-climate");
    assert!(stdout.starts_with("[{\"description\":\"errcheck: Error return value "), "{stdout}");
    assert!(stdout.contains(r#""check_name":"errcheck","severity":"critical","fingerprint":""#), "{stdout}");
    assert!(stdout.contains(r#""location":{"path":"bad.go","lines":{"begin":"#), "{stdout}");
    assert!(stdout.ends_with("}]\n"), "{stdout}");
}

#[test]
fn cli_out_format_html_embeds_issue_data() {
    let stdout = run_out_format("html");
    assert!(stdout.starts_with("<!doctype html>\n"), "{stdout}");
    assert!(
        stdout.contains(r#"const data = {"Issues":[{"Title":"Error return value "#),
        "{stdout}"
    );
    assert!(stdout.contains(r#""Pos":"bad.go:"#), "{stdout}");
    assert!(stdout.contains(r#""Linter":"errcheck","Code":"#), "{stdout}");
    assert!(stdout.ends_with("</body>\n</html>"), "{stdout}");
}
