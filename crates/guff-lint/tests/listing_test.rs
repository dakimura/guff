//! `linters`, `formatters`, `help linters|formatters`, `config path`, and the
//! `fmt` flags golangci-lint has.
//!
//! Every expectation is what golangci-lint 2.16.0 prints for the same tree,
//! config and arguments.

use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const SOURCE: &str = "package m\n\nfunc  F() {\n}\nvar  A = 1\n";

struct Module(tempfile::TempDir);

impl Module {
    /// `None` is no config file.
    fn new(config: Option<&str>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("m/sub")).unwrap();
        fs::write(dir.path().join("m/go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
        fs::write(dir.path().join("m/a.go"), SOURCE).unwrap();
        if let Some(config) = config {
            fs::write(dir.path().join("m/.golangci.yml"), format!("version: \"2\"\n{config}")).unwrap();
        }
        Self(dir)
    }

    fn command(&self, dir: &str, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_guff"));
        cmd.args(args)
            .current_dir(self.0.path().join("m").join(dir))
            // No config above the module or in the home directory.
            .env("HOME", self.0.path())
            .env_remove("PWD")
            .env_remove("NO_COLOR")
            .env_remove("GOFLAGS")
            .env_remove("GOWORK")
            .stdin(Stdio::null());
        cmd
    }

    fn guff(&self, args: &[&str]) -> (i32, String, String) {
        self.guff_in("", args)
    }

    fn guff_in(&self, dir: &str, args: &[&str]) -> (i32, String, String) {
        let Output { status, stdout, stderr } = self.command(dir, args).output().expect("spawn guff");
        let text = |b| String::from_utf8(b).unwrap();
        (status.code().unwrap(), text(stdout), text(stderr))
    }

    /// The names under `Enabled` and under `Disabled`, `None` for a `null`.
    #[track_caller]
    fn json(&self, args: &[&str]) -> [Option<Vec<String>>; 2] {
        let (code, stdout, stderr) = self.guff(args);
        assert_eq!(code, 0, "{args:?}: {stderr}");
        let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();
        ["Enabled", "Disabled"].map(|key| {
            let names = json[key].as_array()?.iter();
            Some(names.map(|l| l["name"].as_str().unwrap().to_string()).collect())
        })
    }

    #[track_caller]
    fn refused(&self, args: &[&str], message: &str) {
        let (code, stdout, stderr) = self.guff(args);
        assert_eq!((code, stdout.as_str()), (3, ""), "{args:?}: {stderr}");
        assert!(stderr.contains(message), "{args:?}: {stderr}");
    }
}

fn names(names: &str) -> Option<Vec<String>> {
    (!names.is_empty()).then(|| names.split_whitespace().map(str::to_string).collect())
}

#[test]
fn help_linters_prints_what_golangci_lint_does() {
    let m = Module::new(Some("linters: {default: bogus}\n"));
    let want = include_str!("testdata/help-linters.txt");
    assert_eq!(m.guff(&["help", "linters"]), (0, want.to_string(), String::new()));
    // The defaults are the same lists under other headings.
    let configured = want.replace(" by default linters:", " by your configuration linters:");
    assert_eq!(m.guff(&["linters", "--no-config"]).1, configured);
    // The config is not read.
    assert_eq!(m.guff(&["help", "linters", "--json=false"]).1, want);
}

#[test]
fn json_lists_are_in_registration_order() {
    let m = Module::new(Some(
        "linters: {enable: [revive, wsl], disable: [govet]}\nformatters: {enable: [gofumpt, gci]}\n",
    ));
    let [on, off] = m.json(&["linters", "--json"]);
    assert_eq!(on, names("errcheck ineffassign revive staticcheck unused wsl"));
    let off = off.unwrap();
    assert_eq!(off.len(), 109);
    // Not by name: `err113` comes after `godox`.
    let at = |name: &str| off.iter().position(|n| n == name).unwrap();
    assert_eq!(at("err113"), at("godox") + 1);
    assert_eq!(off.last().map(String::as_str), Some("nolintlint"));

    assert_eq!(m.json(&["formatters", "--json"]), [names("gci gofumpt"), names("gofmt golines goimports swaggo")]);
    // `-E` replaces the config's list for formatters and adds to it for linters.
    assert_eq!(
        m.json(&["formatters", "--json", "-E", "gofmt,swaggo", "-E", "gofmt"]),
        [names("gofmt swaggo"), names("gci gofumpt golines goimports")]
    );
    for none in [&["-E", ""][..], &["--enable="], &["--no-config"]] {
        let args = [&["formatters", "--json"], none].concat();
        assert_eq!(m.json(&args), [None, names("gci gofmt gofumpt golines goimports swaggo")], "{args:?}");
    }
    assert_eq!(m.json(&["linters", "--json", "--default=all", "-E", "godox"])[1], names("govet"));
    assert_eq!(m.json(&["linters", "--json", "--enable-only=godox,lll"])[0], names("godox lll"));
    assert_eq!(m.json(&["linters", "--json", "--default=none", "-D=revive,wsl"])[0], None);
}

#[test]
fn json_documents() {
    let m = Module::new(None);
    let (_, linters, _) = m.guff(&["linters", "--json", "--enable-only=lll,misspell"]);
    let want = concat!(
        r#"{"Enabled":[{"name":"lll","description":"Reports long lines.","groups":["all","fast"],"#,
        r#""fast":true,"autoFix":false,"deprecated":false,"since":"v1.8.0"},"#,
        r#"{"name":"misspell","description":"Finds commonly misspelled English words.","groups":["all","fast"],"#,
        r#""fast":true,"autoFix":true,"deprecated":false,"since":"v1.8.0","#,
        r#""originalURL":"https://github.com/golangci/misspell"}],"Disabled":["#,
    );
    assert_eq!(&linters[..want.len().min(linters.len())], want);
    let (_, all, _) = m.guff(&["help", "linters", "--json"]);
    assert!(all.starts_with(r#"[{"name":"arangolint","#) && all.ends_with("}]\n"), "{all}");
    let gci = concat!(
        r#"{"name":"gci","description":"Check if code and import statements are formatted, with additional rules.","#,
        r#""deprecated":false,"since":"v1.30.0","originalURL":"https://github.com/daixiang0/gci"},"#,
    );
    let (_, formatters, _) = m.guff(&["formatters", "--json"]);
    let (_, help, _) = m.guff(&["help", "formatters", "--json"]);
    assert!(formatters.starts_with(&format!(r#"{{"Enabled":null,"Disabled":[{gci}"#)), "{formatters}");
    assert_eq!(formatters, format!(r#"{{"Enabled":null,"Disabled":{}}}"#, help.trim_end()) + "\n");
}

#[test]
fn formatters_text() {
    let m = Module::new(Some("formatters: {enable: [gofmt]}\n"));
    let gofmt = "gofmt: Check if the code is formatted according to 'gofmt' command.\n";
    let gci = "gci: Check if code and import statements are formatted, with additional rules.\n";
    let rest = "gofumpt: Enforce a stricter format than gofmt, while being backwards compatible.\n\
                goimports: Checks if the code and import statements are formatted according to the 'goimports' command.\n\
                golines: Checks if code is formatted, and fixes long lines.\n\
                swaggo: Check if swaggo comments are formatted.\n";
    assert_eq!(
        m.guff(&["formatters"]).1,
        format!(
            "Enabled by your configuration formatters:\n{gofmt}\n\
             Disabled by your configuration formatters:\n{gci}{rest}"
        )
    );
    assert_eq!(m.guff(&["help", "formatters"]).1, format!("Disabled by default formatters:\n{gci}{gofmt}{rest}"));
}

#[test]
fn listings_are_colored() {
    let m = Module::new(None);
    let (_, linters, _) = m.guff(&["linters", "--color=always", "--enable-only=copyloopvar,exhaustruct"]);
    let want = "\x1b[32mEnabled by your configuration linters:\n\x1b[0m\
                \x1b[33mcopyloopvar\x1b[0m: A linter detects places where loop variables are copied. \
                [\x1b[34mfast\x1b[0m, \x1b[32mauto-fix\x1b[0m]\n\
                \x1b[33mexhaustruct\x1b[0m [\x1b[31mdeprecated\x1b[0m]: ";
    assert_eq!(&linters[..want.len().min(linters.len())], want);
    assert!(linters.contains("\x1b[31m\nDisabled by your configuration linters:\n\x1b[0m\x1b[33marangolint"));
    let (_, formatters, _) = m.guff(&["formatters", "--color=always"]);
    let want = "\x1b[32mEnabled by your configuration formatters:\n\x1b[0m\
                \x1b[31m\nDisabled by your configuration formatters:\n\x1b[0m\x1b[33mgci\x1b[0m: ";
    assert_eq!(&formatters[..want.len().min(formatters.len())], want);
}

#[test]
fn listings_refuse_what_the_run_refuses() {
    let unknown = Module::new(Some("linters: {enable: [nosuch], disable: [nope]}\n"));
    for cmd in ["linters", "formatters"] {
        unknown.refused(&[cmd, "--json"], "unknown linters: 'nosuch,nope'");
        unknown.refused(&[cmd, "extra"], "extra");
        unknown.refused(&[cmd, "--json=zip"], "zip");
    }
    let group = Module::new(Some("linters: {default: bogus}\nformatters: {enable: [nosuch]}\n"));
    group.refused(&["formatters"], "can't load config: nosuch is not a formatter");
    group.refused(&["formatters", "-E", "gofmt"], "can't get enabled formatters: unknown group: bogus");
    group.refused(&["formatters", "-E", "gofmt,zip"], "can't load config: zip is not a formatter");
    group.refused(&["help", "nosuch"], "nosuch");
    // gocritic's own checks belong to a run.
    let gocritic = "linters: {enable: [gocritic], settings: {gocritic: {enable-all: true, disable-all: true}}}\n";
    let gocritic = Module::new(Some(gocritic));
    assert_eq!(gocritic.guff(&["linters"]).0, 0);
    assert_eq!(gocritic.guff(&["formatters"]).0, 0);
    gocritic.refused(&["run"], "gocritic");
    // Another command's usage, as before.
    assert!(group.guff(&["help", "cache", "clean"]).1.contains("Remove the cache directory"));
    assert_eq!(group.guff(&["help"]).0, 0);
}

#[test]
fn config_path() {
    let m = Module::new(Some("linters: {enable: [nosuch]}\n"));
    let up = Path::new("..").join(".golangci.yml").display().to_string();
    let none = "level=warning msg=\"No config file detected\"\n";
    let on_stderr = |path: &str| (0, String::new(), format!("{path}\n"));
    assert_eq!(m.guff(&["config", "path"]), on_stderr(".golangci.yml"));
    assert_eq!(m.guff_in("sub", &["config", "path"]), on_stderr(&up));
    assert_eq!(m.guff_in("sub", &["config", "path", "-c", "../../m/.golangci.yml"]), on_stderr(&up));
    assert_eq!(m.guff_in("sub", &["config", "-c", "", "path", "--json=false"]), on_stderr(&up));
    assert_eq!(m.guff(&["config", "path", "--no-config"]), (6, String::new(), none.to_string()));
    m.refused(&["config", "path", "-c", "nope.yml"], "");
    m.refused(&["config", "--no-config", "path", "-c", ".golangci.yml"], "can't combine option");

    let json = |dir: &str, args: &[&str]| -> (String, String) {
        let (code, stdout, stderr) = m.guff_in(dir, args);
        assert_eq!((code, stderr.as_str()), (0, ""));
        assert!(stdout.starts_with("{\"absolutePath\":"), "{stdout}");
        let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();
        let get = |key: &str| json[key].as_str().unwrap().to_string();
        (get("absolutePath"), get("path"))
    };
    let (absolute, path) = json("sub", &["config", "path", "--json"]);
    assert_eq!(path, up);
    assert!(Path::new(&absolute).is_absolute() && Path::new(&absolute).ends_with("m/.golangci.yml"), "{absolute}");
    let (absolute, path) = json("sub", &["config", "path", "--json", "--no-config"]);
    assert_eq!(path, "");
    assert!(Path::new(&absolute).ends_with("m/sub"), "{absolute}");

    for (args, code, path) in [
        (&["config", "path", "--no-config=false"][..], 0, ".golangci.yml\n"),
        (&["config", "--no-config", "path"], 6, none),
        (&["config", "--no-config", "path", "--no-config=false"], 0, ".golangci.yml\n"),
    ] {
        assert_eq!(m.guff(args), (code, String::new(), path.to_string()), "{args:?}");
    }
    m.refused(&["config", "path", "--no-config=zip"], "zip");
    // Alone it prints the usage, once the config has loaded.
    let (code, usage, _) = m.guff(&["config"]);
    assert!(code == 0 && usage.contains("config [OPTIONS] [COMMAND]"), "{usage}");
    let broken = Module::new(Some("linters: [\n"));
    broken.refused(&["config"], "");
    assert_eq!(broken.guff(&["config", "--no-config"]).0, 0);

    for config in ["output: {formats: [{format: json}]}\n", "linters: {enable: [typecheck]}\n", "run: {relative-path-mode: zip}\n", "linters: [\n"] {
        Module::new(Some(config)).refused(&["config", "path"], "");
    }
}

/// A config that is a symlink is the file it names.
#[cfg(unix)]
#[test]
fn config_path_of_a_symlink() {
    let m = Module::new(None);
    fs::write(m.0.path().join("shared.yml"), "version: \"2\"\n").unwrap();
    std::os::unix::fs::symlink("../shared.yml", m.0.path().join("m/.golangci.yml")).unwrap();
    assert_eq!(m.guff(&["config", "path"]).2, "../shared.yml\n");
}

#[test]
fn fmt_enable_takes_lists() {
    let m = Module::new(Some("formatters: {enable: [swaggo]}\n"));
    fs::write(m.0.path().join("m/a.go"), "package m\n\nfunc  F() {\n\n\tprintln()\n}\n").unwrap();
    let head = "diff a.go.orig a.go\n--- a.go.orig\n+++ a.go\n";
    // Only gofumpt drops the blank line.
    let gofumpt = format!("{head}@@ -1,6 +1,5 @@\n package m\n \n-func  F() {{\n-\n+func F() {{\n \tprintln()\n }}\n");
    let gofmt = format!("{head}@@ -1,6 +1,6 @@\n package m\n \n-func  F() {{\n+func F() {{\n \n \tprintln()\n }}\n");
    for args in [&["-E", "gofmt,gofumpt"][..], &["-E", "gofumpt", "-E", "gofmt"], &["--enable=gofumpt"]] {
        assert_eq!(m.guff(&[&["fmt", "-d"], args].concat()).1, gofumpt, "{args:?}");
    }
    // None at all is `go/format`, not the config's list.
    for args in [&["-E", "gofmt"][..], &["-E", ""], &["--enable="]] {
        assert_eq!(m.guff(&[&["fmt", "-d"], args].concat()).1, gofmt, "{args:?}");
    }
    m.refused(&["fmt", "-d", "-E", "gofmt,zip"], "zip is not a formatter");
}

#[test]
fn fmt_bool_flags() {
    let m = Module::new(None);
    let source = || fs::read_to_string(m.0.path().join("m/a.go")).unwrap();
    // The last value counts.
    for args in [&["-d", "-d"][..], &["--diff=false", "--diff"], &["-d", "--stdin", "--stdin=false"]] {
        assert_eq!(m.guff(&[&["fmt"], args].concat()).0, 1, "{args:?}");
    }
    assert_eq!(source(), SOURCE);
    let colored = "\x1b[1m\x1b[1m\x1b[37mdiff a.go.orig a.go\x1b[0m\n\x1b[1m\x1b[31m--- a.go.orig\x1b[0m\n\
                   \x1b[32m+++ a.go\x1b[0m\n\x1b[4m\x1b[1m\x1b[37m@@ -1,5 +1,6 @@\x1b[0m\n\
                   \x1b[37m package m\x1b[0m\n\x1b[37m \x1b[0m\n\x1b[1m\x1b[31m-func  F() {\x1b[0m\n\
                   \x1b[32m+func F() {\x1b[0m\n\x1b[37m }\x1b[0m\n\x1b[1m\x1b[31m-var  A = 1\x1b[0m\n\
                   \x1b[32m+\x1b[0m\n\x1b[32m+var A = 1\x1b[0m\n";
    // Neither `--color` nor a `--diff=false` turns the colors off.
    for args in [&["--diff-colored"][..], &["--diff-colored", "--diff=false", "--color=never"]] {
        let (code, stdout, _) = m.guff(&[&["fmt"], args].concat());
        assert_eq!((code, stdout.as_str()), (1, colored), "{args:?}");
    }
    assert_eq!(source(), SOURCE);
    assert_eq!(m.guff(&["fmt", "--diff=false", "--diff-colored=false"]).0, 0);
    assert_ne!(source(), SOURCE);
}
