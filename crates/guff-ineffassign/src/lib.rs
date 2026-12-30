//! guff-ineffassign — detect ineffectual assignments.

mod cfg;

use std::sync::OnceLock;

use guff_analysis::code::is_generated_at;
use guff_analysis::passes::facts::generated;
use guff_analysis::{AnalysisResult, Analyzer, RunError, RunFn, Pass};

/// `linters.settings.ineffassign`, which golangci-lint passes to the
/// analyzer as its `check-escaping-errors` flag (default false).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// Never let a variable declared `var err error` escape, so assignments to
    /// it are checked even after `&err` (gordonklaus/ineffassign v0.2.0).
    pub check_escaping_errors: bool,
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let check_escaping_errors = pass
        .settings::<Options>("ineffassign")
        .is_some_and(|o| o.check_escaping_errors);
    let mut pending = Vec::new();
    for file in pass.files() {
        if is_generated_at(pass, file.file_start.0 as u32) {
            continue;
        }
        pending.extend(cfg::analyze_file(file, check_escaping_errors));
    }

    for (pos, message) in pending {
        pass.reportf(pos, message);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "ineffassign",
        doc: "detects when assignments to existing variables are not used",
        url: "https://github.com/gordonklaus/ineffassign",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![generated::analyzer()],
        fact_types: vec![],
    })
}

pub fn analyzers() -> Vec<&'static Analyzer> {
    vec![analyzer()]
}
