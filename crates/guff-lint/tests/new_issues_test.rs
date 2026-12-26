//! `--new`, `--new-from-*`, `--whole-files` and the other flags of golangci's
//! `setupIssuesFlagSet`, against a real git repository.
//!
//! Every expectation is what golangci-lint 2.16.0 reports for the same tree,
//! config and arguments, as `path:line:HunkPos` (0: none in the json).

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

/// One unchecked `os.Remove` on each of the lines 6 to 9.
fn source(package: &str) -> String {
    format!(
        "package {package}\n\nimport \"os\"\n\nfunc F() {{\n\tos.Remove(\"1\")\n\tos.Remove(\"2\")\n\tos.Remove(\"3\")\n\tos.Remove(\"4\")\n}}\n"
    )
}

const ALL: [&str; 9] = [
    "a.go:6:0", "a.go:7:0", "a.go:8:0", "a.go:9:0", "sub/b.go:6:0", "sub/b.go:7:0", "sub/b.go:8:0",
    "sub/b.go:9:0", "sub/n.go:5:0",
];
/// What the last commit changed.
const COMMIT: [&str; 2] = ["a.go:8:5", "sub/n.go:5:5"];

struct Repo(tempfile::TempDir);

impl Repo {
    /// Two commits, the first one named `base`: the second changes line 8 of
    /// `a.go` and adds `sub/n.go`.
    fn new(config: &str) -> Self {
        let repo = Self(tempfile::tempdir().unwrap());
        fs::create_dir(repo.root().join("sub")).unwrap();
        repo.write("go.mod", "module example.com/m\n\ngo 1.22\n");
        repo.write(
            ".golangci.yml",
            &format!("version: \"2\"\nlinters: {{default: none, enable: [errcheck, misspell]}}\n{config}\n"),
        );
        repo.write("a.go", &source("x"));
        repo.write("sub/b.go", &source("sub"));
        repo.git(&["init", "--quiet", "--initial-branch=main"]);
        repo.commit();
        repo.git(&["branch", "base"]);
        repo.edit("a.go", "\"3\"", "\"3c\"");
        repo.write("sub/n.go", "package sub\n\nimport \"os\"\n\nfunc N() { os.Remove(\"n\") }\n");
        repo.commit();
        repo
    }

    fn root(&self) -> &Path {
        self.0.path()
    }

    fn write(&self, path: &str, text: &str) {
        fs::write(self.root().join(path), text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root().join(path)).unwrap()
    }

    fn edit(&self, path: &str, from: &str, to: &str) {
        let text = self.read(path);
        assert!(text.contains(from), "{path}: {from}");
        self.write(path, &text.replace(from, to));
    }

    fn git(&self, args: &[&str]) -> Vec<u8> {
        let mut cmd = Command::new("git");
        isolate_git(&mut cmd);
        let out = cmd.args(args).current_dir(self.root()).output().expect("spawn git");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        out.stdout
    }

    fn commit(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "--quiet", "--no-gpg-sign", "-m", "c"]);
    }

    fn run(&self, dir: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_guff"));
        isolate_git(&mut cmd);
        cmd.args(["run", "--no-cache", "--output.json.path=stdout", "--show-stats=false"])
            .args(["--max-same-issues=0"])
            .args(args)
            .current_dir(self.root().join(dir))
            .env_remove("PWD")
            .env_remove("GOFLAGS")
            .env_remove("GOWORK")
            .env_remove("GOLANGCI_DIFF_PROCESSOR_PATCH")
            .envs(env.iter().copied())
            .output()
            .expect("spawn guff")
    }

    fn issues(&self, args: &[&str]) -> Vec<String> {
        issues(&self.run(".", args, &[]))
    }
}

fn isolate_git(cmd: &mut Command) {
    // No such file: an empty config.
    cmd.env("GIT_CONFIG_GLOBAL", "no-such-gitconfig").env("GIT_CONFIG_NOSYSTEM", "1");
    for who in ["AUTHOR", "COMMITTER"] {
        cmd.env(format!("GIT_{who}_NAME"), "guff test");
        cmd.env(format!("GIT_{who}_EMAIL"), "guff@example.com");
    }
}

fn issues(out: &Output) -> Vec<String> {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let json: serde_json::Value =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}\n{stderr}"));
    let found: Vec<String> = json["Issues"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|i| {
            format!(
                "{}:{}:{}",
                i["Pos"]["Filename"].as_str().unwrap().replace('\\', "/"),
                i["Pos"]["Line"],
                i.get("HunkPos").and_then(|h| h.as_i64()).unwrap_or(0)
            )
        })
        .collect();
    assert_eq!(out.status.code(), Some(i32::from(!found.is_empty())), "{stderr}");
    found
}

#[test]
fn new_on_a_clean_tree_is_the_last_commit() {
    let repo = Repo::new("");
    assert_eq!(repo.issues(&[]), ALL);
    assert_eq!(repo.issues(&["--new"]), COMMIT);
    assert_eq!(repo.issues(&["-n"]), COMMIT);
    assert_eq!(repo.issues(&["--new=false"]), ALL);
}

#[test]
fn new_is_what_is_not_staged_or_else_since_the_last_commit() {
    let repo = Repo::new("issues: {new: true}");
    repo.edit("a.go", "\"1\"", "\"1u\"");
    assert_eq!(repo.issues(&[]), ["a.go:6:5"]);
    // Staged only: `HEAD~` against the working tree.
    repo.git(&["add", "-A"]);
    assert_eq!(repo.issues(&[]), ["a.go:6:5", "a.go:8:8", "sub/n.go:5:5"]);
    // An untracked file alone hides both.
    repo.write("u.go", "package x\n\nimport \"os\"\n\nfunc U() { os.Remove(\"u\") }\n");
    assert_eq!(repo.issues(&[]), ["u.go:5:0"]);
    assert_eq!(repo.issues(&["--new=false"]).len(), 10);
}

#[test]
fn a_revision_flag_wins_over_the_config_even_when_empty() {
    let repo = Repo::new("issues: {new-from-rev: HEAD~, whole-files: true}");
    let whole = ["a.go:6:6", "a.go:7:7", "a.go:8:8", "a.go:9:9", "sub/n.go:5:5"];
    assert_eq!(repo.issues(&[]), whole);
    assert_eq!(repo.issues(&["--whole-files=false"]), COMMIT);
    assert_eq!(repo.issues(&["--new-from-rev=HEAD"]), [""; 0]);
    assert_eq!(repo.issues(&["--new-from-rev="]), ALL);
    // The merge base wins over the revision.
    assert_eq!(repo.issues(&["--new-from-merge-base=base", "--new-from-rev=HEAD"]), whole);
}

/// The paths of a patch are from the working directory, not the git root.
#[test]
fn paths_are_from_the_working_directory() {
    let repo = Repo::new("");
    let run = |args: &[&str]| issues(&repo.run("sub", args, &[]));
    assert_eq!(run(&["--new-from-rev=HEAD~"]), ["sub/n.go:5:5"]);
    fs::write(repo.root().join("root.diff"), repo.git(&["diff", "HEAD~"])).unwrap();
    fs::write(repo.root().join("sub.diff"), repo.git(&["diff", "--relative=sub", "HEAD~"])).unwrap();
    assert_eq!(run(&["--new-from-patch=../root.diff"]), [""; 0]);
    assert_eq!(run(&["--new-from-patch", "../sub.diff"]), ["sub/n.go:5:5"]);
    assert_eq!(repo.issues(&["--new-from-patch=root.diff"]), COMMIT);
}

#[test]
fn a_patch_in_the_environment_wins_over_git() {
    let repo = Repo::new("");
    let env = [("GOLANGCI_DIFF_PROCESSOR_PATCH", "+++ b/a.go\n@@ -1 +7,2 @@\n+x\n+y\n")];
    let want = ["a.go:7:1", "a.go:8:2"];
    assert_eq!(issues(&repo.run(".", &[], &env)), want);
    assert_eq!(issues(&repo.run(".", &["--new-from-rev=HEAD"], &env)), want);
}

/// The processor fails, and golangci's runner keeps what went into it.
#[test]
fn a_diff_that_cannot_be_read_keeps_every_issue() {
    let repo = Repo::new("");
    for (flag, why) in [
        ("--new-from-rev=nope", "can't prepare diff by revgrep: could not read git repo: error executing \\\"git diff --color=never --no-ext-diff"),
        ("--new-from-merge-base=nope", "can't prepare diff by revgrep: could not read git repo: error executing \\\"git merge-base nope HEAD\\\": exit status 128: fatal: "),
        ("--new-from-patch=nope.diff", "can't read from patch file nope.diff: open nope.diff: "),
    ] {
        let out = repo.run(".", &[flag], &[]);
        assert_eq!(issues(&out), ALL, "{flag}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        let want = format!(
            "level=warning msg=\"[runner] Can't process results by diff processor: {why}"
        );
        assert!(stderr.contains(&want), "{flag}\n{stderr}");
    }
}

#[test]
fn a_typecheck_error_is_never_hidden() {
    let repo = Repo::new("");
    repo.write("bad.go", "package x\n\nvar q int = \"s\"\n");
    repo.commit();
    assert_eq!(repo.issues(&["--new-from-rev=HEAD"]), ["a.go:1:0"]);
}

/// The user's diff settings do not change the patch's shape, but for the
/// context.
#[test]
fn git_config_does_not_hide_changes() {
    let repo = Repo::new("");
    for (key, value) in [
        ("diff.noprefix", "true"),
        ("diff.mnemonicPrefix", "true"),
        ("color.ui", "always"),
        ("diff.context", "0"),
    ] {
        repo.git(&["config", key, value]);
    }
    assert_eq!(repo.issues(&["--new-from-rev=HEAD~"]), ["a.go:8:2", "sub/n.go:5:5"]);
}

#[test]
fn fix_leaves_old_lines_alone_and_can_be_turned_off() {
    let repo = Repo::new("issues: {fix: true, new-from-rev: HEAD}");
    repo.edit("a.go", "\"1\"", "\"recieve\"");
    repo.commit();
    repo.edit("a.go", "\"4\"", "\"recieve\"");
    let before = repo.read("a.go");
    assert_eq!(repo.issues(&["--fix=false"]), ["a.go:9:5"]);
    assert_eq!(repo.read("a.go"), before);
    // errcheck's issue is what is left on the fixed line.
    assert_eq!(repo.issues(&[]), ["a.go:9:5"]);
    assert_eq!(repo.read("a.go"), before.replace("(\"recieve\")\n}", "(\"receive\")\n}"));
}

#[test]
fn uniq_by_line_flag() {
    let repo = Repo::new("");
    repo.edit("a.go", "\"4\"", "\"recieve\"");
    assert_eq!(repo.issues(&["--new"]), ["a.go:9:5"]);
    assert_eq!(repo.issues(&["--new", "--uniq-by-line=false"]), ["a.go:9:5", "a.go:9:5"]);
}

/// The formatters are linters to the filter: `--fix` formats the files whose
/// issue it lets through, and no other.
#[test]
fn fix_formats_only_the_files_with_a_new_formatter_issue() {
    let repo = Repo::new("formatters: {enable: [gofmt]}");
    let ugly = |s: &str| s.replace("\tos.Remove(\"4\")", "  os.Remove(\"4\")");
    let nolint = "package x\n\nvar  N = 1 //nolint:gofmt\n";
    let (a, b) = (repo.read("a.go"), repo.read("sub/b.go"));
    repo.write("sub/b.go", &ugly(&b));
    repo.commit();
    repo.write("a.go", &ugly(&a));
    repo.write("nolint.go", nolint);
    assert_eq!(repo.issues(&["--new"]), ["a.go:9:5"]);
    assert_eq!(repo.issues(&["--new", "--uniq-by-line=false"]), ["a.go:9:5", "a.go:9:5"]);
    let abs: Vec<String> = repo.issues(&["--new", "--uniq-by-line=false", "--path-mode=abs"]);
    assert_eq!(abs.len(), 2);
    assert_eq!(abs[0], abs[1]);
    assert_eq!(repo.issues(&["--new", "--fix"]), ["a.go:9:5"]);
    assert_eq!(repo.read("a.go"), a);
    assert_eq!(repo.read("nolint.go"), nolint);
    assert_eq!(repo.read("sub/b.go"), ugly(&b));
    repo.issues(&["--fix"]);
    assert_eq!(repo.read("sub/b.go"), b);
    assert_eq!(repo.read("nolint.go"), nolint);
}

/// Every change of a file goes through the diff filter, not only the first.
#[test]
fn a_formatter_issue_is_the_first_new_change() {
    let repo = Repo::new("formatters: {enable: [gofmt]}");
    let old = "package x\n\nfunc G() {\n\tprintln( )\n\tprintln(1)\n\tprintln(2)\n\tprintln(3)\n\tprintln(4)\n}\n";
    repo.write("g.go", old);
    repo.commit();
    repo.write("g.go", &format!("{old}\nfunc H() {{\n\tprintln( 9 )\n}}\n"));
    assert_eq!(issues(&repo.run(".", &["--new-from-rev=HEAD"], &[])), ["g.go:12:6"]);
    assert_eq!(issues(&repo.run(".", &["--new-from-rev=HEAD", "--whole-files"], &[])), ["g.go:4:4"]);
}

/// nolintlint's issues are filtered like the others', also when they are the
/// only ones.
#[test]
fn an_old_unused_directive_is_filtered() {
    let repo = Repo::new("");
    let config = "version: \"2\"\nlinters:\n  default: none\n  enable: [errcheck, nolintlint]\n  settings: {nolintlint: {allow-unused: false}}\n";
    repo.write(".golangci.yml", config);
    let clean = "package x\n\nvar X int //nolint:errcheck\n";
    repo.write("a.go", clean);
    repo.write("sub/b.go", "package sub\n");
    repo.write("sub/n.go", "package sub\n");
    repo.commit();
    assert_eq!(repo.issues(&[]), ["a.go:3:0"]);
    assert_eq!(repo.issues(&["--new-from-rev=HEAD"]), [""; 0]);
    assert_eq!(repo.issues(&["--new-from-rev=HEAD", "--fix"]), [""; 0]);
    assert_eq!(repo.read("a.go"), clean);
    assert_eq!(repo.issues(&["--new-from-rev=HEAD~"]), ["a.go:3:11"]);
}
