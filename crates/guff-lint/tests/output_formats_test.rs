//! `output.formats` and the `--output.*` flags — golangci's
//! `setupOutputFormatsFlagSet` and `printers.Printer.Print`.
//!
//! Every expectation is what golangci-lint 2.16.0 prints for the same module,
//! config and arguments.

use std::path::Path;
use std::process::{Command, Output};

const A_GO: &str = "package x\n\nimport \"os\"\n\nfunc F() {\n\tos.Remove(\"a\")\n}\n";
const B_GO: &str = "package sub\n\nfunc F() int {\n\tx := 1\n\tx = 2\n\treturn x\n}\n";
const STATS: &str = "2 issues:\n* errcheck: 1\n* ineffassign: 1\n";

const TEXT: &str = "a.go:6:11: Error return value of `os.Remove` is not checked (errcheck)
\tos.Remove(\"a\")
\t         ^
sub/longer.go:4:2: ineffectual assignment to x (ineffassign)
\tx := 1
\t^
";
const BARE: &str = "a.go:6:11: Error return value of `os.Remove` is not checked
sub/longer.go:4:2: ineffectual assignment to x
";
const TAB: &str = "a.go:6:11          errcheck     Error return value of `os.Remove` is not checked
sub/longer.go:4:2  ineffassign  ineffectual assignment to x
";
const TAB_BARE: &str = "a.go:6:11          Error return value of `os.Remove` is not checked
sub/longer.go:4:2  ineffectual assignment to x
";

struct Module(tempfile::TempDir);

impl Module {
    fn new(output: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("sub")).unwrap();
        std::fs::write(root.join("go.mod"), "module example.com/m\n\ngo 1.22\n").unwrap();
        std::fs::write(root.join("a.go"), A_GO).unwrap();
        std::fs::write(root.join("sub/longer.go"), B_GO).unwrap();
        let config = format!(
            "version: \"2\"\nlinters: {{default: none, enable: [errcheck, ineffassign]}}\n{output}\n"
        );
        std::fs::write(root.join(".golangci.yml"), config).unwrap();
        Self(dir)
    }

    fn root(&self) -> &Path {
        self.0.path()
    }

    fn run_in(&self, dir: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_guff"))
            .args(["run", "--no-cache"])
            .args(args)
            .current_dir(self.root().join(dir))
            .env("GUFF_CACHE", self.root().join(".cache"))
            .env_remove("NO_COLOR")
            .env_remove("PWD")
            .env_remove("GOFLAGS")
            .env_remove("GOWORK")
            .output()
            .expect("spawn guff")
    }

    fn read(&self, path: &str) -> String {
        slash(&std::fs::read_to_string(self.root().join(path)).expect(path))
    }
}

fn slash(s: &str) -> String {
    s.replace('\\', "/")
}

/// stdout of a run that reports the two issues.
fn stdout(output: &str, args: &[&str]) -> String {
    let out = Module::new(output).run_in(".", args);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{output} {args:?}\n{err}");
    slash(&String::from_utf8(out.stdout).unwrap())
}

#[test]
fn text_and_tab_options_are_read_from_the_config() {
    for (output, want) in [
        ("output: {}", TEXT),
        ("output: {formats: {text: {print-issued-lines: false, print-linter-name: false}}}", BARE),
        ("output: {formats: {text: {print-issued-lines: 0, print-linter-name: 'false', path: stdout}}}", BARE),
        ("output: {formats: {tab: {path: stdout}}}", TAB),
        ("output: {formats: {tab: {path: stdout, print-linter-name: false}}}", TAB_BARE),
        // No path selects nothing: still text.
        ("output: {formats: {tab: {colors: false}}}", TEXT),
        ("output: {formats: {json: {}}}", TEXT),
    ] {
        assert_eq!(stdout(output, &[]), format!("{want}{STATS}"), "{output}");
    }
}

#[test]
fn formats_print_in_upstreams_order_with_their_own_options() {
    let output = "output: {formats: {tab: {path: stdout}, text: {path: stdout, print-issued-lines: false, print-linter-name: false}}}";
    assert_eq!(stdout(output, &[]), format!("{BARE}{TAB}{STATS}"));
}

#[test]
fn flags_go_over_the_config() {
    let bare = ["--output.text.print-linter-name=false", "--output.text.print-issued-lines=F"];
    assert_eq!(stdout("", &bare), format!("{BARE}{STATS}"));
    // The flag replaces a value that would not decode.
    let bad = "output: {formats: {text: {print-linter-name: nope, print-issued-lines: true}}}";
    assert_eq!(stdout(bad, &bare), format!("{BARE}{STATS}"));
    // `--output.tab.path=` unselects; the last of a repeated flag counts.
    let tab = "output: {formats: {tab: {path: stdout}}}";
    assert_eq!(stdout(tab, &["--output.tab.path="]), format!("{TEXT}{STATS}"));
    assert_eq!(
        stdout("", &["--output.tab.path=x", "--output.tab.path", "stdout"]),
        format!("{TAB}{STATS}")
    );
    // `--out-format` is guff's own and replaces them all.
    assert_eq!(
        stdout(tab, &["--out-format=text", "--output.text.print-linter-name=false", "--output.text.print-issued-lines=false"]),
        format!("{BARE}{STATS}")
    );
}

#[test]
fn junit_extended_reaches_out_format() {
    let args = ["--out-format=junit-xml", "--output.junit-xml.extended"];
    assert!(stdout("", &args).contains(" file=\"a.go\" line=\"6\""));
    assert!(!stdout("", &args[..1]).contains(" file=\"a.go\""));
}

#[test]
fn a_relative_path_is_under_the_config_directory() {
    let m = Module::new("output: {formats: {text: {path: out/r.txt}}}");
    let out = m.run_in("sub", &["--output.json.path=j.json"]);
    assert_eq!(out.status.code(), Some(1), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1 issues:\n* ineffassign: 1\n");
    assert!(m.read("out/r.txt").starts_with("sub/longer.go:4:2: ineffectual"));
    assert!(m.read("j.json").starts_with("{\"Issues\":[{\"FromLinter\":\"ineffassign\""));
}

#[test]
fn color_flag() {
    let bold = "\x1b[1ma.go:6\x1b[22m:11";
    // A report in a file is colored too: upstream asks only about stdout.
    let m = Module::new("output: {formats: {text: {path: r.txt}, tab: {path: stdout, colors: false}}}");
    let out = m.run_in(".", &["--color", "always"]);
    assert_eq!(slash(&String::from_utf8_lossy(&out.stdout)), format!("{TAB}{STATS}"));
    assert!(m.read("r.txt").starts_with(bold), "{:?}", m.read("r.txt"));

    assert!(stdout("", &["--color=always"]).starts_with(bold));
    assert_eq!(stdout("", &["--color=never"]), format!("{TEXT}{STATS}"));
    assert_eq!(stdout("", &["--color=never", "--out-format=colored-line-number"]), format!("{TEXT}{STATS}"));
}

#[test]
fn what_upstream_refuses() {
    for (output, args) in [
        ("output: {formats: json}", &[][..]),
        ("output: {formats: [{format: json}]}", &[]),
        ("output: {formats: {json: stdout}}", &[]),
        ("output: {formats: {text: {colors: nope}}}", &[]),
        ("", &["--output.text.colors=yes"]),
        ("", &["--show-stats=yes"]),
        ("", &["--color=on"]),
        ("", &["--output.text.path=a.go/r.txt"]),
    ] {
        let out = Module::new(output).run_in(".", args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(3), "{output} {args:?}\n{err}");
        assert!(out.stdout.is_empty(), "{output} {args:?}");
    }
}
