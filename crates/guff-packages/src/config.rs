//! [`Config`] for package loading.
//!
//! Port of `packages.Config` from `packages.go`.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::load_mode::LoadMode;

/// Configuration for [`super::load`].
///
/// Equivalent to `packages.Config`.
#[derive(Debug, Clone)]
pub struct Config {
    /// Fields to populate on loaded packages.
    pub mode: LoadMode,
    /// Working directory for the build-system query tool.
    pub dir: PathBuf,
    /// Environment for subprocesses. `None` uses the current process environment.
    pub env: Option<Vec<String>>,
    /// Flags passed through to `go list`.
    pub build_flags: Vec<String>,
    /// Include test packages and test-augmented variants.
    pub tests: bool,
    /// Absolute file path → unsaved contents (editor overlays).
    pub overlay: HashMap<PathBuf, Vec<u8>>,
    /// Disable the on-disk `go list` metadata cache (R24.4).
    ///
    /// Also honored when `GUFF_CACHE=off` / `GOLANGCI_LINT_CACHE=off`.
    pub disable_cache: bool,
    /// Resolve dependency type information from **source** instead of compiler
    /// export data. When set, `go list` is invoked without `-export` (skipping
    /// the expensive dependency compilation) and dependencies are type-checked
    /// from their `CompiledGoFiles` via the built-in source importer. Feeds
    /// [`TypecheckEnv::from_source`](crate::TypecheckEnv). Default `true`
    /// (hybrid cold path); set `GUFF_DEP_SOURCE=0` to force the export-data path.
    pub dep_source: bool,
    /// Whether golangci-lint's own go/packages load for this run uses export
    /// data (`NeedExportFile`: some enabled linter is built with
    /// `WithLoadForGoAnalysis()`). go/packages' `invokeGo` then takes a failed
    /// `go list` for an empty success, which only shows where guff runs an
    /// extra `go list` to mirror upstream: the golang.org/issue/33157 rename
    /// of absolute-path arguments (`go list -m -json all` fails under
    /// `-mod=vendor`, and only a syntax-only load falls back to `go list -m`).
    /// Default `true`.
    pub upstream_export_data: bool,
    /// The caller reads nothing but the exported API of the packages that are
    /// not roots, apart from those of a module the user can edit. The load may
    /// then leave a cgo dependency with its own sources in `CompiledGoFiles`
    /// where cmd/cgo's output would type-check to the same API. Default
    /// `false`: [`super::load`] with `NEED_DEPS` checks every package in full.
    pub deps_api_only: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: LoadMode::default(),
            dir: guff_build::getwd().unwrap_or_default(),
            env: None,
            build_flags: Vec::new(),
            tests: false,
            overlay: HashMap::new(),
            disable_cache: false,
            dep_source: true,
            upstream_export_data: true,
            deps_api_only: false,
        }
    }
}

impl Config {
    /// Effective load mode after zero-value normalization and implied flags.
    pub fn effective_mode(&self) -> LoadMode {
        self.mode.normalize().implied()
    }

    /// Environment variables for subprocess invocation.
    pub fn resolved_env(&self) -> Vec<String> {
        match &self.env {
            Some(env) => env.clone(),
            None => std::env::vars().map(|(k, v)| format!("{k}={v}")).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load_mode::LoadMode;

    #[test]
    fn default_mode_is_load_files_after_normalize() {
        let cfg = Config::default();
        assert_eq!(cfg.mode.normalize(), LoadMode::LOAD_FILES);
    }

    #[test]
    fn effective_mode_adds_implied_flags() {
        let cfg = Config {
            mode: LoadMode::NEED_TYPES,
            ..Config::default()
        };
        assert!(cfg.effective_mode().contains(LoadMode::NEED_IMPORTS));
    }
}
