//! Meta-formatter that chains enabled formatters (golangci `MetaFormatter`).

use crate::context::Basis;
use crate::gci::{Gci, GciOptions};
use crate::gofmt::{Gofmt, GofmtOptions};
use crate::gofumpt::{Gofumpt, GofumptOptions};
use crate::goimports::{Goimports, GoimportsOptions};
use crate::golines::{Golines, GolinesOptions};
use crate::runner::FormatError;
use crate::swaggo::Swaggo;
use crate::Formatter;

/// Known formatter names (golangci-lint v2 `formatters.enable`).
pub const KNOWN_FORMATTERS: &[&str] = &["gci", "gofmt", "gofumpt", "goimports", "golines", "swaggo"];

pub fn is_formatter(name: &str) -> bool {
    KNOWN_FORMATTERS.contains(&name)
}

/// The order `MetaFormatter.Format` applies the formatters in, whatever the
/// order they are enabled in: golines and gci have the last word.
const CHAIN: [&str; 6] = ["gofmt", "gofumpt", "goimports", "swaggo", "gci", "golines"];

/// What [`MetaFormatter`] makes of a file.
pub(crate) struct Formatted {
    pub(crate) out: Vec<u8>,
    /// The formatters left out because they [`refuse`](Formatter::refuses)
    /// their own answer.
    pub(crate) refused: Vec<String>,
    /// Lines for stderr, in the order of the chain.
    pub(crate) warnings: Vec<String>,
    /// The most that the answer of any of the formatters was made from.
    pub(crate) basis: Basis,
}

impl Formatted {
    fn print_warnings(self) -> Self {
        for warning in &self.warnings {
            eprintln!("{warning}");
        }
        self
    }
}

/// Chains enabled formatters. When none are enabled, falls back to plain `gofmt`
/// (golangci falls back to `go/format.Source`).
pub struct MetaFormatter {
    formatters: Vec<Box<dyn Formatter>>,
}

impl MetaFormatter {
    /// Build from `formatters.enable` and per-formatter options.
    ///
    /// Unknown names return an error (golangci rejects invalid names).
    /// They are listed in `enable` order; [`Self::format`] has its own.
    pub fn new(
        enable: &[String],
        gofmt: GofmtOptions,
        gofumpt: GofumptOptions,
        goimports: GoimportsOptions,
        gci: GciOptions,
        golines: GolinesOptions,
    ) -> Result<Self, FormatError> {
        for name in enable {
            if !is_formatter(name) {
                return Err(FormatError::InvalidFormatter(name.clone()));
            }
        }

        let mut formatters: Vec<Box<dyn Formatter>> = Vec::new();

        for name in enable {
            match name.as_str() {
                "gofmt" => formatters.push(Box::new(Gofmt::new(gofmt.clone()))),
                "gofumpt" => formatters.push(Box::new(Gofumpt::new(gofumpt.clone()))),
                "goimports" => formatters.push(Box::new(Goimports::new(goimports.clone()))),
                "gci" => {
                    let gci = Gci::new(gci.clone());
                    gci.check_sections()?;
                    formatters.push(Box::new(gci));
                }
                "golines" => formatters.push(Box::new(Golines::new(golines.clone()))),
                "swaggo" => {
                    let with_goimports = enable.iter().any(|n| n == "goimports");
                    let imports = with_goimports.then(|| goimports.clone()).unwrap_or_default();
                    formatters.push(Box::new(Swaggo::new(imports)));
                }
                _ => {}
            }
        }

        if formatters.is_empty() {
            // golangci: empty enable → `go/format.Source`, which is plain
            // gofmt. Explicitly `plain()`, not `default()`: the config default
            // for the gofmt *formatter* is `simplify: true`, and upstream never
            // routes this branch through the formatter at all.
            formatters.push(Box::new(Gofmt::new(GofmtOptions::plain())));
        }

        Ok(Self { formatters })
    }

    #[cfg(test)]
    pub(crate) fn of(formatters: Vec<Box<dyn Formatter>>) -> Self {
        Self { formatters }
    }

    pub fn format(&self, filename: &str, src: &[u8]) -> Result<Vec<u8>, FormatError> {
        Ok(self.format_now(filename, src, false).print_warnings().out)
    }

    /// [`format`](Self::format) for a result that replaces the file. Leaves out
    /// a formatter that [`refuses`](Formatter::refuses) its answer, and returns
    /// the names of those.
    pub fn format_to_write(
        &self,
        filename: &str,
        src: &[u8],
    ) -> Result<(Vec<u8>, Vec<String>), FormatError> {
        let done = self.format_now(filename, src, true).print_warnings();
        Ok((done.out, done.refused))
    }

    /// Both of the above, with the warnings left to the caller.
    pub(crate) fn format_now(&self, filename: &str, src: &[u8], to_write: bool) -> Formatted {
        self.chain(filename, src, to_write, false).expect("nothing is put off")
    }

    /// [`format_now`](Self::format_now), or `None` where that takes an external
    /// tool ([`Formatter::format_or_defer`]).
    pub(crate) fn format_or_defer(
        &self,
        filename: &str,
        src: &[u8],
        to_write: bool,
    ) -> Option<Formatted> {
        self.chain(filename, src, to_write, true)
    }

    fn chain(&self, filename: &str, src: &[u8], to_write: bool, defer: bool) -> Option<Formatted> {
        let mut done = Formatted {
            out: src.to_vec(),
            refused: Vec::new(),
            warnings: Vec::new(),
            basis: Basis::Source,
        };
        // golangci's `MetaFormatter.Format` runs `format.Source` — plain gofmt
        // — when no formatter is configured, and only falls back to the input
        // on error. `cli.rs::validate_formatters` already documents that
        // ("MetaFormatter falls back to gofmt"); the branch itself was missing,
        // so a file fixed by `--fix` kept whatever indentation the replacement
        // text happened to carry.
        if self.formatters.is_empty() {
            let gofmt = crate::Gofmt::new(crate::GofmtOptions::plain());
            match gofmt.format(filename, src) {
                Ok(data) => done.out = data,
                Err(e) => {
                    done.warnings.push(format!("guff fmt: (fmt) formatting {filename}: {e}"));
                }
            }
            return Some(done);
        }
        // Whether `done.out` is known to be what gofmt prints for it. gofmt is
        // the first of the chain, and most files are as it prints them; gci and
        // goimports then need not print them again (PERF_TASKS_V9 §V9-153).
        let mut gofmted = false;
        let chain = CHAIN.iter().filter_map(|name| self.formatters.iter().find(|f| f.name() == *name));
        for formatter in chain {
            let data = &done.out;
            let answer = if gofmted {
                formatter.format_gofmted_or_defer(filename, data)
            } else {
                formatter.format_or_defer(filename, data)
            };
            let answer = match answer {
                Ok(None) if defer => return None,
                Ok(None) => formatter.format(filename, data).map(|next| (next, Basis::Module)),
                Ok(Some(answer)) => Ok(answer),
                Err(e) => Err(e),
            };
            match answer {
                Ok((next, basis)) => {
                    done.basis = done.basis.max(basis);
                    if to_write {
                        if let Some(why) = formatter.refuses(filename, data, &next) {
                            done.warnings.push(format!(
                                "guff fmt: ({}) formatting {filename}: {why}",
                                formatter.name()
                            ));
                            done.refused.push(formatter.name().to_string());
                            continue;
                        }
                    }
                    if next != *data {
                        // go/printer is not idempotent: what gofmt has just
                        // changed it may change once more.
                        gofmted = false;
                        done.out = next;
                    } else if formatter.vouches_for_gofmt() {
                        gofmted = true;
                    }
                }
                Err(e) => {
                    // Match golangci: log warning and keep previous bytes.
                    // Callers that want hard failure can use individual formatters.
                    done.warnings
                        .push(format!("guff fmt: ({}) formatting {filename}: {e}", formatter.name()));
                    // An error does not say what it was found out from.
                    done.basis = Basis::Module;
                }
            }
        }
        Some(done)
    }

    pub fn formatter_names(&self) -> Vec<&str> {
        self.formatters.iter().map(|f| f.name()).collect()
    }

    /// Consume into the chained formatter list (check-mode multi-pass uses this
    /// so each formatter stays independently attributable).
    pub fn into_formatters(self) -> Vec<Box<dyn Formatter>> {
        self.formatters
    }

    /// Fast check-mode pre-filter. If this meta wraps exactly one formatter with
    /// a batch list mode, return the files it flags as unformatted (as the
    /// tool's own echoed paths) in a single invocation. `None` → the caller
    /// falls back to per-file checks.
    ///
    /// Only single-formatter metas qualify: `guff run` builds one meta per
    /// enabled formatter for check mode, so each formatter's diagnostics stay
    /// independently attributable. Chained multi-formatter metas (fix mode) do
    /// not use this path.
    pub fn batch_list_unformatted(
        &self,
        files: &[std::path::PathBuf],
    ) -> Option<Vec<std::path::PathBuf>> {
        if self.formatters.len() != 1 {
            return None;
        }
        let refs: Vec<&std::path::Path> = files.iter().map(|p| p.as_path()).collect();
        self.formatters[0].list_unformatted(&refs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> (
        GofmtOptions,
        GofumptOptions,
        GoimportsOptions,
        GciOptions,
        GolinesOptions,
    ) {
        (
            GofmtOptions::default(),
            GofumptOptions::default(),
            GoimportsOptions::default(),
            GciOptions::default(),
            GolinesOptions::default(),
        )
    }

    #[test]
    fn empty_enable_defaults_to_gofmt() {
        let (a, b, c, d, e) = opts();
        let m = MetaFormatter::new(&[], a, b, c, d, e).unwrap();
        assert_eq!(m.formatter_names(), vec!["gofmt"]);
    }

    #[test]
    fn rejects_unknown() {
        let (a, b, c, d, e) = opts();
        let err = match MetaFormatter::new(&["not-a-fmt".into()], a, b, c, d, e) {
            Ok(_) => panic!("expected error"),
            Err(e) => e,
        };
        assert!(matches!(err, FormatError::InvalidFormatter(_)));
    }

    #[test]
    fn enables_gofumpt() {
        let (a, b, c, d, e) = opts();
        let m = MetaFormatter::new(&["gofumpt".into()], a, b, c, d, e).unwrap();
        assert_eq!(m.formatter_names(), vec!["gofumpt"]);
    }

    #[test]
    fn enables_goimports() {
        let (a, b, c, d, e) = opts();
        let m = MetaFormatter::new(&["goimports".into()], a, b, c, d, e).unwrap();
        assert_eq!(m.formatter_names(), vec!["goimports"]);
    }

    #[test]
    fn enables_gci() {
        let (a, b, c, d, e) = opts();
        let m = MetaFormatter::new(&["gci".into()], a, b, c, d, e).unwrap();
        assert_eq!(m.formatter_names(), vec!["gci"]);
    }

    #[test]
    fn enables_golines() {
        let (a, b, c, d, e) = opts();
        let m = MetaFormatter::new(&["golines".into()], a, b, c, d, e).unwrap();
        assert_eq!(m.formatter_names(), vec!["golines"]);
    }

    #[test]
    fn enables_swaggo() {
        let (a, b, c, d, e) = opts();
        let m = MetaFormatter::new(&["swaggo".into()], a, b, c, d, e).unwrap();
        assert_eq!(m.formatter_names(), vec!["swaggo"]);
    }

    #[test]
    fn format_has_its_own_order() {
        // gci is told to put the standard library last, and gofumpt puts it
        // first. golangci-lint 2.16.0 `fmt` runs gci after gofumpt either way.
        let src = b"package p\n\nimport (\n\t\"fmt\"\n\n\t\"ex.com/q\"\n)\n\nvar _ = fmt.Sprint(q.Q)\n";
        let want = "package p\n\nimport (\n\t\"ex.com/q\"\n\n\t\"fmt\"\n)\n\nvar _ = fmt.Sprint(q.Q)\n";
        let gci = GciOptions {
            sections: vec!["default".into(), "standard".into()],
            custom_order: true,
            ..Default::default()
        };
        for enable in [["gci", "gofumpt"], ["gofumpt", "gci"]] {
            let (a, b, c, _, e) = opts();
            let m = MetaFormatter::new(&enable.map(String::from), a, b, c, gci.clone(), e).unwrap();
            assert_eq!(String::from_utf8(m.format("p.go", src).unwrap()).unwrap(), want, "{enable:?}");
        }
    }

    #[test]
    fn lists_in_enable_order() {
        let (a, b, c, d, e) = opts();
        let m = MetaFormatter::new(
            &[
                "gofmt".into(),
                "gofumpt".into(),
                "goimports".into(),
                "gci".into(),
                "golines".into(),
            ],
            a,
            b,
            c,
            d,
            e,
        )
        .unwrap();
        assert_eq!(
            m.formatter_names(),
            vec!["gofmt", "gofumpt", "goimports", "gci", "golines"]
        );
    }
}
