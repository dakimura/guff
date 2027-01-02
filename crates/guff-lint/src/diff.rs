//! "New issues only" filtering: golangci's `Diff` processor and the parts of
//! `golangci/revgrep` (v0.8.0) it runs on.
//!
//! `issues.new`, `new-from-rev`, `new-from-merge-base`, `new-from-patch`,
//! `whole-files`, the flags of the same names, and the patch in
//! `$GOLANGCI_DIFF_PROCESSOR_PATCH`. git runs as a subprocess, in the working
//! directory: the paths of a patch are relative to it.

use std::collections::HashMap;
use std::process::{Command, Output, Stdio};

use crate::exclude::Issue;

/// `envGolangciDiffProcessorPatch`: a patch, as text.
const PATCH_ENV: &str = "GOLANGCI_DIFF_PROCESSOR_PATCH";

/// `processors.Diff`'s fields. An empty string is an unset option.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiffFilterSpec {
    pub new: bool,
    pub new_from_rev: String,
    pub new_from_merge_base: String,
    pub new_from_patch: String,
    pub whole_files: bool,
    /// [`PATCH_ENV`]'s value.
    pub patch: Vec<u8>,
}

impl DiffFilterSpec {
    /// [`PATCH_ENV`], empty when unset.
    pub fn patch_from_env() -> Vec<u8> {
        std::env::var_os(PATCH_ENV).map(|v| v.into_encoded_bytes()).unwrap_or_default()
    }

    /// Whether any option asks for the filter. `whole-files` alone does not.
    pub fn enabled(&self) -> bool {
        self.new
            || !self.new_from_rev.is_empty()
            || !self.new_from_merge_base.is_empty()
            || !self.new_from_patch.is_empty()
            || !self.patch.is_empty()
    }
}

/// The changed lines of one file, each with its position from the file's
/// first `@@`. `None` is a file that is new as a whole: no patch has it.
type FileChanges = Option<HashMap<i64, i64>>;

/// revgrep's `Checker` after `Prepare`.
#[derive(Debug, Clone, Default)]
pub struct DiffState {
    whole_files: bool,
    /// By path from the working directory, with `/`.
    changes: HashMap<String, FileChanges>,
}

impl DiffState {
    /// `Checker.IsNew`: the hunk position of `line` in `path`, if it is new.
    fn is_new(&self, path: &str, line: i64) -> Option<i64> {
        let changes = self.changes.get(path)?;
        if self.whole_files {
            return Some(line);
        }
        match changes {
            None => Some(0),
            Some(lines) => lines.get(&line).copied(),
        }
    }

    /// `Diff.Process` for one issue whose path from the working directory is
    /// `path`: whether it stays. Sets the issue's `HunkPos`.
    pub fn keep(&self, issue: &mut Issue, path: Option<&str>) -> bool {
        // "Never hide typechecking errors."
        if issue.from_linter == "typecheck" {
            return true;
        }
        match path.and_then(|p| self.is_new(p, issue.line)) {
            Some(hunk_pos) => {
                issue.hunk_pos = hunk_pos;
                true
            }
            None => false,
        }
    }
}

/// The patch `spec` selects, read. On `Err` the caller warns with it and keeps
/// every issue, as golangci's runner does for a processor that fails.
pub fn build_diff_state(spec: &DiffFilterSpec) -> Result<DiffState, String> {
    let (patch, new_files) = if !spec.new_from_patch.is_empty() {
        let path = &spec.new_from_patch;
        let patch = std::fs::read(path).map_err(|e| {
            format!("can't read from patch file {path}: open {path}: {}", go_io_error(&e))
        })?;
        (patch, Vec::new())
    } else if !spec.patch.is_empty() {
        (spec.patch.clone(), Vec::new())
    } else {
        git_patch(&spec.new_from_rev, &spec.new_from_merge_base)
            .map_err(|e| format!("can't prepare diff by revgrep: {e}"))?
    };
    let mut changes = new_files.into_iter().map(|f| (f, None)).collect();
    lines_changed(&patch, &mut changes)
        .map_err(|e| format!("can't prepare diff by revgrep: {e}"))?;
    Ok(DiffState { whole_files: spec.whole_files, changes })
}

/// `syscall.Errno.Error` for what opening a patch usually fails with.
fn go_io_error(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound if cfg!(unix) => "no such file or directory".into(),
        std::io::ErrorKind::PermissionDenied if cfg!(unix) => "permission denied".into(),
        _ => e.to_string(),
    }
}

/// `revgrep.GitPatch`: a patch, and the files git does not track. Without a
/// revision that is what is not staged, or else the last commit and whatever
/// is staged on top of it.
fn git_patch(rev: &str, merge_base: &str) -> Result<(Vec<u8>, Vec<String>), String> {
    // Upstream runs these one after the other; none depends on another.
    // Without its optional lock, `status` leaves `.git` alone: `--watch` would
    // take that write for a change.
    let status = git(&["status", "--porcelain"])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let ls = git(&["ls-files", "--others", "--exclude-standard"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let version = git(&["version"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();

    let is_repo = status.and_then(|mut c| c.wait()).is_ok_and(|s| s.success());
    let ls = ls.and_then(|c| c.wait_with_output());
    let default_prefix = version
        .and_then(|c| c.wait_with_output())
        .is_ok_and(|o| o.status.success() && has_default_prefix(&String::from_utf8_lossy(&o.stdout)));

    if !is_repo {
        return Err("no version control repository found".into());
    }
    let ls = ls.map_err(|e| format!("could not read git repo: error executing git ls-files: {e}"))?;
    if !ls.status.success() {
        return Err(format!(
            "could not read git repo: error executing git ls-files: {}",
            exit_status(&ls)
        ));
    }
    let new_files: Vec<String> = String::from_utf8_lossy(&ls.stdout)
        .split('\n')
        // A trailing `/` is an ignored directory, listed instead of its files.
        .filter(|f| !f.is_empty() && !f.ends_with('/'))
        .map(str::to_string)
        .collect();

    let mut rev = rev.to_string();
    if !merge_base.is_empty() {
        let base = checked(&["merge-base", merge_base, "HEAD"])?;
        let base = String::from_utf8_lossy(&base).trim().to_string();
        if !base.is_empty() {
            rev = base;
        }
    }

    let diff = |rev: Option<&str>| {
        let mut args = vec!["diff", "--color=never", "--no-ext-diff"];
        if default_prefix {
            args.push("--default-prefix");
        }
        args.push("--relative");
        args.extend(rev);
        args.push("--");
        checked(&args)
    };
    if !rev.is_empty() {
        return Ok((diff(Some(&rev))?, new_files));
    }
    let unstaged = diff(None)?;
    if !unstaged.is_empty() || !new_files.is_empty() {
        return Ok((unstaged, new_files));
    }
    Ok((diff(Some("HEAD~"))?, Vec::new()))
}

fn git(args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.args(args).stdin(Stdio::null());
    cmd
}

/// The stdout of a git command that has to succeed.
fn checked(args: &[&str]) -> Result<Vec<u8>, String> {
    let failed = |why: String, stderr: &[u8]| {
        format!(
            "could not read git repo: error executing {}: {why}: {}",
            guff_gostd::strconv::quote(&format!("git {}", args.join(" "))),
            String::from_utf8_lossy(stderr)
        )
    };
    let out = git(args).output().map_err(|e| failed(e.to_string(), b""))?;
    if !out.status.success() {
        return Err(failed(exit_status(&out), &out.stderr));
    }
    Ok(out.stdout)
}

/// `exec.ExitError.Error`.
fn exit_status(out: &Output) -> String {
    match out.status.code() {
        Some(code) => format!("exit status {code}"),
        None => out.status.to_string(),
    }
}

/// `isSupportedByGit(2, 41, 0)`, given `git version`'s output: a version
/// without a third number counts as too old.
fn has_default_prefix(output: &str) -> bool {
    let Some(version) = output.trim().split(' ').nth(2) else {
        return false;
    };
    let mut numbers = version.splitn(3, '.').map(|part| {
        let digits = part.len() - part.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        part[..digits].parse::<u64>().ok()
    });
    let mut next = || numbers.next().flatten();
    match (next(), next(), next()) {
        (Some(major), Some(minor), Some(_)) => (major, minor) >= (2, 41),
        _ => false,
    }
}

/// `bufio.Reader`'s default buffer size.
const READ_LINE_BUFFER: usize = 4096;

/// `Checker.linesChanged`: the new-side lines of a unified diff, by file.
///
/// Kept to upstream's reading of a patch, which is looser than the format: any
/// line starting with `+++ ` names a file, `\ No newline at end of file` counts
/// as a line, and of a line that does not fit `bufio.Reader`'s buffer only the
/// tail is seen, without its `+` or `-`. An `Err` is where upstream panics.
fn lines_changed(patch: &[u8], changes: &mut HashMap<String, FileChanges>) -> Result<(), String> {
    let mut file = String::new();
    let mut line_no: i64 = 0;
    let mut hunk_pos: i64 = 0;
    let mut current: FileChanges = None;

    let mut rest = patch;
    while !rest.is_empty() {
        // `ReadLine`, with the pieces it flags `isPrefix` skipped.
        let window = &rest[..rest.len().min(READ_LINE_BUFFER)];
        let line = match window.iter().position(|&b| b == b'\n') {
            Some(end) => {
                rest = &rest[end + 1..];
                let line = &window[..end];
                line.strip_suffix(b"\r").unwrap_or(line)
            }
            None if window.len() == READ_LINE_BUFFER => {
                // A `\r` at the end is left for the next piece: it may belong
                // to a `\r\n`.
                let end = window.len() - usize::from(window.ends_with(b"\r"));
                rest = &rest[end..];
                continue;
            }
            None => {
                rest = &[];
                window
            }
        };

        line_no += 1;
        hunk_pos += 1;

        if line.starts_with(b"+++ ") && line.len() > 4 {
            // `+++ b/` is six bytes.
            let name = line
                .get(6..)
                .ok_or_else(|| format!("bad file header {:?}", String::from_utf8_lossy(line)))?;
            if current.is_some() {
                changes.insert(std::mem::take(&mut file), current.take());
            }
            file = String::from_utf8_lossy(name).into_owned();
            line_no = 0;
            hunk_pos = -1;
            current = Some(HashMap::new());
        } else if line.starts_with(b"@@ ") {
            // `@@ -1 +2,4 @@`: the `2`.
            line_no = String::from_utf8_lossy(line)
                .split(' ')
                .nth(2)
                .and_then(|range| range.split(',').next()?.get(1..)?.parse::<i64>().ok())
                .ok_or_else(|| format!("bad hunk header {:?}", String::from_utf8_lossy(line)))?
                - 1;
        } else if line.starts_with(b"-") {
            line_no -= 1;
        } else if line.starts_with(b"+") {
            current.get_or_insert_default().entry(line_no).or_insert(hunk_pos);
        }
    }
    changes.insert(file, current);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(patch: &str) -> HashMap<String, FileChanges> {
        let mut changes = HashMap::new();
        lines_changed(patch.as_bytes(), &mut changes).unwrap();
        changes
    }

    /// The changed lines of `file`, as (line, hunk position), sorted.
    fn lines(patch: &str, file: &str) -> Vec<(i64, i64)> {
        let mut v: Vec<_> = read(patch)[file].clone().unwrap().into_iter().collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn hunk_positions_count_from_the_first_hunk_header() {
        let patch = "diff --git a/p/a.go b/p/a.go\nindex 111..222 100644\n--- a/p/a.go\n+++ b/p/a.go\n\
                     @@ -1,3 +1,4 @@\n c\n+new\n c\n c\n@@ -20,2 +21,2 @@ func F() {\n-old\n+new\n c\n";
        assert_eq!(lines(patch, "p/a.go"), [(2, 2), (21, 7)]);
    }

    #[test]
    fn a_crlf_patch_names_the_same_files() {
        let patch = "--- a/a.go\r\n+++ b/a.go\r\n@@ -1 +1 @@\r\n-x\r\n+y\r\n";
        assert_eq!(lines(patch, "a.go"), [(1, 2)]);
    }

    #[test]
    fn a_file_with_only_deletions_is_changed_without_new_lines() {
        let patch = "--- a/z.go\n+++ b/z.go\n@@ -3,1 +2,0 @@\n-gone\n";
        let mut state = DiffState { whole_files: false, changes: read(patch) };
        assert_eq!(state.is_new("z.go", 2), None);
        state.whole_files = true;
        assert_eq!(state.is_new("z.go", 2), Some(2));
    }

    /// The marker is counted as a line, so what follows it is off by one.
    #[test]
    fn the_no_newline_marker_counts_as_a_line() {
        let patch = "+++ b/a.go\n@@ -3 +3 @@\n-x\n\\ No newline at end of file\n+y\n";
        assert_eq!(lines(patch, "a.go"), [(4, 3)]);
    }

    /// An added line longer than the reader's buffer is not seen as added, but
    /// is counted.
    #[test]
    fn a_line_over_the_buffer_is_not_new() {
        let patch = |n: usize| {
            format!("+++ b/a.go\n@@ -0,0 +1,2 @@\n+{}\n+y\n", "x".repeat(n))
        };
        // With its `+` and newline the first is exactly the buffer.
        assert_eq!(lines(&patch(4094), "a.go"), [(1, 1), (2, 2)]);
        assert_eq!(lines(&patch(4095), "a.go"), [(2, 2)]);
    }

    #[test]
    fn an_untracked_file_is_new_unless_the_patch_has_it() {
        let mut changes = HashMap::from([("a.go".to_string(), None), ("b.go".to_string(), None)]);
        lines_changed(b"+++ b/b.go\n@@ -5,0 +6 @@\n+x\n", &mut changes).unwrap();
        let state = DiffState { whole_files: false, changes };
        assert_eq!(state.is_new("a.go", 4242), Some(0));
        assert_eq!(state.is_new("b.go", 6), Some(1));
        assert_eq!(state.is_new("b.go", 7), None);
        assert_eq!(state.is_new("c.go", 1), None);
    }

    #[test]
    fn a_malformed_header_is_an_error() {
        for patch in ["+++ b\n", "+++ b/a.go\n@@ nonsense\n", "@@ -1 +x @@\n"] {
            assert!(lines_changed(patch.as_bytes(), &mut HashMap::new()).is_err(), "{patch:?}");
        }
    }

    #[test]
    fn default_prefix_needs_git_2_41() {
        for (output, want) in [
            ("git version 2.41.0\n", true),
            ("git version 2.54.0 (Apple Git-157)\n", true),
            ("git version 2.47.1.windows.2\n", true),
            ("git version 3.0.0-rc1\n", true),
            ("git version 2.40.9\n", false),
            ("git version 1.99.0\n", false),
            ("git version 2.45\n", false),
            ("git version\n", false),
            ("", false),
        ] {
            assert_eq!(has_default_prefix(output), want, "{output:?}");
        }
    }

    #[test]
    fn whole_files_alone_does_not_enable_the_filter() {
        assert!(!DiffFilterSpec { whole_files: true, ..Default::default() }.enabled());
        assert!(DiffFilterSpec { new: true, ..Default::default() }.enabled());
        assert!(DiffFilterSpec { patch: b"x".to_vec(), ..Default::default() }.enabled());
        assert!(DiffFilterSpec { new_from_rev: "HEAD~".into(), ..Default::default() }.enabled());
    }
}
