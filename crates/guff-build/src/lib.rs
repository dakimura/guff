//! guff-build — a Rust port of Go's `go/build` package.
//!
//! Provides [`Context`], the supporting context for locating and classifying
//! Go package source files.
//!
//! Original Go source:
//!   Copyright 2011 The Go Authors. All rights reserved.
//!   Use of this source code is governed by a BSD-style license.

mod context;
pub mod embed;
pub mod func_bodies;
pub mod go_source;
mod import_dir;
mod import_path;
mod match_file;
mod module;
mod package;
mod wd;
pub mod source_stash;

pub use context::{default_context, default_tool_tags, goroot_release, host_platform, knows_goexperiments, release_tags_for_version, Context, DEFAULT};
pub use import_dir::is_foreign_source;
pub use import_path::is_local_import;
pub use match_file::MatchError;
pub use module::{
    find_module_root, godebug_directive, is_empty_block, module_import_dir, parse_mod_contents, parse_mod_file,
    IgnorePatterns, ModFile, Replace, Require,
};
pub use wd::{abs_path, clean_path, getwd, go_binary_name, join_clean};
pub use embed::{parse_go_embeds, FileEmbed};
pub use package::{
    BuildError, Directive, EmbedPattern, ImportMode, MultiplePackageError, NoGoError, Package,
};
