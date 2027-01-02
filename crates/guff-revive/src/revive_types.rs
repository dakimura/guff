//! revive's own type information, for the rules whose answer depends on it.
//!
//! revive does not use the type information golangci-lint loaded. The first
//! rule to call `lint.Package.TypeCheck` (`lint/package.go`) type-checks the
//! package's non-generated files itself:
//!
//! ```go
//! config := &types.Config{
//!     Error:    func(error) {},
//!     Importer: importer.Default(),
//! }
//! info := &types.Info{Types: …, Defs: …, Uses: …, Scopes: …}
//! typesPkg, err := check(config, n, p.fset, astFiles, info)
//! ```
//!
//! `importer.Default()` reads the standard library and nothing else, so every
//! other import fails, and go/types makes whatever comes from it invalid:
//! `sub.N`, `sub.Now().Unix()`, and — through the declaration — the `x` of
//! `x := sub.N`. `Info.TypeOf` is nil for such an expression, and the rules
//! that look for a particular type (`string-of-int`, `time-naming`, …) never
//! see one. guff's own type information is the real one, so with it those
//! rules reported what revive never does.
//!
//! [`rerun`] replays that check: a [`guff_types::Checker::reopen`] over the
//! package's arenas, checking clones of the linted files with only the
//! standard-library imports resolvable, and runs a rule again against a pass
//! that sees the result. Every rule in [`TYPED_RULES`] reports only for an
//! expression of a specific valid type, which revive's check can only take
//! away (an import it cannot resolve makes types invalid, never valid), so the
//! replay is needed only when guff's own types gave the rule something to
//! report — and only in a package whose check differs at all.
//!
//! Two differences from revive's check are not ported; both need a package
//! that reuses a name in an unusual way. revive's package path is the
//! package *name*, so in a module package declared `package time` a local
//! `Duration` is `time.Duration` to `time-naming` (revive reports, guff
//! does not). And go/types binds an unresolved import to a fake package
//! named after the last path element, which hides a package-level object of
//! that name, while guff-types leaves the import unbound (the object stays
//! visible, so guff keeps a report revive drops).

use std::collections::HashMap;
use std::sync::Arc;

use guff::ast::{Decl, File, Spec};
use guff::token::Token;
use guff_analysis::{FactStore, Pass, PassInput};
use guff_packages::{Package, TypecheckArtifacts};
use guff_types::arena::ObjectData;
use guff_types::{Checker, Config};

use crate::failure::Failure;
use crate::typecheck::{imports_beyond_std, linted_files};
use crate::util::revive_can_import;

/// Rules that call `TypeCheck` and report only for an expression of one
/// particular valid type. (`epoch-naming`, `time-equal` and
/// `inefficient-map-lookup` read the information too when another rule made
/// the call first.)
pub const TYPED_RULES: &[&str] = &[
    "context-keys-type",
    "epoch-naming",
    "inefficient-map-lookup",
    "string-of-int",
    "time-equal",
    "time-naming",
    "unhandled-error",
    "var-declaration",
];

/// Run each of `rules` again against revive's own type information, returning
/// `(rule, failures)` for each. `None` when that information is guff's own
/// (every linted file imports only the standard library and no generated file
/// is left out) or cannot be built.
pub fn rerun(
    pass: &Pass<'_>,
    rules: &[&'static str],
    apply: impl Fn(&str, &Pass<'_>) -> Vec<Failure>,
) -> Option<Vec<(&'static str, Vec<Failure>)>> {
    let (linted, any_skipped) = linted_files(pass)?;
    let files = pass.files();
    if !any_skipped && !linted.iter().any(|&i| imports_beyond_std(pass, &files[i])) {
        return None;
    }
    let shadow = revive_package(pass, &linted)?;
    let info: Arc<guff_types::Info> = Option::clone(&shadow.types_info)?;
    let mut diagnostics = Vec::new();
    let mut facts = FactStore::default();
    let replay = PassInput {
        analyzer: pass.analyzer,
        fset: pass.fset(),
        files,
        pkg: &shadow,
        pkg_arc: None,
        types_info: Some(&info),
        types_sizes: pass.types_sizes(),
        diagnostics: &mut diagnostics,
        result_of: HashMap::new(),
        facts: &mut facts,
        settings: pass.settings_arc(),
    }
    .build();
    Some(rules.iter().map(|&rule| (rule, apply(rule, &replay))).collect())
}

/// A copy of the package whose type information is revive's check of the
/// `linted` files.
fn revive_package(pass: &Pass<'_>, linted: &[usize]) -> Option<Package> {
    let pkg = pass.pkg();
    let artifacts = pkg.type_artifacts.as_ref()?;
    let predeclared = pkg.predeclared.as_ref()?;
    let info = pass.types_info()?;
    let files = pass.files();

    // The packages `importer.Default()` resolves: the standard-library
    // imports, already in the arenas from guff's own check.
    let mut import_cache = HashMap::default();
    for &idx in linted {
        for decl in &files[idx].decls {
            let Decl::GenDecl(g) = decl else { continue };
            if g.tok != Some(Token::IMPORT) {
                continue;
            }
            for spec in &g.specs {
                let Spec::ImportSpec(is) = spec else { continue };
                let path = is.path.value.trim_matches(|c| c == '"' || c == '`');
                if path == "C" || path == "unsafe" || !revive_can_import(pass, path) {
                    continue;
                }
                let obj = match &is.name {
                    Some(name) => info.defs.get(&name.id).copied().flatten(),
                    None => info.implicits.get(&is.id).copied(),
                };
                if let Some(ObjectData::PkgName(pn)) = obj.map(|o| artifacts.objects.get(o)) {
                    import_cache.insert(path.to_string(), pn.imported());
                }
            }
        }
    }

    // `types.Config` with no `Sizes` and no `GoVersion`: gc/amd64 sizes and
    // no language-version checks. The package path is the package *name*
    // (`check(config, n, …)`).
    let mut check = Checker::reopen(
        artifacts.types.clone(),
        artifacts.objects.clone(),
        artifacts.scopes.clone(),
        artifacts.packages.clone(),
        predeclared,
        import_cache,
        Config::default(),
    );
    check.packages.get_mut(check.pkg).set_path(pkg.name.clone());
    let clones: Vec<File> = linted.iter().map(|&i| files[i].clone()).collect();
    check.check_files(clones);

    let info = Arc::new(std::mem::take(&mut check.info));
    // Not `pkg.clone()`: that deep-copies the syntax trees, which the rules
    // never read from the package (they walk `Pass::files`).
    let mut shadow = Package {
        id: pkg.id.clone(),
        name: pkg.name.clone(),
        pkg_path: pkg.pkg_path.clone(),
        dir: pkg.dir.clone(),
        go_files: pkg.go_files.clone(),
        compiled_go_files: pkg.compiled_go_files.clone(),
        other_files: pkg.other_files.clone(),
        ignored_files: pkg.ignored_files.clone(),
        imports: pkg.imports.clone(),
        module: pkg.module.clone(),
        for_test: pkg.for_test.clone(),
        has_cgo: pkg.has_cgo,
        uses_swig: pkg.uses_swig,
        fset: pkg.fset.clone(),
        source_files: pkg.source_files.clone(),
        types_sizes: pkg.types_sizes,
        ..Package::default()
    };
    shadow.types = Some(check.pkg);
    shadow.type_artifacts = Some(TypecheckArtifacts {
        type_pkg: check.pkg,
        types: check.types,
        objects: check.objects,
        scopes: check.scopes,
        packages: check.packages,
        info: Arc::clone(&info).into(),
    });
    shadow.types_info = Some(info).into();
    Some(shadow)
}
