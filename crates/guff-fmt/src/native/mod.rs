//! Native (in-process) Go formatters — Task 1 of `docs/PERF_TASKS.md`.
//!
//! Subprocess formatters remain available via `GUFF_NATIVE_FMT=0`. Flip each
//! formatter's default only after [`regress/fmt_diff.py`] is byte-identical
//! on prometheus (and ideally GOROOT).
//!
//! Sub-tasks:
//! - **1b** [`gofmt`] — `go/printer` + format ✅ (default ON)
//! - **1c** [`gofumpt`] — gofmt + gofumpt rules ✅ (default ON; prometheus `--extra`)
//! - **1d** [`goimports`] — delete unused + sibling/stdlib add + group/sort ✅ (default ON; module-cache → subprocess)
//! - **1e** [`gci`] — import section sorting ✅ (default ON)

use crate::context::Basis;
use crate::runner::FormatError;

pub mod gci;
pub mod gofmt;
pub mod gofumpt;
pub mod goimports;
pub(crate) mod golines;
pub(crate) mod swaggo;

/// Which native formatter the CLI / harness is targeting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeKind {
    Gofmt,
    Gofumpt,
    Goimports,
    Gci,
}

impl NativeKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "gofmt" => Some(Self::Gofmt),
            "gofumpt" => Some(Self::Gofumpt),
            "goimports" => Some(Self::Goimports),
            "gci" => Some(Self::Gci),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gofmt => "gofmt",
            Self::Gofumpt => "gofumpt",
            Self::Goimports => "goimports",
            Self::Gci => "gci",
        }
    }
}

/// Process-exit code used by `guff-fmt-native` when a formatter is not
/// implemented yet. The diff harness treats this as "skip / not ready",
/// distinct from a byte mismatch (exit 1) or I/O failure.
pub const EXIT_NOT_IMPLEMENTED: i32 = 2;

/// Error returned while a native formatter is still a stub.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)] // kept for harness exit-2 path if a formatter is stubbed again
pub struct NotImplemented {
    pub kind: NativeKind,
}

impl std::fmt::Display for NotImplemented {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "native {} is not implemented yet (PERF_TASKS Task 1)",
            self.kind.as_str()
        )
    }
}

impl std::error::Error for NotImplemented {}

/// Options shared by the native CLI / harness invocation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeOptions {
    /// `gofmt -s` / simplify.
    pub simplify: bool,
    /// `gofumpt -extra` (all extra rules).
    pub extra_rules: bool,
    /// `gofumpt -extra=group_params,clothe_returns,balance_calls`.
    pub group_params: bool,
    pub clothe_returns: bool,
    pub balance_calls: bool,
    /// `gofumpt -lang` (e.g. `go1.22`).
    pub lang: Option<String>,
    /// `gofumpt -modpath`.
    pub module_path: Option<String>,
    /// golangci-lint pin parity. No gofumpt rule reads it since the 2.14.0
    /// pin (gofumpt v0.12.0); see `GofumptOptions::match_golangci`.
    pub match_golangci: bool,
    /// `goimports -local` (comma-joined prefixes).
    pub local_prefixes: Vec<String>,
    /// `gci -s` section list.
    pub gci_sections: Vec<String>,
    /// `gci --custom-order`.
    pub gci_custom_order: bool,
    /// `gci --no-lex-order`.
    pub gci_no_lex_order: bool,
    /// The module of gci's `localmodule` section. `None`: that of the working
    /// directory.
    pub gci_local_module: Option<String>,
    /// Real path hint (goimports `-srcdir`).
    pub filename: String,
    /// The source is known to be what gofmt prints for it, so gci and goimports
    /// need not print it to find that out ([`Formatter::format_gofmted_or_defer`]).
    ///
    /// [`Formatter::format_gofmted_or_defer`]: crate::Formatter::format_gofmted_or_defer
    pub gofmted: bool,
}

/// Role in B-10's shared skip-object parse (native gci, gofumpt, goimports).
#[derive(Debug, Clone)]
pub enum SharedSkipObject {
    Gci(NativeOptions),
    Gofumpt(NativeOptions),
    Goimports(NativeOptions),
}

/// Outputs of [`format_shared`], one per participant. `None` — for a
/// participant that was asked — means "format this one on its own": the
/// shared path hit an error, a parser bailout, or (goimports) a file it defers
/// to the system binary, and the standalone formatter reproduces whatever it
/// would have done there.
#[derive(Default)]
pub struct SharedOutputs {
    pub gci: Option<Vec<u8>>,
    pub gofumpt: Option<Vec<u8>>,
    pub goimports: Option<(Vec<u8>, Basis)>,
}

/// Parse `src` once (`PARSE_COMMENTS | SKIP_OBJECT_RESOLUTION`) and run every
/// participating native formatter on that AST (B-10; goimports joined in
/// PERF_TASKS_V9 §V9-94). Returns `None` when the file does not parse — every
/// participant then formats on its own, exactly as before.
///
/// Order matters. goimports and gci read the import layout through the AST's
/// positions against `src`, so both decide before anything import-sorts the
/// tree in place. Their "imports already right" answers both start from
/// `gofmt(src)`, printed once from the shared tree. gofumpt rewrites the tree
/// and goes last.
pub fn format_shared(
    src: &[u8],
    filename: &str,
    gci: Option<&NativeOptions>,
    gofumpt: Option<&NativeOptions>,
    goimports: Option<&NativeOptions>,
) -> Option<SharedOutputs> {
    use crate::timing::{self, Stage};
    use guff::format as go_format;
    use std::sync::Arc;

    let fset = Arc::new(guff::FileSet::new());
    // gofumpt inserts a dummy base file; keep the real name for positions.
    let _ = fset.add_file("gofumpt_base.go", 1, 10);
    let name = if filename.is_empty() { "gci.go" } else { filename };
    let mut file = timing::timed(Stage::SharedParse, || {
        guff::parser_interface::parse_file(&fset, name, Some(src), gci::SHARED_PARSER_MODE)
    })
    .ok()?;

    let (goimports_plan, basis) = goimports
        .and_then(|o| {
            timing::timed(Stage::Goimports, || goimports::analyze_shared(&fset, &file, src, o))
        })
        .map_or((None, Basis::Source), |(plan, basis)| (Some(plan), basis));
    let gci_plan =
        gci.and_then(|o| timing::timed(Stage::Gci, || gci::plan_shared(src, &fset, &file, o).ok()));

    let wants_gofmt = matches!(goimports_plan, Some(goimports::ParsedOutcome::Gofmt))
        || matches!(gci_plan, Some(gci::SharedPlan::Gofmt | gci::SharedPlan::GofmtTwice));
    let comments_at = |file: &guff::ast::File| -> Vec<guff::Pos> {
        file.comments.iter().flat_map(|g| g.list.iter().map(|c| c.slash)).collect()
    };
    let written_at = gofumpt.map(|_| comments_at(&file));
    let gofmted = [gci, gofumpt, goimports].into_iter().flatten().any(|o| o.gofmted);
    let gofmt = if wants_gofmt && gofmted {
        Some(src.to_vec())
    } else if wants_gofmt {
        timing::timed(Stage::Gci, || go_format::source_parsed(&fset, &mut file).ok())
    } else {
        None
    };

    // Printing sorted the imports of the shared tree, and moved the positions
    // of their comments with them. gofumpt's rules look at both and upstream
    // gives it an unsorted tree, so it only shares one the sort left alone: a
    // file that gofmt prints back as it was, with no comment moved. The sort
    // puts the comment of an import right behind its path, even if that takes
    // it back over the one blank that gofmt writes there; `//x`, which gofumpt
    // makes `// x`, then ends a line earlier than it does upstream.
    let gofumpt_can_share = gofmt.as_deref().is_none_or(|out| out == src)
        && written_at.is_none_or(|at| at == comments_at(&file));

    // goimports and gci both format once more than gofmt does.
    let wants_twice = matches!(goimports_plan, Some(goimports::ParsedOutcome::Gofmt))
        || matches!(gci_plan, Some(gci::SharedPlan::GofmtTwice));
    let twice = gofmt.clone().filter(|_| wants_twice).and_then(|first| {
        timing::timed(Stage::Gci, || gofmt_again(src, first).ok())
    });

    let mut out = SharedOutputs::default();
    out.goimports = match goimports_plan {
        None | Some(goimports::ParsedOutcome::NeedsResolver) => None,
        Some(goimports::ParsedOutcome::Gofmt) => twice.clone(),
        Some(goimports::ParsedOutcome::Rewrite(fixes)) => goimports.and_then(|o| {
            timing::timed(Stage::Goimports, || goimports::rewrite(src, &fixes, o))
        }),
    }
    .map(|out| (out, basis));
    out.gci = match gci_plan {
        None => None,
        Some(gci::SharedPlan::Gofmt) => gofmt,
        Some(gci::SharedPlan::GofmtTwice) => twice,
        Some(gci::SharedPlan::Rewritten(dist)) => {
            timing::timed(Stage::Gci, || gofmt_twice(&dist).ok())
        }
    };
    out.gofumpt = gofumpt.filter(|_| gofumpt_can_share).and_then(|o| {
        timing::timed(Stage::Gofumpt, || gofumpt::format_parsed(src, &fset, &mut file, o).ok())
    });
    Some(out)
}

/// `gofmt(gofmt(src))`, what gci answers for the source it has rewritten and
/// goimports for one it has nothing to do to but format.
///
/// Neither upstream stops at its own print. `x/tools/internal/imports`'
/// `formatFile` prints the tree and hands the text to `format.Source`; gci's
/// `LoadFormat` ends in `format.Source`, and golangci-lint's wrapper calls it
/// again. go/printer is not idempotent — a comment that stands inside an
/// expression is laid out differently once it has been moved — so the second
/// pass is visible in the answer.
pub(crate) fn gofmt_twice(src: &[u8]) -> Result<Vec<u8>, guff::format::FormatError> {
    gofmt_again(src, guff::format::source(src)?)
}

/// The second pass of [`gofmt_twice`], given `first == gofmt(src)`. When that
/// is `src` itself, as for every file that is already formatted, the second
/// pass has the same input as the first and need not run.
pub(crate) fn gofmt_again(
    src: &[u8],
    first: Vec<u8>,
) -> Result<Vec<u8>, guff::format::FormatError> {
    if first == src {
        return Ok(first);
    }
    guff::format::source(&first)
}

/// Format `src` with the requested native formatter.
///
/// Returns [`Err`] with a [`FormatError::Message`] wrapping
/// [`NotImplemented`] until the corresponding Task 1 sub-task lands.
pub fn format(kind: NativeKind, src: &[u8], opts: &NativeOptions) -> Result<Vec<u8>, FormatError> {
    match kind {
        NativeKind::Gofmt => gofmt::format(src, opts),
        NativeKind::Gofumpt => gofumpt::format(src, opts),
        NativeKind::Goimports => goimports::format(src, opts),
        NativeKind::Gci => gci::format(src, opts),
    }
}

#[allow(dead_code)]
pub(crate) fn not_implemented(kind: NativeKind, filename: &str) -> Result<Vec<u8>, FormatError> {
    Err(FormatError::Message {
        formatter: format!("native-{}", kind.as_str()),
        path: if filename.is_empty() {
            "<standard input>".into()
        } else {
            filename.to_string()
        },
        message: NotImplemented { kind }.to_string(),
    })
}

/// True when `err` is the stub [`NotImplemented`] sentinel (vs a real
/// format/parse failure). Used by the CLI to choose exit code 2.
pub fn is_not_implemented(err: &FormatError) -> bool {
    match err {
        FormatError::Message { message, .. } => message.contains("not implemented yet"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `run` formats with several formatters from one parse, and `fmt` with one
    /// after the other. Whatever [`format_shared`] answers must be the answer of
    /// the formatter alone. The inputs are those of the `fmt` tier, which pins
    /// the latter to upstream.
    #[test]
    fn shared_answers_match_each_formatter_alone() {
        let cases = concat!(env!("CARGO_MANIFEST_DIR"), "/../../compat/fmt/cases");
        let opts = NativeOptions {
            filename: "p.go".into(),
            lang: Some("go1.27".into()),
            ..Default::default()
        };
        let extra = NativeOptions { extra_rules: true, ..opts.clone() };
        let (mut gci, mut gofumpt, mut goimports) = (0, 0, 0);
        for case in std::fs::read_dir(cases).unwrap() {
            let path = case.unwrap().path().join("input.go");
            let Ok(input) = std::fs::read(&path) else { continue };
            // Formatted sources take other branches than unformatted ones.
            let mut sources = vec![input.clone()];
            sources.extend(guff::format::source(&input));
            sources.extend(gofumpt::format(&input, &opts));
            for src in &sources {
                for fumpt_opts in [&opts, &extra] {
                    let shared =
                        format_shared(src, "p.go", Some(&opts), Some(fumpt_opts), Some(&opts));
                    let Some(shared) = shared else { continue };
                    let check = |out: Vec<u8>, alone: Vec<u8>, n: &mut usize| {
                        *n += 1;
                        assert_eq!(
                            String::from_utf8_lossy(&out),
                            String::from_utf8_lossy(&alone),
                            "{}",
                            path.display()
                        );
                    };
                    if let Some(out) = shared.gci {
                        check(out, gci::format(src, &opts).unwrap(), &mut gci);
                    }
                    if let Some(out) = shared.gofumpt {
                        check(out, gofumpt::format(src, fumpt_opts).unwrap(), &mut gofumpt);
                    }
                    if let Some((out, _)) = shared.goimports {
                        check(out, goimports::format(src, &opts).unwrap(), &mut goimports);
                    }
                }
            }
        }
        // Each of them must have been compared, not deferred every time.
        assert!(gci > 100 && gofumpt > 100 && goimports > 100, "{gci} {gofumpt} {goimports}");
    }

    /// gci and goimports leave their gofmt out for a source that gofmt leaves
    /// alone. That may not change an answer, and an unchanged answer of
    /// `gofmt -s` has to mean an unchanged one of gofmt.
    #[test]
    fn gofmted_answers_match_the_full_ones() {
        let cases = concat!(env!("CARGO_MANIFEST_DIR"), "/../../compat/fmt/cases");
        let opts = NativeOptions {
            filename: "p.go".into(),
            gci_sections: vec!["standard".into(), "default".into(), "prefix(example.com)".into()],
            local_prefixes: vec!["example.com".into()],
            ..Default::default()
        };
        let gofmted = NativeOptions { gofmted: true, ..opts.clone() };
        let (mut kept, mut changed) = ([0, 0], [0, 0]);
        for case in std::fs::read_dir(cases).unwrap() {
            let path = case.unwrap().path().join("input.go");
            let Ok(input) = std::fs::read(&path) else { continue };
            for src in [guff::format::source(&input), guff::format::source_simplified(&input)] {
                let Ok(src) = src else { continue };
                if guff::format::source_simplified(&src).unwrap() != src {
                    continue;
                }
                let name = path.display();
                assert_eq!(guff::format::source(&src).unwrap(), src, "{name}");
                let shared = format_shared(&src, "p.go", Some(&gofmted), None, Some(&gofmted));
                let shared = shared.unwrap_or_default();
                let goimports = |o| goimports::format_outcome(&src, o).unwrap();
                for (k, full, quick, shared) in [
                    (0, gci::format(&src, &opts).ok(), gci::format(&src, &gofmted).ok(), shared.gci),
                    (
                        1,
                        outcome_bytes(goimports(&opts)),
                        outcome_bytes(goimports(&gofmted)),
                        shared.goimports.map(|(out, _)| out),
                    ),
                ] {
                    assert_eq!(quick, full, "{name}");
                    assert!(shared.is_none() || shared == full, "{name}");
                    if full.as_ref() == Some(&src) {
                        kept[k] += 1;
                    } else if full.is_some() {
                        changed[k] += 1;
                    }
                }
            }
        }
        assert!(kept.iter().all(|n| *n > 50) && changed.iter().all(|n| *n > 5), "{kept:?} {changed:?}");
    }

    fn outcome_bytes(outcome: goimports::FormatOutcome) -> Option<Vec<u8>> {
        match outcome {
            goimports::FormatOutcome::Formatted(out, _) => Some(out),
            goimports::FormatOutcome::NeedsResolver => None,
        }
    }
}
