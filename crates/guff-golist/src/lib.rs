//! Native Go package lister (PERF_TASKS_V2 §C-3c).
//!
//! Resolves packages from `go.mod` + the module cache + GOROOT without invoking
//! `go list`. Callers in `guff-packages` convert [`ListResponse`] into a
//! `DriverResponse` and fall back to `go list` on [`Bail`].

mod bail;
mod build_errors;
mod build_list;
pub mod embed;
mod escape;
mod funcbody;
mod godebug;
pub mod goenv;
mod gosum;
mod graph;
mod list;
mod modcache;
mod modcheck;
mod modmeta;
mod resolve;
mod vendor;
mod workspace;

pub use bail::{Bail, BailReason};
pub use build_errors::{build_errors, unreached, BuiltPackage};
pub use build_list::{workspace_modules, BuildListModule, WorkspaceModules};
pub use embed::{resolve_embed, EmbedError};
pub use escape::escape_path;
pub use funcbody::non_go_sources;
pub use list::{list_packages, short_path, ListConfig, ListModule, ListPackage, ListResponse};
pub use modcache::{default_gomodcache, module_dir, ModCache};
pub use modcheck::reads_go_mod;
pub use resolve::{version_cmp as compare_versions, Rejected, ResolvedModule};
pub use vendor::{load_vendor_index, parse_modules_txt, VendorIndex, VendorModule};
pub use workspace::{find_workspace_root, load_workspace, Workspace, WorkspaceModule};
