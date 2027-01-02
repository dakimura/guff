//! Load a package from a directory on disk.
//!
//! Port of `build.Context.ImportDir` and the directory scan in `Import`.

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::context::Context;
use crate::embed::parse_go_embeds;
use crate::go_source::{header_is_plain, parse_go_file_info, rest_after_plain_header};
use crate::package::{
    BuildError, Directive, EmbedPattern, MultiplePackageError, NoGoError, Package,
};

impl Context {
    /// Loads the Go package in the named directory.
    ///
    /// Equivalent to `build.Context.ImportDir`. Includes `*_test.go` files.
    pub fn import_dir(&self, dir: impl AsRef<Path>) -> Result<Package, BuildError> {
        self.import_dir_with(dir, true)
    }

    /// Like [`Context::import_dir`], but when `include_tests` is false skips
    /// every `*_test.go` without opening it.
    ///
    /// Native `go list` only needs test files for pattern roots (`cfg.tests &&
    /// is_root`); dependency packages pay ~25% of header opens on `_test.go`
    /// that are then thrown away. Skipping them is the main empty-cold lever
    /// left in `load_package_files`.
    pub fn import_dir_with(
        &self,
        dir: impl AsRef<Path>,
        include_tests: bool,
    ) -> Result<Package, BuildError> {
        let dir = abs_or_canonicalize(dir.as_ref())?;
        let mut pkg = Package {
            dir: dir.clone(),
            import_path: ".".to_string(),
            ..Package::default()
        };
        self.fill_roots(&mut pkg);
        self.load_package_files(&mut pkg, include_tests)?;
        Ok(pkg)
    }

    /// [`Context::import_dir_with`] for a caller that knows which module the
    /// directory belongs to: `import_path` stays `"."`, and `root` and
    /// `goroot` are left unset.
    ///
    /// Finding them resolves the links of GOROOT, GOPATH and the directory,
    /// and parses the module's go.mod, once per package.
    pub fn scan_dir(
        &self,
        dir: impl AsRef<Path>,
        include_tests: bool,
    ) -> Result<Package, BuildError> {
        let mut pkg = Package {
            dir: abs_or_canonicalize(dir.as_ref())?,
            import_path: ".".to_string(),
            ..Package::default()
        };
        self.load_package_files(&mut pkg, include_tests)?;
        Ok(pkg)
    }

    /// Classifies `.go` files in `pkg.dir` into [`Package`] file lists.
    pub(crate) fn load_package_files(
        &self,
        pkg: &mut Package,
        include_tests: bool,
    ) -> Result<(), BuildError> {
        let mut all_tags = HashSet::new();
        let mut first_file: Option<String> = None;
        let mut first_pkg = String::new();
        let mut imports = Vec::new();
        let mut test_imports = Vec::new();
        let mut xtest_imports = Vec::new();
        let mut seen_imp = HashSet::new();
        let mut seen_test_imp = HashSet::new();
        let mut seen_xtest_imp = HashSet::new();
        let mut embeds: Vec<EmbedPattern> = Vec::new();
        let mut test_embeds: Vec<EmbedPattern> = Vec::new();
        let mut xtest_embeds: Vec<EmbedPattern> = Vec::new();
        let mut directives: Vec<Directive> = Vec::new();
        let mut test_directives: Vec<Directive> = Vec::new();
        let mut xtest_directives: Vec<Directive> = Vec::new();

        let entries = fs::read_dir(&pkg.dir)?;
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                // A directory can be called `x.go`, and so can a link to one.
                let is_dir = name.ends_with(".go")
                    && e.file_type().is_ok_and(|t| t.is_dir() || (t.is_symlink() && e.path().is_dir()));
                (!is_dir).then_some(name)
            })
            .collect();
        names.sort();

        let mut foreign: Vec<String> = Vec::new();
        for name in names {
            if !name.ends_with(".go") {
                if foreign_language(&name).is_some() {
                    foreign.push(name);
                }
                continue;
            }
            // Go's matchFile rejects these without reading; keep them out of
            // ignored_go_files too.
            if name.starts_with('_') || name.starts_with('.') {
                continue;
            }
            if !include_tests && name.ends_with("_test.go") {
                continue;
            }
            // Filename `_$GOOS` / `_$GOARCH` gates need no open (C-3c hot path).
            if !self.use_all_files && !self.good_os_arch_file(&name, &mut None) {
                pkg.ignored_go_files.push(name);
                continue;
            }

            let path = pkg.dir.join(&name);
            // Build tags + package + imports live in the file header. Full-file
            // reads dominate listing of GOMODCACHE (C-3c). 64 KiB covers large
            // leading block comments (e.g. math/big/natdiv.go places `package`
            // past 24 KiB) while still avoiding a full read of huge std files.
            let mut content = match read_go_header(&path) {
                Ok(c) => c,
                Err(e) => {
                    pkg.invalid_go_files.push(name);
                    return Err(BuildError::Io(e));
                }
            };

            // A header can be longer still: the preamble of `import "C"` in
            // libvirt's generated files, the comment of cmd/go's alldocs.go.
            // `import` may be cut in two, so a few bytes must be left over.
            if content.len() as u64 == GO_HEADER_BYTES
                && rest_after_plain_header(&content).is_none_or(|rest| rest.len() < "import ".len())
            {
                content = fs::read(&path)?;
            }

            let matched = match self.match_file(&name, &content) {
                Ok(m) => m,
                Err(e) => {
                    pkg.invalid_go_files.push(name);
                    return Err(e.into());
                }
            };

            let plain = header_is_plain(&content);
            if !matched {
                // `cmd/go`'s module index reads the header before it looks at
                // the constraint: an error there is the package's all the same.
                if !plain {
                    pkg.invalid_go_files.push(name.clone());
                }
                pkg.ignored_go_files.push(name);
                continue;
            }

            let mut info = match parse_go_file_info(&content) {
                Ok(i) => i,
                Err(_) => {
                    pkg.invalid_go_files.push(name.clone());
                    continue;
                }
            };

            let is_test = name.ends_with("_test.go");
            // `badGoFile`: the file stays in its list, and the package has an
            // error. The second is `use of cgo in test … not supported`.
            if !plain || (is_test && info.imports_c) {
                pkg.invalid_go_files.push(name.clone());
            }

            if info.package_name == "documentation" {
                pkg.ignored_go_files.push(name);
                continue;
            }

            let mut pkg_name = info.package_name.clone();
            let is_xtest = is_test && pkg_name.ends_with("_test") && pkg.name != pkg_name;
            if is_xtest {
                pkg_name.truncate(pkg_name.len() - "_test".len());
            }

            if pkg.name.is_empty() {
                pkg.name = pkg_name.clone();
                first_pkg = pkg_name;
                first_file = Some(name.clone());
            } else if pkg_name != pkg.name {
                return Err(BuildError::MultiplePackages(MultiplePackageError {
                    dir: pkg.dir.clone(),
                    packages: [first_pkg.clone(), pkg_name],
                    files: [
                        first_file.clone().unwrap_or_default(),
                        name.clone(),
                    ],
                }));
            }

            // `readGoInfo` only re-reads the file for `//go:embed` when the
            // file imports "embed" — that gate is why a directive in a package
            // without the import contributes no pattern and `go list` stays
            // silent about it (the compiler is what rejects that program).
            // A header read that stopped short of `GO_HEADER_BYTES` holds the
            // whole file, and so does one that had to go past it.
            let whole_file = content.len() as u64 != GO_HEADER_BYTES;
            let file_embeds = if info.imports.iter().any(|imp| imp == "embed") {
                if whole_file {
                    parse_go_embeds(&content)
                } else {
                    parse_go_embeds(&fs::read(&path).map_err(BuildError::Io)?)
                }
            } else {
                Vec::new()
            };
            // The type checker reads every file the listing keeps; hand it
            // these bytes instead of a second open (see `source_stash`). cgo
            // files that cgo-off drops below are never read.
            if whole_file && !(info.imports_c && !self.cgo_enabled) {
                crate::source_stash::put(path.clone(), content);
            }

            let file_directives = std::mem::take(&mut info.debug_directives);
            if info.imports_c {
                all_tags.insert("cgo".to_string());
                if self.cgo_enabled {
                    push_embeds(&mut embeds, &name, file_embeds);
                    push_directives(&mut directives, &name, file_directives);
                    pkg.cgo_files.push(name);
                    for imp in info.imports {
                        if seen_imp.insert(imp.clone()) {
                            imports.push(imp);
                        }
                    }
                } else {
                    // Imports *and* embeds from cgo files are dropped when cgo
                    // is off, matching the `IgnoredGoFiles` arm of `Import`.
                    pkg.ignored_go_files.push(name);
                }
            } else if is_xtest {
                push_embeds(&mut xtest_embeds, &name, file_embeds);
                push_directives(&mut xtest_directives, &name, file_directives);
                pkg.xtest_go_files.push(name);
                for imp in info.imports {
                    if seen_xtest_imp.insert(imp.clone()) {
                        xtest_imports.push(imp);
                    }
                }
            } else if is_test {
                push_embeds(&mut test_embeds, &name, file_embeds);
                push_directives(&mut test_directives, &name, file_directives);
                pkg.test_go_files.push(name);
                for imp in info.imports {
                    if seen_test_imp.insert(imp.clone()) {
                        test_imports.push(imp);
                    }
                }
            } else {
                push_embeds(&mut embeds, &name, file_embeds);
                push_directives(&mut directives, &name, file_directives);
                pkg.go_files.push(name);
                for imp in info.imports {
                    if seen_imp.insert(imp.clone()) {
                        imports.push(imp);
                    }
                }
            }
        }

        // `cleanDecls` sorts the pattern list; `resolveEmbed` then walks it in
        // that order, so the pattern blamed for a failure is the first *sorted*
        // one that fails, not the first written.
        for list in [&mut embeds, &mut test_embeds, &mut xtest_embeds] {
            list.sort_by(|a, b| a.pattern.cmp(&b.pattern));
        }
        pkg.embed_patterns = embeds;
        pkg.test_embed_patterns = test_embeds;
        pkg.xtest_embed_patterns = xtest_embeds;
        pkg.debug_directives = directives;
        pkg.test_debug_directives = test_directives;
        pkg.xtest_debug_directives = xtest_directives;

        pkg.imports = imports;
        pkg.test_imports = test_imports;
        pkg.xtest_imports = xtest_imports;
        pkg.all_tags = all_tags.into_iter().collect();
        pkg.all_tags.sort();

        if pkg.go_files.is_empty()
            && pkg.cgo_files.is_empty()
            && pkg.test_go_files.is_empty()
            && pkg.xtest_go_files.is_empty()
        {
            if !pkg.invalid_go_files.is_empty() {
                return Err(BuildError::InvalidGoFiles(
                    pkg.dir.clone(),
                    std::mem::take(&mut pkg.invalid_go_files),
                ));
            }
            return Err(BuildError::NoGo(NoGoError {
                dir: pkg.dir.clone(),
                ignored_go_files: std::mem::take(&mut pkg.ignored_go_files),
                name: std::mem::take(&mut pkg.name),
            }));
        }

        if !foreign.is_empty() && pkg.cgo_files.is_empty() {
            (pkg.uses_swig, pkg.misplaced_sources) = self.foreign_sources(&pkg.dir, &foreign)?;
        }
        Ok(())
    }

    /// [`Package::uses_swig`] and [`Package::misplaced_sources`]. `names` are the
    /// sources of a package without cgo files in the languages of
    /// [`foreign_language`], sorted.
    #[allow(clippy::type_complexity)]
    fn foreign_sources(
        &self,
        dir: &Path,
        names: &[String],
    ) -> Result<(bool, Option<(&'static str, Vec<String>)>), BuildError> {
        let mut built: Vec<(&'static str, &String)> = Vec::new();
        for name in names {
            let Some(language) = foreign_language(name) else { continue };
            if name.starts_with(['_', '.']) || !(self.use_all_files || self.good_os_arch_file(name, &mut None)) {
                continue;
            }
            let path = dir.join(name);
            if path.is_dir() {
                continue;
            }
            // One that cannot be read has no constraint either.
            let content = fs::read(&path).unwrap_or_default();
            if self.use_all_files || self.should_build_other(&content)? {
                built.push((language, name));
            }
        }
        // Without cgo `cmd/go` forgets about all of them but Fortran.
        if self.cgo_enabled && built.iter().any(|(language, _)| *language == SWIG) {
            return Ok((true, None));
        }
        let languages: &[&'static str] =
            if self.cgo_enabled { &["C", "C++", "Objective-C", "Fortran"] } else { &["Fortran"] };
        let misplaced = languages.iter().find_map(|wanted| {
            let files: Vec<String> =
                built.iter().filter(|(language, _)| language == wanted).map(|(_, name)| (*name).clone()).collect();
            (!files.is_empty()).then_some((*wanted, files))
        });
        Ok((false, misplaced))
    }
}

/// Whether [`Package::misplaced_sources`] or [`Package::uses_swig`] may depend on a file of this name.
pub fn is_foreign_source(name: &str) -> bool {
    foreign_language(name).is_some()
}

const SWIG: &str = "SWIG";

/// `fileListForExt`, for the files that `cmd/go` takes with cgo or SWIG alone.
fn foreign_language(name: &str) -> Option<&'static str> {
    Some(match name.rsplit_once('.')?.1 {
        "c" => "C",
        "cc" | "cpp" | "cxx" => "C++",
        "m" => "Objective-C",
        "f" | "F" | "for" | "f90" => "Fortran",
        "swig" | "swigcxx" => SWIG,
        _ => return None,
    })
}

/// Bytes to read from each `.go` file for build-tag / package / import scan.
///
/// Must clear large leading documentation comments — `math/big/natdiv.go` puts
/// `package` past 24 KiB. Shrinking this broke `GUFF_NATIVE_LIST=verify`.
const GO_HEADER_BYTES: u64 = 64 * 1024;

/// Records each pattern's *first* occurrence; a repeat in a later file (or a
/// later line) keeps the earlier position, which is what `EmbedPatternPos[p][0]`
/// is after `go/build` appends in file order.
fn push_embeds(out: &mut Vec<EmbedPattern>, file: &str, found: Vec<crate::embed::FileEmbed>) {
    for emb in found {
        if out.iter().any(|e| e.pattern == emb.pattern) {
            continue;
        }
        out.push(EmbedPattern {
            pattern: emb.pattern,
            file: file.to_string(),
            line: emb.line,
            column: emb.column,
        });
    }
}

fn push_directives(
    out: &mut Vec<Directive>,
    file: &str,
    found: Vec<crate::go_source::DebugDirective>,
) {
    out.extend(found.into_iter().map(|d| Directive {
        text: d.text,
        file: file.to_string(),
        line: d.line,
        column: d.column,
    }));
}

fn read_go_header(path: &Path) -> std::io::Result<Vec<u8>> {
    let f = fs::File::open(path)?;
    let mut buf = Vec::with_capacity(GO_HEADER_BYTES as usize);
    let mut take = f.take(GO_HEADER_BYTES);
    take.read_to_end(&mut buf)?;
    Ok(buf)
}

/// Prefer the path as-is when absolute; canonicalize only when needed.
fn abs_or_canonicalize(dir: &Path) -> Result<PathBuf, BuildError> {
    if dir.is_absolute() {
        // Avoid canonicalize() on the listing hot path — it is a syscall per
        // package and dominates GOMODCACHE walks on Darwin.
        return Ok(dir.to_path_buf());
    }
    dir.canonicalize().map_err(BuildError::Io)
}

/// Returns the absolute path of `dir`, using `ctxt.dir` as base when relative.
pub(crate) fn abs_dir(ctxt: &Context, dir: &Path) -> Result<PathBuf, BuildError> {
    if dir.is_absolute() {
        return Ok(dir.to_path_buf());
    }
    if !ctxt.dir.is_empty() {
        return Err(BuildError::Import(format!(
            "Dir is non-empty, so relative path is not allowed: {}",
            dir.display()
        )));
    }
    std::env::current_dir()
        .map_err(BuildError::Io)?
        .join(dir)
        .canonicalize()
        .map_err(BuildError::Io)
}
