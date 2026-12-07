//! Windows application manifest for the `guff` binary.
//!
//! Two settings matter for a linter that walks module caches and prints
//! diagnostics:
//!
//! - `longPathAware`: Go module cache paths routinely exceed the legacy
//!   260-character `MAX_PATH`; without the manifest opt-in, file reads
//!   under deep cache paths fail on Windows even though `go` itself (which
//!   prefixes `\\?\` internally) reads them fine.
//! - UTF-8 active code page: diagnostics carry source excerpts and
//!   non-ASCII messages; the UTF-8 code page keeps them intact on
//!   consoles and in redirected output.
//!
//! No-op on non-Windows targets.

use embed_manifest::manifest::{ActiveCodePage, Setting};
use embed_manifest::{embed_manifest, new_manifest};

fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_manifest(
            new_manifest("guff")
                .long_path_aware(Setting::Enabled)
                .active_code_page(ActiveCodePage::Utf8),
        )
        .expect("unable to embed Windows manifest");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
