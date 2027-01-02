//! guff-import — ports of import / go.mod go/analysis linters.
//!
//! Registered as individual golangci-lint linter names:
//! - [`depguard`]
//! - [`gomoddirectives`]
//! - [`gomodguard`] (deprecated in golangci-lint v2) and [`gomodguard_v2`]
//! - [`importas`]
//!
//! `linters.settings` are wired (depguard rules / list-mode / files / allow /
//! deny; gomoddirectives option flags; gomodguard / gomodguard_v2;
//! importas alias / no-unaliased / no-extra-aliases).
//! DEFERRED: depguard path placeholders; importas use-site SuggestedFix renames.

mod depguard;
mod gomod;
mod gomoddirectives;
mod gomodguard;
mod importas;
mod module_path;
mod options;
mod semver;

pub use depguard::analyzer as depguard;
pub use depguard::compile_error as depguard_compile_error;
pub use gomod::find_gomod;
pub use gomoddirectives::analyzer as gomoddirectives;
pub use gomodguard::analyzer as gomodguard;
pub use gomodguard::analyzer_v2 as gomodguard_v2;
pub use gomodguard::analyzer_block_logrus;
pub use gomodguard::analyzer_local_replace;
pub use gomodguard::{
    invalid_constraint as gomodguard_v2_invalid_constraint, setup_error_v1 as gomodguard_setup_error,
    setup_error_v2 as gomodguard_v2_setup_error,
};
pub use importas::analyzer as importas;
pub use options::{
    BlockedModule, BlockedRule, BlockedVersion, DenyEntry, DepguardOptions, DepguardRule,
    GomoddirectivesOptions, GomodguardOptions, GomodguardV2Options, ImportasAlias, ImportasOptions,
    ListMode, ModuleRule,
};

use guff_analysis::Analyzer;

/// All analyzers in this crate (one per golangci linter name).
pub fn analyzers() -> Vec<&'static Analyzer> {
    vec![depguard(), gomoddirectives(), gomodguard(), gomodguard_v2(), importas()]
}
