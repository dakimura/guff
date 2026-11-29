//! R9: sequential vs parallel action DAG must produce identical diagnostics.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use guff_packages::{typecheck_package, LoadMode, Package, TypecheckEnv};
use guff_runner::{run_on_packages, RunnerOptions};
use guff_types::default_sizes;

fn fixture_pkg(rel: &str, id: &str) -> Arc<Package> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/testdata/smoke")
        .join(rel);
    let mut pkg = Package {
        id: id.into(),
        pkg_path: id.into(),
        dir: dir.clone(),
        compiled_go_files: vec![dir.join("main.go")],
        ..Package::default()
    };
    let fset = guff::position::FileSet::new();
    // Let inference pick the driver's hasher rather than naming it here.
    let export_paths = Default::default();
    let dep_graph = Default::default();
    typecheck_package(
        &mut pkg,
        &fset,
        &export_paths,
        &dep_graph,
        default_sizes(),
        &TypecheckEnv::default(),
        LoadMode::LOAD_SYNTAX,
    );
    Arc::new(pkg)
}

fn diag_keys(diags: &[(String, guff_analysis::Diagnostic)]) -> Vec<(String, u32, String)> {
    let mut keys: Vec<_> = diags
        .iter()
        .map(|(action_id, d)| (action_id.clone(), d.pos, d.message.clone()))
        .collect();
    keys.sort();
    keys
}

#[test]
fn sequential_and_parallel_diagnostics_match() {
    let printast = fixture_pkg("printast", "example.com/smoke/printast");
    let printf = fixture_pkg("printf", "example.com/smoke/printf");
    assert!(!printast.ill_typed, "{:?}", printast.errors);
    assert!(!printf.ill_typed, "{:?}", printf.errors);

    let analyzers = [
        guff_analysis::passes::printast_analyzer(),
        guff_analysis::passes::printf_analyzer(),
    ];
    let packages = [printast, printf];

    let seq = run_on_packages(
        &analyzers,
        &packages,
        &RunnerOptions {
            sequential: true,
            ..RunnerOptions::default()
        },
    )
    .expect("sequential");

    let par = run_on_packages(
        &analyzers,
        &packages,
        &RunnerOptions {
            sequential: false,
            concurrency: Some(4),
            ..RunnerOptions::default()
        },
    )
    .expect("parallel");

    assert_eq!(
        diag_keys(&seq.diagnostics()),
        diag_keys(&par.diagnostics()),
        "parallel diagnostics must match sequential"
    );
}

/// `release_syntax` frees each package's trees once its last action has run.
/// The diagnostics must not change (no analyzer may read a released tree), and
/// the packages must come out with no syntax — on both schedules.
#[test]
fn release_syntax_keeps_diagnostics_and_frees_trees() {
    let analyzers = [
        guff_analysis::passes::printast_analyzer(),
        guff_analysis::passes::printf_analyzer(),
    ];
    let fresh = || {
        [
            fixture_pkg("printast", "example.com/smoke/printast"),
            fixture_pkg("printf", "example.com/smoke/printf"),
        ]
    };
    let kept = run_on_packages(
        &analyzers,
        &fresh(),
        &RunnerOptions {
            sequential: true,
            ..RunnerOptions::default()
        },
    )
    .expect("kept");
    assert!(!diag_keys(&kept.diagnostics()).is_empty(), "fixture must report something");
    assert!(kept.packages.iter().all(|p| !p.syntax.is_empty()));

    for (sequential, concurrency) in [(true, None), (false, Some(4))] {
        let packages = fresh();
        let released = run_on_packages(
            &analyzers,
            &packages,
            &RunnerOptions {
                sequential,
                concurrency,
                release_syntax: true,
                ..RunnerOptions::default()
            },
        )
        .expect("released");
        assert_eq!(
            diag_keys(&kept.diagnostics()),
            diag_keys(&released.diagnostics()),
            "release_syntax must not change diagnostics (sequential={sequential})"
        );
        for p in &packages {
            assert!(p.syntax.is_empty(), "{} kept its trees (sequential={sequential})", p.id);
        }
    }
}

#[test]
fn package_is_sync_after_ident_mutex() {
    fn assert_sync<T: Sync>() {}
    assert_sync::<Package>();
}
