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

use crate::runner::FormatError;

pub mod gci;
pub mod gofmt;
pub mod gofumpt;
pub mod goimports;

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
    /// Real path hint (goimports `-srcdir`, gci localmodule).
    pub filename: String,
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
    pub goimports: Option<Vec<u8>>,
}

/// Parse `src` once (`PARSE_COMMENTS | SKIP_OBJECT_RESOLUTION`) and run every
/// participating native formatter on that AST (B-10; goimports joined in
/// PERF_TASKS_V9 §V9-94). Returns `None` when the file does not parse — every
/// participant then formats on its own, exactly as before.
///
/// Order matters. goimports and gci read the import layout through the AST's
/// positions against `src`, so both decide before anything import-sorts the
/// tree in place. Their "imports already right" answers are both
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

    let goimports_plan = goimports.and_then(|o| {
        timing::timed(Stage::Goimports, || goimports::analyze_shared(&fset, &file, src, o))
    });
    let gci_plan =
        gci.and_then(|o| timing::timed(Stage::Gci, || gci::plan_shared(src, &fset, &file, o).ok()));

    let wants_gofmt = matches!(goimports_plan, Some(goimports::ParsedOutcome::Gofmt))
        || matches!(gci_plan, Some(gci::SharedPlan::Gofmt));
    let gofmt = if wants_gofmt {
        timing::timed(Stage::Gci, || go_format::source_parsed(&fset, &mut file).ok())
    } else {
        None
    };

    let mut out = SharedOutputs::default();
    out.goimports = match goimports_plan {
        None | Some(goimports::ParsedOutcome::NeedsResolver) => None,
        Some(goimports::ParsedOutcome::Gofmt) => gofmt.clone(),
        Some(goimports::ParsedOutcome::Rewritten(dist)) => {
            timing::timed(Stage::Goimports, || go_format::source(&dist).ok())
        }
    };
    out.gci = match gci_plan {
        None => None,
        Some(gci::SharedPlan::Unchanged) => Some(src.to_vec()),
        Some(gci::SharedPlan::Gofmt) => gofmt,
        Some(gci::SharedPlan::Rewritten(dist)) => {
            timing::timed(Stage::Gci, || go_format::source(&dist).ok())
        }
    };
    out.gofumpt = gofumpt.and_then(|o| {
        timing::timed(Stage::Gofumpt, || gofumpt::format_parsed(&fset, &mut file, o).ok())
    });
    Some(out)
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
