//! `swaggo` formatter — formats swaggo/swag annotation comments.
//!
//! golangci-lint embeds a hard fork of the swag formatter
//! (`github.com/golangci/swaggoswag`): it aligns the annotations of each
//! comment group and then runs goimports. The first part is
//! [`crate::native::swaggo`], the second is [`Goimports`]. No settings are
//! exposed (golangci: "No settings available."), but see [`Swaggo::new`].

use std::borrow::Cow;

use rayon::prelude::*;

use crate::context::Basis;
use crate::godiff;
use crate::goimports::{Goimports, GoimportsOptions};
use crate::native::swaggo::{self, Edit};
use crate::runner::FormatError;
use crate::Formatter;

pub const NAME: &str = "swaggo";

/// Formatter: native port of swaggoswag's.
#[derive(Debug, Clone, Default)]
pub struct Swaggo {
    imports: Goimports,
}

impl Swaggo {
    /// `imports` is how the goimports formatter is configured, if it is enabled
    /// as well. golangci-lint keeps `local-prefixes` in a global variable of
    /// the imports package, so they apply here, too, but only then.
    pub fn new(imports: GoimportsOptions) -> Self {
        Self { imports: Goimports::new(imports) }
    }
}

fn edits(filename: &str, src: &[u8]) -> Result<Vec<Edit>, FormatError> {
    swaggo::edits(src).map_err(|message| FormatError::Message {
        formatter: NAME.to_string(),
        path: filename.to_string(),
        message,
    })
}

/// `src` with its annotations aligned.
fn align<'a>(filename: &str, src: &'a [u8]) -> Result<Cow<'a, [u8]>, FormatError> {
    let edits = edits(filename, src)?;
    Ok(if edits.is_empty() { Cow::Borrowed(src) } else { Cow::Owned(swaggo::apply(src, &edits)) })
}

impl Formatter for Swaggo {
    fn name(&self) -> &str {
        NAME
    }

    fn options_fingerprint(&self) -> String {
        self.imports.options_fingerprint()
    }

    fn outside(&self) -> String {
        self.imports.outside()
    }

    fn format(&self, filename: &str, src: &[u8]) -> Result<Vec<u8>, FormatError> {
        self.imports.format(filename, &align(filename, src)?)
    }

    fn format_or_defer(
        &self,
        filename: &str,
        src: &[u8],
    ) -> Result<Option<(Vec<u8>, Basis)>, FormatError> {
        self.imports.format_or_defer(filename, &align(filename, src)?)
    }

    fn format_deferred(&self, files: &[(&str, &[u8])]) -> Vec<Result<Vec<u8>, FormatError>> {
        // Sharing a goimports process takes files that are on disk as they are
        // to be formatted.
        let mut out: Vec<Option<Result<Vec<u8>, FormatError>>> = files
            .par_iter()
            .map(|(name, src)| match align(name, src) {
                Ok(aligned) if aligned == *src => None,
                Ok(aligned) => Some(self.imports.format(name, &aligned)),
                Err(e) => Some(Err(e)),
            })
            .collect();
        let unchanged: Vec<(&str, &[u8])> =
            files.iter().zip(&out).filter(|(_, o)| o.is_none()).map(|(f, _)| *f).collect();
        let mut answers = self.imports.format_deferred(&unchanged).into_iter();
        for slot in out.iter_mut().filter(|o| o.is_none()) {
            *slot = answers.next();
        }
        out.into_iter().map(|o| o.expect("one answer per file")).collect()
    }

    /// Not a comparison with `src`: see [`swaggo::overwritten`]. A file whose
    /// annotations keep their length is not reported at all, and in others the
    /// line is often that of the declaration below the comment.
    fn changed_lines(&self, src: &[u8], formatted: &[u8]) -> Vec<i64> {
        let old = match swaggo::edits(src) {
            Ok(edits) if !edits.is_empty() => swaggo::overwritten(src, &edits),
            _ => src.to_vec(),
        };
        if old == formatted {
            return Vec::new();
        }
        // `toDiagnostic`: the old text may have more lines than the file.
        let newlines = src.iter().filter(|&&b| b == b'\n').count();
        let last = newlines + usize::from(!src.ends_with(b"\n"));
        godiff::changes(&old, formatted).into_iter().map(|c| c.from.min(last as i64)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(src: &str) -> Vec<i64> {
        let swaggo = Swaggo::default();
        let out = swaggo.format("api.go", src.as_bytes()).unwrap();
        swaggo.changed_lines(src.as_bytes(), &out)
    }

    #[test]
    fn formats_swag_comments() {
        let src = b"package main\n\n// @Summary   Add a new pet\n// @Description  add\n// @Success 200\nfunc handler() {}\n";
        let want = "package main\n\n// @Summary\t\tAdd a new pet\n// @Description\tadd\n// @Success\t\t200\nfunc handler() {}\n";
        // golangci-lint 2.16.0 formats a test file, too.
        for name in ["api.go", "api_test.go"] {
            let out = Swaggo::default().format(name, src).unwrap();
            assert_eq!(String::from_utf8(out).unwrap(), want);
        }
    }

    #[test]
    fn goes_on_to_goimports() {
        let src = b"package p\n\nimport \"os\"\n\n// @ID   x\nfunc F() { fmt.Println() }\n";
        let out = String::from_utf8(Swaggo::default().format("p.go", src).unwrap()).unwrap();
        assert!(out.contains("import \"fmt\"\n") && !out.contains("\"os\""), "{out}");
    }

    /// Measured with golangci-lint 2.16.0 `run`.
    #[test]
    fn reported_lines_are_upstreams() {
        let doc = |tags: &str| format!("package p\n\n// A does.\n//\n{tags}func f() {{}}\n");
        assert_eq!(lines(&doc("// @Summary s\n")), [0i64; 0], "nothing when no length changes");
        assert_eq!(lines(&doc("// @Summary  s\n")), [6]);
        // `run` keeps the first of a file.
        assert_eq!(lines("package p\n\n// @Summary  s\nfunc f() {}\n"), [3, 4]);
    }
}
