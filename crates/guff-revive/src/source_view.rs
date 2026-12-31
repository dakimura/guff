//! The files revive reads, where they are not the files guff type-checked.
//!
//! golangci-lint does not hand revive the parsed files of the pass. It hands it
//! their *names* and lets revive read and parse them again
//! (`pkg/golinters/revive/revive.go`):
//!
//! ```go
//! files := internal.GetGoFileNames(pass)
//! revive, err := lint.New(os.ReadFile, settings.MaxOpenFiles)
//! packages := [][]string{files}
//! ```
//!
//! and `GetGoFileNames` names each file by the position of its package
//! clause, `//line`-adjusted (`pkg/goanalysis/position.go`):
//!
//! ```go
//! position := GetFilePositionFor(fset, f.Pos(), true)
//! if filepath.Ext(position.Filename) == ".go" { return position }
//! return GetFilePositionFor(fset, f.Pos(), false)  // the physical file
//! ```
//!
//! For almost every file that is the file itself. In a cgo package it is not:
//! the pass holds `cmd/cgo`'s output (`x.cgo1.go` in the build cache, whose
//! `//line /dir/x.go:1:1` maps the package clause back), so revive lints the
//! *original* `x.go` — with its `import "C"`, its preamble comment, its
//! `C.f(…)` calls and its own line lengths — while guff's rules walked the
//! rewritten file. Every rule could differ, and did: `line-length-limit` and
//! `comment-spacings` on the generated `_cgo…` lines, `filename-format` and
//! `package-directory-mismatch` on the cache file's hash name, findings on the
//! wrong line wherever the coarse `//line` mapping of the output drifts.
//!
//! [`build`] makes the view revive has: each such file parsed again from the
//! file its package clause names, into the pass's own [`FileSet`] (so the
//! positions the rules report are ordinary positions of the run), with the
//! package's `compiled_go_files` and source bytes swapped to match — the rules
//! index those in step with `Pass::files`. The type information is a check of
//! the view against the imports guff resolved for the package; `"C"` is not
//! one of them, so whatever comes from it is invalid, as it is in revive's own
//! check (`importer.Default()` cannot import `"C"` either).
//!
//! A file whose package-clause name cannot be read or parsed stays as it is;
//! upstream revive fails the package there (`lint.New`'s `ReadFile` error),
//! which only a `//line other.go` ahead of the package clause pointing nowhere
//! would reach.

use std::collections::HashMap;
use std::sync::Arc;

use guff::ast::File;
use guff::parser::Mode;
use guff::position::FileSet;
use guff_analysis::Pass;
use guff_packages::{Package, TypecheckArtifacts};
use guff_types::arena::ObjectData;
use guff_types::{Checker, Config};

/// The package as revive reads it.
pub struct SourceView {
    pub files: Vec<File>,
    pub pkg: Package,
    pub info: Option<Arc<guff_types::Info>>,
    /// `(start, end)` of each file read from another name. golangci-lint
    /// attaches a `ReplacementLine` fix only when the failure's file is the
    /// pass file at that offset (`failure.Filename() == f.Name()`, "Skip cgo
    /// files because the positions are wrong"), and the pass never holds
    /// these, so their findings carry no fix.
    pub replaced: Vec<(u32, u32)>,
}

/// `None` when every file of the pass is the file revive reads (always, outside
/// cgo packages and `//line` ahead of a package clause).
pub fn build(pass: &Pass<'_>) -> Option<SourceView> {
    let fset = pass.fset();
    let pkg = pass.pkg();
    let files = pass.files();
    let reads: Vec<Read> = files.iter().map(|file| revive_reads(fset, file)).collect();
    if reads.iter().all(|r| matches!(r, Read::Same)) {
        return None;
    }

    // `source_files` is either empty (not retained: the rules read the file
    // by its `compiled_go_files` name) or one entry per file.
    let keep_sources = pkg.source_files.len() == files.len();
    let mut view_files = Vec::with_capacity(files.len());
    let mut compiled_go_files = Vec::with_capacity(files.len());
    let mut source_files = Vec::new();
    let mut replaced = Vec::new();
    for (i, (file, read)) in files.iter().zip(reads).enumerate() {
        match read {
            Read::Skipped => continue,
            Read::Same => {
                view_files.push(file.clone());
                compiled_go_files.push(pkg.compiled_go_files.get(i).cloned().unwrap_or_default());
                if keep_sources {
                    source_files.push(Arc::clone(&pkg.source_files[i]));
                }
            }
            Read::Other { name, file, src } => {
                replaced.push((file.file_start.0 as u32, file.file_end.0 as u32));
                view_files.push(file);
                compiled_go_files.push(name.into());
                if keep_sources {
                    source_files.push(src);
                }
            }
        }
    }

    // Not `pkg.clone()`: that deep-copies the syntax trees, which the rules
    // never read from the package (they walk `Pass::files`).
    let mut view = Package {
        id: pkg.id.clone(),
        name: pkg.name.clone(),
        pkg_path: pkg.pkg_path.clone(),
        dir: pkg.dir.clone(),
        go_files: pkg.go_files.clone(),
        compiled_go_files,
        other_files: pkg.other_files.clone(),
        ignored_files: pkg.ignored_files.clone(),
        imports: pkg.imports.clone(),
        module: pkg.module.clone(),
        for_test: pkg.for_test.clone(),
        has_cgo: pkg.has_cgo,
        uses_swig: pkg.uses_swig,
        fset: pkg.fset.clone(),
        source_files,
        types_sizes: pkg.types_sizes,
        predeclared: pkg.predeclared.clone(),
        ill_typed: pkg.ill_typed,
        ..Package::default()
    };
    // The files come back from the check (`Checker::files`), so the syntax the
    // rules walk is the very syntax the information was recorded for.
    let (files, info) = match check(pass, view_files, &mut view) {
        Ok((files, info)) => (files, Some(info)),
        Err(files) => (files, None),
    };
    Some(SourceView {
        files,
        pkg: view,
        info,
        replaced,
    })
}

/// What revive gets for one file of the pass.
enum Read {
    /// The file itself.
    Same,
    /// Nothing: `GetGoFileNames` leaves out a file whose name does not end in
    /// `.go` — in a cgo package, the build-cache files (`_cgo_gotypes.go`,
    /// `_cgo_import.go`) that no `//line` maps anywhere.
    Skipped,
    /// The file its package clause names, read and parsed again.
    Other { name: String, file: File, src: Arc<[u8]> },
}

/// `GetGoFilePosition` of the package clause: the `//line`-adjusted name if it
/// ends in `.go`, else the physical one, and no file at all if that does not
/// end in `.go` either.
fn revive_reads(fset: &Arc<FileSet>, file: &File) -> Read {
    let Some(physical) = fset.file(file.pos()).map(|f| f.name().to_string()) else {
        return Read::Same;
    };
    let adjusted = fset.position(file.package).filename;
    let name = if adjusted.ends_with(".go") { adjusted } else { physical.clone() };
    if !name.ends_with(".go") {
        return Read::Skipped;
    }
    if name == physical {
        return Read::Same;
    }
    let Ok(src) = std::fs::read(&name) else {
        return Read::Same;
    };
    match guff::parser::parse_file(fset, &name, &src, Mode::NONE) {
        Ok(file) => Read::Other {
            name,
            file,
            src: Arc::from(src),
        },
        Err(_) => Read::Same,
    }
}

/// Type-check `files` with the imports guff's own check resolved, storing the
/// result in `view`. `Err` (the files untouched) when the package has no type
/// information to start from.
fn check(
    pass: &Pass<'_>,
    files: Vec<File>,
    view: &mut Package,
) -> Result<(Vec<File>, Arc<guff_types::Info>), Vec<File>> {
    let pkg = pass.pkg();
    let (Some(artifacts), Some(predeclared), Some(info)) = (
        pkg.type_artifacts.as_ref(),
        pkg.predeclared.as_ref(),
        pass.types_info(),
    ) else {
        return Err(files);
    };
    let mut import_cache = HashMap::default();
    for file in pass.files() {
        for spec in &file.imports {
            let path = spec.path.value.trim_matches(|c| c == '"' || c == '`');
            let obj = match &spec.name {
                Some(name) => info.defs.get(&name.id).copied().flatten(),
                None => info.implicits.get(&spec.id).copied(),
            };
            if let Some(ObjectData::PkgName(pn)) = obj.map(|o| artifacts.objects.get(o)) {
                import_cache.insert(path.to_string(), pn.imported());
            }
        }
    }
    let mut check = Checker::reopen(
        artifacts.types.clone(),
        artifacts.objects.clone(),
        artifacts.scopes.clone(),
        artifacts.packages.clone(),
        predeclared,
        import_cache,
        Config::default(),
    );
    check.packages.get_mut(check.pkg).set_path(pkg.pkg_path.clone());
    check.check_files(files);
    let files = std::mem::take(&mut check.files);
    let info = Arc::new(std::mem::take(&mut check.info));
    view.types = Some(check.pkg);
    view.type_artifacts = Some(TypecheckArtifacts {
        type_pkg: check.pkg,
        types: check.types,
        objects: check.objects,
        scopes: check.scopes,
        packages: check.packages,
        info: Arc::clone(&info).into(),
    });
    view.types_info = Some(Arc::clone(&info)).into();
    Ok((files, info))
}
