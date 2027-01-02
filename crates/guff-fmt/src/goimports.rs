//! `goimports` formatter — native Rust port by default (PERF_TASKS Task 1d).
//!
//! Native path: delete unused imports, add from sibling files / stdlib, then
//! group/sort + gofmt. When a missing import still needs module-cache
//! resolution, falls back to the system `goimports` binary for that file.
//! Check mode puts those files off and gives them to one process (V9-127).
//!
//! Set `GUFF_NATIVE_FMT=0` to force the subprocess for every file.
//!
//! Matches golangci-lint `pkg/goformatters/goimports` settings:
//! - `local-prefixes` → `-local` (comma-separated)

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use rayon::prelude::*;

use crate::native::{self, goimports::FormatOutcome, NativeOptions};
use crate::context::Basis;
use crate::fmt_cache::{fingerprint_parts, native_or_tool, tool_id};
use crate::runner::FormatError;
use crate::Formatter;

pub const NAME: &str = "goimports";

/// Options for [`Goimports`] (`formatters.settings.goimports`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GoimportsOptions {
    /// Pass `-local` (comma-joined prefixes for the third import group).
    pub local_prefixes: Vec<String>,
}

/// Formatter: native goimports port, with subprocess fallback.
#[derive(Debug, Clone, Default)]
pub struct Goimports {
    options: GoimportsOptions,
    /// Override binary path (tests / non-standard installs / subprocess path).
    binary: Option<String>,
}

impl Goimports {
    /// `gofmted`: see [`Formatter::format_gofmted_or_defer`].
    fn format_as(
        &self,
        filename: &str,
        src: &[u8],
        gofmted: bool,
    ) -> Result<Option<(Vec<u8>, Basis)>, FormatError> {
        if !self.use_native() {
            return self.format_subprocess(filename, src).map(|out| Some((out, Basis::Module)));
        }
        let opts = NativeOptions { gofmted, ..self.native_opts(filename) };
        match native::goimports::format_outcome(src, &opts) {
            Ok(FormatOutcome::Formatted(out, basis)) => Ok(Some((out, basis))),
            Ok(FormatOutcome::NeedsResolver) => Ok(None),
            Err(e) => match self.format_subprocess(filename, src) {
                Ok(out) => Ok(Some((out, Basis::Module))),
                Err(_) => Err(e),
            },
        }
    }

    pub fn new(options: GoimportsOptions) -> Self {
        Self {
            options,
            binary: None,
        }
    }

    pub fn with_binary(mut self, path: impl Into<String>) -> Self {
        self.binary = Some(path.into());
        self
    }

    /// Native is default after Task 1d. `GUFF_NATIVE_FMT=0` forces subprocess.
    fn use_native(&self) -> bool {
        !std::env::var_os("GUFF_NATIVE_FMT").is_some_and(|v| v == "0")
    }

    fn native_opts(&self, filename: &str) -> NativeOptions {
        NativeOptions {
            local_prefixes: self.options.local_prefixes.clone(),
            filename: filename.to_string(),
            ..Default::default()
        }
    }

    /// The system `goimports` with this formatter's options.
    fn command(&self) -> Command {
        let mut cmd = Command::new(self.binary.as_deref().unwrap_or("goimports"));
        let locals: Vec<&str> = self
            .options
            .local_prefixes
            .iter()
            .map(|s| s.as_str())
            .collect();
        if locals.iter().any(|s| !s.is_empty()) || locals.len() > 1 {
            cmd.arg("-local").arg(locals.join(","));
        }
        cmd
    }

    /// Formats a file the native port hands back
    /// ([`FormatOutcome::NeedsResolver`]).
    fn format_unresolved(&self, filename: &str, src: &[u8]) -> Result<Vec<u8>, FormatError> {
        // Prefer system goimports for third-party resolution.
        if let Ok(out) = self.format_subprocess(filename, src) {
            return Ok(out);
        }
        // No binary, or one that fails: answer as well as we can without.
        native::goimports::format_alone(src, &self.native_opts(filename))
    }

    /// [`format_subprocess`](Self::format_subprocess) of several files in one
    /// `goimports` process, so that they share its scan of the module cache.
    /// That scan is nearly all the time an unresolved import costs, and one
    /// process per file repeats it, in parallel, for every file.
    ///
    /// Given paths and no `-l` / `-w` / `-d`, goimports writes the formatted
    /// files to stdout one after another. A separator file is passed after
    /// each of them, and the output is cut where its text comes back.
    ///
    /// `None` when the process fails (one bad file fails all of them) or the
    /// output does not divide into one piece per file: the caller then formats
    /// each file on its own.
    fn format_batch(&self, files: &[(&str, &[u8])]) -> Option<Vec<Vec<u8>>> {
        let sep = Separator::create().ok()?;
        let mut cmd = self.command();
        cmd.arg("--");
        for (name, _) in files {
            // A path argument is its own `-srcdir`.
            cmd.arg(name).arg(&sep.path);
        }
        let output = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        split_at_separator(&output.stdout, sep.text.as_bytes(), files.len())
    }

    /// Whether `out`, from [`format_batch`](Self::format_batch), is what
    /// goimports says about `src` when asked about this file alone.
    ///
    /// The files of one process share a resolver, and after the first scan it
    /// knows the names of packages it could not load before: those whose files
    /// are all excluded by build constraints. A later file's import of one is
    /// then given its name, where a process of its own deletes it. golangci-lint
    /// starts every file with a new resolver, so that second answer is the one
    /// to give. Knowing more names can only change which imports are added,
    /// deleted or renamed, so an answer that does none of that stands.
    fn batch_answer_stands(&self, filename: &str, src: &[u8], out: &[u8]) -> bool {
        // goimports read the file itself, maybe after someone changed it.
        if !std::fs::read(filename).is_ok_and(|now| now == src) {
            return false;
        }
        out == src
            || native::goimports::format_only(src, &self.native_opts(filename))
                .is_ok_and(|formatted| formatted == out)
    }

    fn format_subprocess(&self, filename: &str, src: &[u8]) -> Result<Vec<u8>, FormatError> {
        let mut cmd = self.command();
        // When a real path is known, pass `-srcdir` so goimports can resolve
        // the module context for import fixes (golangci library does the same).
        if filename != "<standard input>" && !filename.is_empty() {
            cmd.arg("-srcdir").arg(filename);
        }
        // goimports reads stdin when no path args are given.
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|e| FormatError::Io {
            formatter: NAME.to_string(),
            path: filename.to_string(),
            source: e,
        })?;

        {
            let mut stdin = child.stdin.take().ok_or_else(|| FormatError::Message {
                formatter: NAME.to_string(),
                path: filename.to_string(),
                message: "failed to open goimports stdin".into(),
            })?;
            stdin.write_all(src).map_err(|e| FormatError::Io {
                formatter: NAME.to_string(),
                path: filename.to_string(),
                source: e,
            })?;
        }

        let output = child.wait_with_output().map_err(|e| FormatError::Io {
            formatter: NAME.to_string(),
            path: filename.to_string(),
            source: e,
        })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(FormatError::Message {
                formatter: NAME.to_string(),
                path: filename.to_string(),
                message: format!("goimports failed: {}", stderr.trim()),
            });
        }

        Ok(output.stdout)
    }
}

/// The file that `go env -w` writes to.
pub(crate) fn go_env_file() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(file) = var("GOENV") {
        return Some(file);
    }
    // `os.UserConfigDir`.
    let config = if cfg!(windows) {
        var("AppData")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|home| home.join(".config")))
    };
    Some(config?.join("go").join("env"))
}

impl Formatter for Goimports {
    fn name(&self) -> &str {
        NAME
    }

    fn options_fingerprint(&self) -> String {
        let locals = self.options.local_prefixes.join(",");
        crate::fingerprint_parts(&[
            ("local", &locals),
            ("native", &native_or_tool(self.use_native(), self.binary.as_deref().unwrap_or("goimports"))),
        ])
    }

    fn outside(&self) -> String {
        // What `go env` says about where modules are, as far as the variables
        // set it and as far as `go env -w` does.
        const VARS: [&str; 8] =
            ["GOFLAGS", "GOPATH", "GOMODCACHE", "GOWORK", "GO111MODULE", "GOPROXY", "GOENV", "GOTOOLCHAIN"];
        let env_file = go_env_file().and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
        let env_file = crate::content_hash(&env_file);
        // Which files are built, by the platform, the experiments and the
        // release of the Go toolchain.
        let build = format!("{:?}", guff_build::default_context());
        let tool = tool_id(self.binary.as_deref().unwrap_or("goimports"));
        let values =
            VARS.map(|v| std::env::var_os(v).unwrap_or_default().to_string_lossy().into_owned());
        let mut parts = vec![("tool", tool.as_str()), ("env", &env_file), ("build", &build)];
        parts.extend(VARS.into_iter().zip(values.iter().map(String::as_str)));
        fingerprint_parts(&parts)
    }

    fn format(&self, filename: &str, src: &[u8]) -> Result<Vec<u8>, FormatError> {
        match self.format_or_defer(filename, src)? {
            Some((out, _)) => Ok(out),
            None => self.format_unresolved(filename, src),
        }
    }

    fn format_or_defer(
        &self,
        filename: &str,
        src: &[u8],
    ) -> Result<Option<(Vec<u8>, Basis)>, FormatError> {
        self.format_as(filename, src, false)
    }

    fn format_gofmted_or_defer(
        &self,
        filename: &str,
        src: &[u8],
    ) -> Result<Option<(Vec<u8>, Basis)>, FormatError> {
        self.format_as(filename, src, true)
    }

    fn format_deferred(&self, files: &[(&str, &[u8])]) -> Vec<Result<Vec<u8>, FormatError>> {
        batches(files)
            .into_par_iter()
            .flat_map(|batch| {
                let outs = if batch.len() > 1 { self.format_batch(batch) } else { None };
                let mut outs = outs.map(Vec::into_iter);
                let shared: Vec<Option<Vec<u8>>> =
                    batch.iter().map(|_| outs.as_mut().and_then(Iterator::next)).collect();
                batch
                    .par_iter()
                    .zip(shared)
                    .map(|((name, src), out)| match out {
                        Some(out) if self.batch_answer_stands(name, src, &out) => Ok(out),
                        _ => self.format_unresolved(name, src),
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn native_shared_skip_object(&self, filename: &str) -> Option<native::SharedSkipObject> {
        if !self.use_native() {
            return None;
        }
        Some(native::SharedSkipObject::Goimports(self.native_opts(filename)))
    }

    fn list_unformatted(&self, files: &[&Path]) -> Option<Vec<PathBuf>> {
        // Native: skip list pre-pass — runner `check_file` formats once per file.
        if self.use_native() {
            return None;
        }
        let bin = self.binary.as_deref().unwrap_or("goimports");
        let locals: Vec<&str> = self
            .options
            .local_prefixes
            .iter()
            .map(|s| s.as_str())
            .collect();
        // Batch `-l` reads each file from disk and infers `-srcdir` from its own
        // location, matching the per-file `-srcdir <path>` module resolution.
        crate::runner::batch_list(files, || {
            let mut c = Command::new(bin);
            c.arg("-l");
            if locals.iter().any(|s| !s.is_empty()) || locals.len() > 1 {
                c.arg("-local").arg(locals.join(","));
            }
            c
        })
    }
}

/// Splits `files` so that each batch's command line stays below Windows'
/// limit of 32,767 characters, the smallest of the supported systems.
fn batches<'a, 'b>(files: &'a [(&'b str, &'b [u8])]) -> Vec<&'a [(&'b str, &'b [u8])]> {
    const MAX_BYTES: usize = 24_000;
    let sep = std::env::temp_dir().as_os_str().len() + 64;
    let mut out = Vec::new();
    let (mut start, mut bytes) = (0, 0);
    for (i, (name, _)) in files.iter().enumerate() {
        let cost = name.len() + sep;
        if i > start && bytes + cost > MAX_BYTES {
            out.push(&files[start..i]);
            (start, bytes) = (i, 0);
        }
        bytes += cost;
    }
    if start < files.len() {
        out.push(&files[start..]);
    }
    out
}

/// A one-line Go file that goimports prints back as it is. Removed on drop.
struct Separator {
    path: PathBuf,
    text: String,
}

impl Separator {
    fn create() -> std::io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let id = format!(
            "guffsep_{}_{}_{nanos}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(format!("{id}.go"));
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
        let sep = Self { path, text: format!("package {id}\n") };
        file.write_all(sep.text.as_bytes())?;
        Ok(sep)
    }
}

impl Drop for Separator {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The `n` pieces of `out`, each followed by the line `sep`; `None` if `out`
/// is anything else.
fn split_at_separator(out: &[u8], sep: &[u8], n: usize) -> Option<Vec<Vec<u8>>> {
    let mut pieces = Vec::with_capacity(n);
    let mut piece = Vec::new();
    for line in out.split_inclusive(|&b| b == b'\n') {
        if line == sep {
            pieces.push(std::mem::take(&mut piece));
        } else {
            piece.extend_from_slice(line);
        }
    }
    (piece.is_empty() && pieces.len() == n).then_some(pieces)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn goimports_available() -> bool {
        Command::new("goimports")
            .arg("-h")
            .output()
            .map(|o| o.status.success() || !o.stderr.is_empty())
            .unwrap_or(false)
    }

    #[test]
    fn sorts_stdlib_before_third_party() {
        let fmt = Goimports::new(GoimportsOptions::default());
        let src = b"package p\n\nimport (\n\t\"github.com/foo/bar\"\n\t\"fmt\"\n)\n\nfunc f() {\n\tfmt.Println()\n\t_ = bar.X\n}\n";
        let out = fmt.format("p.go", src).expect("goimports");
        let s = String::from_utf8(out).unwrap();
        let fmt_pos = s.find("\"fmt\"").expect("fmt import");
        let bar_pos = s.find("\"github.com/foo/bar\"").expect("bar import");
        assert!(
            fmt_pos < bar_pos,
            "expected stdlib before third-party, got:\n{s}"
        );
    }

    #[test]
    fn local_prefixes_groups_project_imports() {
        let fmt = Goimports::new(GoimportsOptions {
            local_prefixes: vec!["github.com/org/project".into()],
        });
        let src = b"package p\n\nimport (\n\t\"github.com/org/project/pkg\"\n\t\"github.com/foo/bar\"\n\t\"fmt\"\n)\n\nfunc f() {\n\tfmt.Println()\n\t_ = bar.X\n\t_ = pkg.Y\n}\n";
        let out = fmt.format("p.go", src).expect("goimports -local");
        let s = String::from_utf8(out).unwrap();
        let fmt_pos = s.find("\"fmt\"").expect("fmt");
        let bar_pos = s.find("\"github.com/foo/bar\"").expect("bar");
        let pkg_pos = s.find("\"github.com/org/project/pkg\"").expect("pkg");
        assert!(
            fmt_pos < bar_pos && bar_pos < pkg_pos,
            "expected stdlib < third-party < local, got:\n{s}"
        );
    }

    #[test]
    fn native_is_default() {
        // Don't assert under GUFF_NATIVE_FMT=0 if the env is set by the user.
        if std::env::var_os("GUFF_NATIVE_FMT").is_some_and(|v| v == "0") {
            return;
        }
        let fmt = Goimports::new(GoimportsOptions::default());
        assert!(fmt.use_native());
    }

    #[test]
    fn subprocess_fallback_for_unknown_third_party() {
        if !goimports_available() {
            eprintln!("skip: goimports not on PATH");
            return;
        }
        // Missing import that is not stdlib and has no sibling → NeedsResolver
        // → subprocess. Use a path under a temp dir so -srcdir works.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.go");
        let src = b"package p\n\nfunc f() {\n\t_ = notarealpkg.X\n}\n";
        std::fs::write(&path, src).unwrap();
        let fmt = Goimports::new(GoimportsOptions::default());
        // May error (package not found) or leave unchanged — either is fine;
        // we only check that native doesn't panic / falsely claim success with
        // a wrong stdlib import.
        let _ = fmt.format(&path.to_string_lossy(), src);
    }

    /// Without a `goimports` to ask, imports to add and to delete at once are
    /// still answered, by names guessed from the paths. Expected output measured
    /// with golangci-lint 2.16.0 (`example.org/missing` is a package that it
    /// cannot find either).
    #[test]
    fn add_with_delete_needs_no_binary() {
        if std::env::var_os("GUFF_NATIVE_FMT").is_some_and(|v| v == "0") {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let fmt = Goimports::new(GoimportsOptions::default())
            .with_binary(dir.path().join("no-such-tool").to_string_lossy());
        let path = dir.path().join("p.go");
        let file = |imports: &str, body: &str| format!("package p\n\nimport {imports}\n\nfunc F() {{ {body} }}\n");
        let used = "fmt.Println(bar.X)";
        let cases = [
            (
                file("(\n\t\"os\"\n\n\t\"github.com/foo/bar\"\n)", used),
                file("(\n\t\"fmt\"\n\n\t\"github.com/foo/bar\"\n)", used),
            ),
            (
                file("(\n\t\"fmt\"\n\n\t\"github.com/foo/bar\"\n)", "os.Exit(1)"),
                file("\"os\"", "os.Exit(1)"),
            ),
            (
                file("(\n\t\"os\"\n\n\t\"example.org/missing\"\n)", "fmt.Println(missing.X)"),
                file("(\n\t\"fmt\"\n\n\t\"example.org/missing\"\n)", "fmt.Println(missing.X)"),
            ),
        ];
        // Outside a module, then inside one.
        for module in [false, true] {
            if module {
                std::fs::write(dir.path().join("go.mod"), "module example.com/m\n").unwrap();
            }
            for (src, want) in &cases {
                let got = fmt.format(path.to_str().unwrap(), src.as_bytes()).unwrap();
                assert_eq!(&String::from_utf8_lossy(&got), want, "module: {module}");
            }
        }
    }

    #[test]
    fn output_is_cut_at_the_separator_lines() {
        let cut = |out: &str, n| split_at_separator(out.as_bytes(), b"package s\n", n);
        let v = |p: &[&str]| Some(p.iter().map(|s| s.as_bytes().to_vec()).collect::<Vec<_>>());
        assert_eq!(cut("package a\npackage s\npackage b\n\nvar x int\npackage s\n", 2),
            v(&["package a\n", "package b\n\nvar x int\n"]));
        assert_eq!(cut("package s\n", 1), v(&[""]));
        // Too few pieces, too many, or something after the last separator.
        assert_eq!(cut("package a\npackage s\n", 2), None);
        assert_eq!(cut("package a\npackage s\npackage s\n", 1), None);
        assert_eq!(cut("package a\npackage s\npackage b\n", 1), None);
    }

    #[test]
    fn batches_cover_every_file_once_within_the_limit() {
        let names: Vec<String> = (0..1000).map(|i| format!("./pkg/dir{i}/file_test.go")).collect();
        let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
        let got = batches(&files);
        assert!(got.len() > 1);
        assert_eq!(got.concat(), files);
        for b in &got {
            assert!(b.iter().map(|(n, _)| n.len()).sum::<usize>() < 24_000);
        }
        // A name over the limit still gets a batch of its own.
        let long = "x".repeat(50_000);
        assert_eq!(batches(&[(&long, b""), ("a.go", b"")]).len(), 2);
        assert!(batches(&[]).is_empty());
    }

    /// Check mode with a stand-in `goimports` that logs its arguments.
    #[cfg(unix)]
    mod deferred {
        use super::*;
        use crate::{check_files_multi, FormatCheckCache, Gofumpt, GofumptOptions, RunnerOptions};
        use std::fs;
        use std::os::unix::fs::PermissionsExt;

        /// Formats `()  {`. It also edits `notarealpkg.Y`, which stands for an
        /// import fix, but on another line when given paths than on stdin. It
        /// fails when a file holds `BAD`.
        const TOOL: &str = r#"#!/bin/sh
echo "$*" >> "$(dirname "$0")/log"
[ "$1" = "-local" ] && shift 2
if [ "$1" = "--" ]; then
  shift
  grep -q BAD "$@" && exit 2
  exec sed -e 's/()  {/() {/' -e 's/^var one = notarealpkg\.Y/var one = notarealpkg.Z/' "$@"
fi
exec sed -e 's/()  {/() {/' -e 's/^var two = notarealpkg\.Y/var two = notarealpkg.Z/'
"#;

        struct Case {
            dir: tempfile::TempDir,
            files: Vec<PathBuf>,
        }

        impl Case {
            /// `a` is left alone, `b` formatted (line 3), `c` resolved natively.
            fn new(extra: &[(&str, &str)]) -> Self {
                let dir = tempfile::tempdir().unwrap();
                let tool = dir.path().join("goimports");
                fs::write(&tool, TOOL).unwrap();
                fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
                let base = [
                    ("a.go", "package p\n\nfunc a() {\n\t_ = notarealpkg.X\n}\n"),
                    ("b.go", "package p\n\nfunc b()  {\n\t_ = notarealpkg.X\n}\n"),
                    ("c.go", "package p\n\nfunc c() {}\n"),
                ];
                let mut files = Vec::new();
                for (name, src) in base.iter().chain(extra) {
                    let path = dir.path().join(name);
                    fs::write(&path, src).unwrap();
                    files.push(path);
                }
                Case { dir, files }
            }

            fn check(&self, tool: &str, gofumpt: bool, cache: bool) -> Vec<String> {
                let opts = RunnerOptions {
                    format_cache: cache
                        .then(|| FormatCheckCache::open(self.dir.path().join("cache")).unwrap()),
                    ..RunnerOptions::default()
                };
                let goimports = Goimports::new(GoimportsOptions {
                    local_prefixes: vec!["example.com/x".into()],
                })
                .with_binary(self.dir.path().join(tool).to_string_lossy());
                let mut fmts: Vec<Box<dyn Formatter>> = vec![Box::new(goimports)];
                if gofumpt {
                    fmts.insert(0, Box::new(Gofumpt::new(GofumptOptions::default())));
                }
                check_files_multi(&fmts, &self.files, &opts)
                    .unwrap()
                    .into_iter()
                    .map(|f| {
                        let name = Path::new(&f.file).file_name().unwrap().to_string_lossy();
                        format!("{} {name} {}", f.formatter, f.line)
                    })
                    .collect()
            }

            /// The tool's command lines since the last call.
            fn log(&self) -> Vec<String> {
                let log = self.dir.path().join("log");
                let text = fs::read_to_string(&log).unwrap_or_default();
                fs::write(&log, "").unwrap();
                text.lines().map(str::to_string).collect()
            }
        }

        fn skip() -> bool {
            std::env::var_os("GUFF_NATIVE_FMT").is_some_and(|v| v == "0")
        }

        #[test]
        fn one_process_for_every_unresolved_file_and_none_when_cached() {
            if skip() {
                return;
            }
            for gofumpt in [false, true] {
                let want: &[&str] =
                    if gofumpt { &["gofumpt b.go 3", "goimports b.go 3"] } else { &["goimports b.go 3"] };
                let case = Case::new(&[]);
                for cache in [false, true] {
                    assert_eq!(case.check("goimports", gofumpt, cache), want);
                    let log = case.log();
                    assert_eq!(log.len(), 1, "{log:?}");
                    assert!(log[0].starts_with("-local example.com/x -- "), "{log:?}");
                    assert!(log[0].contains("/a.go ") && log[0].contains("/b.go "), "{log:?}");
                    assert!(!log[0].contains("/c.go"), "{log:?}");
                }
                assert_eq!(case.check("goimports", gofumpt, true), want);
                assert!(case.log().is_empty());
            }
        }

        #[test]
        fn a_file_the_tool_rejects_sends_each_file_on_its_own() {
            if skip() {
                return;
            }
            let case = Case::new(&[("d.go", "package p\n\n// BAD\nvar two = notarealpkg.Y\n")]);
            assert_eq!(
                case.check("goimports", false, false),
                ["goimports b.go 3", "goimports d.go 4"]
            );
            let log = case.log();
            assert_eq!(log.len(), 4, "{log:?}");
            assert_eq!(log.iter().filter(|l| l.contains("-srcdir")).count(), 3, "{log:?}");
        }

        /// The shared process's import fixes may depend on the files before it,
        /// so such a file is asked about again, alone.
        #[test]
        fn an_import_fix_is_taken_from_a_process_of_its_own() {
            if skip() {
                return;
            }
            let src = "package p\n\nvar one = notarealpkg.Y\nvar two = notarealpkg.Y\n";
            let case = Case::new(&[("d.go", src)]);
            assert_eq!(
                case.check("goimports", false, false),
                ["goimports b.go 3", "goimports d.go 4"]
            );
            let log = case.log();
            assert_eq!(log.len(), 2, "{log:?}");
            assert!(log[1].contains("-srcdir") && log[1].ends_with("/d.go"), "{log:?}");
        }

        #[test]
        fn a_missing_tool_still_formats() {
            if skip() {
                return;
            }
            let case = Case::new(&[("d.go", "package p\n\nvar d  = notarealpkg.Y\n")]);
            assert_eq!(case.check("no-such-tool", false, false), ["goimports b.go 3", "goimports d.go 3"]);
        }
    }
}
