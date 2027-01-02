//! `gci` formatter — native Rust port by default (PERF_TASKS Task 1e).
//!
//! Matches golangci-lint `pkg/goformatters/gci` / `formatters.settings.gci`:
//! - `sections` → repeated `-s` / `--section`
//! - `custom-order` → `--custom-order`
//! - `no-lex-order` → `--no-lex-order`
//! - `no-inline-comments` / `no-prefix-comments` → post-processing on the
//!   formatted import block (the gci 0.14 `print` CLI does not expose these, so
//!   we strip the comments ourselves to match the gci library behavior).
//!
//! Default sections are `standard` / `default` (golangci default).
//!
//! Native path is default after prometheus harness PASS. Set `GUFF_NATIVE_FMT=0`
//! to force the system `gci` binary. `gci print` requires a file path (no stdin),
//! so the subprocess path stages `src` into a temp `.go` file.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::native::{self, NativeOptions};
use crate::fmt_cache::native_or_tool;
use crate::runner::FormatError;
use crate::{Basis, Formatter};

pub const NAME: &str = "gci";

/// Options for [`Gci`] (`formatters.settings.gci`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GciOptions {
    /// Section list (`-s`). Empty → golangci/gci default `["standard", "default"]`.
    pub sections: Vec<String>,
    /// Pass `--custom-order` (section order follows `sections`).
    pub custom_order: bool,
    /// Pass `--no-lex-order`.
    pub no_lex_order: bool,
    /// Strip inline comments in the import block (post-processed; CLI gap).
    pub no_inline_comments: bool,
    /// Strip standalone prefix comments in the import block (post-processed).
    pub no_prefix_comments: bool,
}

impl Default for GciOptions {
    fn default() -> Self {
        Self {
            sections: vec!["standard".into(), "default".into()],
            custom_order: false,
            no_lex_order: false,
            no_inline_comments: false,
            no_prefix_comments: false,
        }
    }
}

/// Formatter: native gci port, with subprocess fallback.
#[derive(Debug, Clone, Default)]
pub struct Gci {
    options: GciOptions,
    /// The module that the `localmodule` section stands for, if there is one.
    local_module: Option<String>,
    /// Override binary path (tests / non-standard installs / subprocess path).
    binary: Option<String>,
}

impl Gci {
    pub fn new(options: GciOptions) -> Self {
        let local_module = if uses_local_module(&options) { native::gci::local_module() } else { None };
        Self {
            options,
            local_module,
            binary: None,
        }
    }

    /// The error upstream ends the run with when a section is not one, or when
    /// there is a `localmodule` section and no module for it.
    pub(crate) fn check_sections(&self) -> Result<(), FormatError> {
        if let Some(message) = native::gci::invalid_sections(&self.options.sections) {
            return Err(FormatError::Message {
                formatter: NAME.to_string(),
                path: "creating formatter".into(),
                message,
            });
        }
        if self.local_module.is_none() && uses_local_module(&self.options) {
            return Err(FormatError::Message {
                formatter: NAME.to_string(),
                path: "go.mod".into(),
                message: native::gci::NO_LOCAL_MODULE.into(),
            });
        }
        Ok(())
    }

    pub fn with_binary(mut self, path: impl Into<String>) -> Self {
        self.binary = Some(path.into());
        self
    }

    fn use_native(&self) -> bool {
        !std::env::var_os("GUFF_NATIVE_FMT").is_some_and(|v| v == "0")
    }

    fn native_opts(&self, filename: &str) -> NativeOptions {
        NativeOptions {
            gci_sections: if self.options.sections.is_empty() {
                vec!["standard".into(), "default".into()]
            } else {
                self.options.sections.clone()
            },
            gci_custom_order: self.options.custom_order,
            gci_no_lex_order: self.options.no_lex_order,
            gci_local_module: self.local_module.clone(),
            filename: filename.to_string(),
            ..Default::default()
        }
    }
}

fn uses_local_module(options: &GciOptions) -> bool {
    // An empty one makes them the default sections.
    !options.sections.iter().any(String::is_empty)
        && options.sections.iter().any(|s| s.eq_ignore_ascii_case("localmodule"))
}

impl Formatter for Gci {
    fn name(&self) -> &str {
        NAME
    }

    fn options_fingerprint(&self) -> String {
        let sections = if self.options.sections.is_empty() {
            "standard,default".to_string()
        } else {
            self.options.sections.join(",")
        };
        crate::fingerprint_parts(&[
            ("sections", &sections),
            ("local_module", self.local_module.as_deref().unwrap_or("")),
            (
                "custom_order",
                if self.options.custom_order { "1" } else { "0" },
            ),
            (
                "no_lex_order",
                if self.options.no_lex_order { "1" } else { "0" },
            ),
            (
                "no_inline",
                if self.options.no_inline_comments {
                    "1"
                } else {
                    "0"
                },
            ),
            (
                "no_prefix",
                if self.options.no_prefix_comments {
                    "1"
                } else {
                    "0"
                },
            ),
            ("native", &native_or_tool(self.use_native(), self.binary.as_deref().unwrap_or("gci"))),
        ])
    }

    fn format(&self, filename: &str, src: &[u8]) -> Result<Vec<u8>, FormatError> {
        self.format_as(filename, src, false)
    }

    fn format_gofmted_or_defer(
        &self,
        filename: &str,
        src: &[u8],
    ) -> Result<Option<(Vec<u8>, Basis)>, FormatError> {
        self.format_as(filename, src, true).map(|out| Some((out, Basis::Source)))
    }

    fn refuses(&self, filename: &str, src: &[u8], formatted: &[u8]) -> Option<String> {
        const EMPTIED: &[u8] = b"import ()";
        if !formatted.windows(EMPTIED.len()).any(|w| w == EMPTIED) {
            return None;
        }
        let import = native::gci::tied_import(src, &self.native_opts(filename))?;
        Some(format!(
            "two of the sections {:?} match the import {import} equally well, for which gci \
             deletes all imports; the file is left as it is",
            self.options.sections,
        ))
    }

    fn native_shared_skip_object(&self, filename: &str) -> Option<native::SharedSkipObject> {
        if !self.use_native() {
            return None;
        }
        // Comment stripping is applied in `format`; keep that path for parity.
        if self.options.no_inline_comments || self.options.no_prefix_comments {
            return None;
        }
        Some(native::SharedSkipObject::Gci(self.native_opts(filename)))
    }

    // No `list_unformatted`: `gci list` does not name a file whose imports are
    // right but which is not gofmt'd, and golangci-lint reports that one too.
}

impl Gci {
    /// `gofmted`: see [`Formatter::format_gofmted_or_defer`].
    fn format_as(
        &self,
        filename: &str,
        src: &[u8],
        gofmted: bool,
    ) -> Result<Vec<u8>, FormatError> {
        let out = if self.use_native() {
            let opts = NativeOptions { gofmted, ..self.native_opts(filename) };
            native::format(native::NativeKind::Gci, src, &opts)?
        } else {
            // The binary leaves a file with at most one import as it is;
            // golangci-lint's wrapper formats every file (`native::gci`).
            let out = self.format_subprocess(filename, src)?;
            native::format(native::NativeKind::Gofmt, &out, &NativeOptions {
                filename: filename.to_string(),
                ..Default::default()
            })?
        };

        if self.options.no_inline_comments || self.options.no_prefix_comments {
            Ok(strip_import_comments(
                &out,
                self.options.no_inline_comments,
                self.options.no_prefix_comments,
            ))
        } else {
            Ok(out)
        }
    }

    fn format_subprocess(&self, filename: &str, src: &[u8]) -> Result<Vec<u8>, FormatError> {
        let bin = self.binary.as_deref().unwrap_or("gci");
        let temp = stage_temp(filename, src)?;
        let _guard = TempGuard(temp.clone());

        let mut cmd = Command::new(bin);
        cmd.arg("print");
        let sections = if self.options.sections.is_empty() {
            &["standard".to_string(), "default".to_string()][..]
        } else {
            &self.options.sections[..]
        };
        for section in sections {
            if !section.is_empty() {
                cmd.arg("-s").arg(section);
            }
        }
        if self.options.custom_order {
            cmd.arg("--custom-order");
        }
        if self.options.no_lex_order {
            cmd.arg("--no-lex-order");
        }
        cmd.arg(&temp);
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

        let output = cmd.output().map_err(|e| FormatError::Io {
            formatter: NAME.to_string(),
            path: filename.to_string(),
            source: e,
        })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(FormatError::Message {
                formatter: NAME.to_string(),
                path: filename.to_string(),
                message: format!("gci failed: {}", stderr.trim()),
            });
        }

        Ok(output.stdout)
    }
}

/// Remove inline and/or standalone prefix comments inside the `import ( … )`
/// block, mirroring the gci `NoInlineComments` / `NoPrefixComments` options.
fn strip_import_comments(src: &[u8], no_inline: bool, no_prefix: bool) -> Vec<u8> {
    let text = String::from_utf8_lossy(src);
    let trailing_newline = text.ends_with('\n');
    let mut out: Vec<String> = Vec::new();
    let mut in_block = false;

    for line in text.lines() {
        let trimmed = line.trim_start();
        if !in_block {
            if trimmed.starts_with("import (") {
                in_block = true;
            }
            out.push(line.to_string());
            continue;
        }

        // Inside `import ( … )`.
        if trimmed.starts_with(')') {
            in_block = false;
            out.push(line.to_string());
            continue;
        }

        let is_comment_only = trimmed.starts_with("//") || trimmed.starts_with("/*");
        if is_comment_only {
            if no_prefix {
                continue; // drop standalone prefix comment line
            }
            out.push(line.to_string());
            continue;
        }

        if no_inline {
            if let Some(stripped) = strip_inline_comment(line) {
                out.push(stripped);
                continue;
            }
        }
        out.push(line.to_string());
    }

    let mut joined = out.join("\n");
    if trailing_newline {
        joined.push('\n');
    }
    joined.into_bytes()
}

/// Strip a trailing `// …` comment from an import line, keeping the import spec.
/// Returns `None` when there is no inline comment to remove.
fn strip_inline_comment(line: &str) -> Option<String> {
    // Only strip after the closing quote of the import path so `//` inside the
    // string literal is preserved.
    let close = line.rfind('"')?;
    let after = &line[close + 1..];
    let rel = after.find("//")?;
    let cut = close + 1 + rel;
    Some(line[..cut].trim_end().to_string())
}

/// Write `src` next to `filename` when possible; otherwise system temp.
fn stage_temp(filename: &str, src: &[u8]) -> Result<PathBuf, FormatError> {
    let dir = preferred_temp_dir(filename);
    let path = unique_go_path(&dir)?;
    fs::write(&path, src).map_err(|e| FormatError::Io {
        formatter: NAME.to_string(),
        path: filename.to_string(),
        source: e,
    })?;
    Ok(path)
}

fn preferred_temp_dir(filename: &str) -> PathBuf {
    if filename != "<standard input>" && !filename.is_empty() {
        let p = Path::new(filename);
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() && parent.is_dir() {
                return parent.to_path_buf();
            }
        }
    }
    std::env::temp_dir()
}

fn unique_go_path(dir: &Path) -> Result<PathBuf, FormatError> {
    // Avoid depending on the `tempfile` crate in the library path.
    let pid = std::process::id();
    for n in 0..1000 {
        let name = format!(".guff-gci-{pid}-{n}.go");
        let path = dir.join(name);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                // File created empty; caller overwrites with write().
                let _ = f.write_all(b"");
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(FormatError::Io {
                    formatter: NAME.to_string(),
                    path: path.display().to_string(),
                    source: e,
                });
            }
        }
    }
    Err(FormatError::Message {
        formatter: NAME.to_string(),
        path: dir.display().to_string(),
        message: "failed to create temp file for gci".into(),
    })
}

struct TempGuard(PathBuf);

impl Drop for TempGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_inline_comments_in_import_block() {
        let src = b"package p\n\nimport (\n\t\"fmt\" // std\n\t\"os\"\n)\n\nfunc f() {}\n";
        let out = strip_import_comments(src, true, false);
        let s = String::from_utf8(out).unwrap();
        assert!(s.contains("\t\"fmt\"\n"), "inline comment kept:\n{s}");
        assert!(!s.contains("// std"), "inline comment not removed:\n{s}");
    }

    #[test]
    fn strip_prefix_comments_in_import_block() {
        let src =
            b"package p\n\nimport (\n\t// standard\n\t\"fmt\"\n\t\"os\"\n)\n\nfunc f() {}\n";
        let out = strip_import_comments(src, false, true);
        let s = String::from_utf8(out).unwrap();
        assert!(!s.contains("// standard"), "prefix comment not removed:\n{s}");
        assert!(s.contains("\t\"fmt\"\n"), "import spec lost:\n{s}");
    }

    #[test]
    fn keeps_comments_outside_import_block() {
        let src = b"package p\n\n// keep me\nfunc f() {} // and me\n";
        let out = strip_import_comments(src, true, true);
        let s = String::from_utf8(out).unwrap();
        assert!(s.contains("// keep me"), "doc comment removed:\n{s}");
        assert!(s.contains("// and me"), "code comment removed:\n{s}");
    }

    #[test]
    fn preserves_double_slash_inside_import_path() {
        let line = "\t\"example.com/a//b\"";
        assert_eq!(strip_inline_comment(line), None);
    }

    fn gci_available() -> bool {
        Command::new("gci")
            .arg("print")
            .arg("--help")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    #[test]
    fn sorts_stdlib_before_third_party() {
        if !gci_available() {
            eprintln!("skip: gci not on PATH");
            return;
        }
        let fmt = Gci::new(GciOptions::default());
        let src = b"package p\n\nimport (\n\t\"github.com/foo/bar\"\n\t\"fmt\"\n)\n\nfunc f() {\n\tfmt.Println()\n\t_ = bar.X\n}\n";
        let out = fmt.format("p.go", src).expect("gci");
        let s = String::from_utf8(out).unwrap();
        let fmt_pos = s.find("\"fmt\"").expect("fmt import");
        let bar_pos = s.find("\"github.com/foo/bar\"").expect("bar import");
        assert!(
            fmt_pos < bar_pos,
            "expected stdlib before third-party, got:\n{s}"
        );
        assert!(
            s.contains("\"fmt\"\n\n\t\"github.com/foo/bar\""),
            "expected blank line between sections, got:\n{s}"
        );
    }

    #[test]
    fn custom_order_prefix_section() {
        if !gci_available() {
            eprintln!("skip: gci not on PATH");
            return;
        }
        let fmt = Gci::new(GciOptions {
            sections: vec![
                "standard".into(),
                "default".into(),
                "prefix(github.com/org/project)".into(),
            ],
            custom_order: true,
            ..Default::default()
        });
        let src = b"package p\n\nimport (\n\t\"github.com/org/project/pkg\"\n\t\"github.com/foo/bar\"\n\t\"fmt\"\n)\n\nfunc f() {\n\tfmt.Println()\n\t_ = bar.X\n\t_ = pkg.Y\n}\n";
        let out = fmt.format("p.go", src).expect("gci custom-order");
        let s = String::from_utf8(out).unwrap();
        let fmt_pos = s.find("\"fmt\"").expect("fmt");
        let bar_pos = s.find("\"github.com/foo/bar\"").expect("bar");
        let pkg_pos = s.find("\"github.com/org/project/pkg\"").expect("pkg");
        assert!(
            fmt_pos < bar_pos && bar_pos < pkg_pos,
            "expected standard < default < prefix, got:\n{s}"
        );
    }
}
