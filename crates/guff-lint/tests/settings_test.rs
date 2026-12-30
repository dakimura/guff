//! R4: `linters.settings` changes analyzer behaviour / selection.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use guff_analysis::SettingsBag;
use guff_lint::{
    analyzers_for_linter_with_settings, parse_config_str, ErrcheckSettings, GovetSettings,
    IssueFilter, LintResult, LinterSettings, StaticcheckSettings,
};
use guff_packages::{typecheck_package, FxHashMap, LoadMode, Package, TypecheckEnv};
use guff_runner::{run_on_packages, RunnerOptions};
use guff_types::default_sizes;

fn testdata_config(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/testdata/config")
        .join(name)
}

fn fixture_dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/testdata/run")
        .join(name)
}

fn typecheck_fixture(dir: &PathBuf, id: &str, file: &str) -> Arc<Package> {
    let mut pkg = Package {
        id: id.into(),
        pkg_path: id.into(),
        dir: dir.clone(),
        compiled_go_files: vec![dir.join(file)],
        ..Package::default()
    };
    let fset = guff::position::FileSet::new();
    typecheck_package(
        &mut pkg,
        &fset,
        &FxHashMap::default(),
        &FxHashMap::default(),
        default_sizes(),
        &TypecheckEnv::default(),
        LoadMode::LOAD_SYNTAX,
    );
    Arc::new(pkg)
}

fn run_errcheck(pkg: Arc<Package>, settings: &LinterSettings) -> LintResult {
    let analyzers =
        analyzers_for_linter_with_settings("errcheck", settings).expect("errcheck");
    let run = run_on_packages(
        &analyzers,
        std::slice::from_ref(&pkg),
        &RunnerOptions {
            sequential: true,
            settings: settings.to_bag(),
            ..RunnerOptions::default()
        },
    )
    .expect("run errcheck");
    LintResult {
        packages: vec![pkg],
        run,
        filter: IssueFilter::default(),
        cached_issues: Vec::new(),
        import_failures: Vec::new(),
        withdrawn_build_errors: Default::default(),
        path_mode: guff_lint::PathMode::Rel,
        path_prefix: None,
    }
}

#[test]
fn parse_v2_errcheck_check_blank_settings() {
    let contents = fs::read_to_string(testdata_config("v2_errcheck_check_blank.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(
        settings.errcheck,
        ErrcheckSettings {
            check_blank: true,
            check_type_assertions: false,
            ..ErrcheckSettings::default()
        }
    );
}

#[test]
fn parse_v2_errcheck_exclude_functions_settings() {
    let contents =
        fs::read_to_string(testdata_config("v2_errcheck_exclude_functions.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(
        settings.errcheck,
        ErrcheckSettings {
            check_blank: true,
            exclude_functions: vec![
                "io.Copy".into(),
                "io.WriteString".into(),
                "(net/http.ResponseWriter).Write".into(),
            ],
            ..ErrcheckSettings::default()
        }
    );
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_errcheck::Options>("errcheck")
        .expect("errcheck options");
    assert!(opts.check_blank);
    assert!(!opts.disable_default_exclusions);
    assert_eq!(opts.exclude_functions.len(), 3);
}

#[test]
fn parse_v2_govet_and_staticcheck_settings() {
    let govet = fs::read_to_string(testdata_config("v2_govet_enable_printf.yml")).unwrap();
    let s = LinterSettings::from_yaml(parse_config_str(&govet).unwrap().linter_settings_raw());
    assert_eq!(
        s.govet,
        GovetSettings {
            disable_all: true,
            enable: vec!["printf".into()],
            ..GovetSettings::default()
        }
    );

    let sc = fs::read_to_string(testdata_config("v2_staticcheck_disable_sa1004.yml")).unwrap();
    let s = LinterSettings::from_yaml(parse_config_str(&sc).unwrap().linter_settings_raw());
    assert_eq!(
        s.staticcheck,
        StaticcheckSettings {
            checks: Some(vec!["all".into(), "-SA1004".into()]),
            ..StaticcheckSettings::default()
        }
    );
}

#[test]
fn parse_v2_staticcheck_stylecheck_settings() {
    let yaml = fs::read_to_string(testdata_config("v2_staticcheck_stylecheck_settings.yml")).unwrap();
    let s = LinterSettings::from_yaml(parse_config_str(&yaml).unwrap().linter_settings_raw());
    assert_eq!(
        s.staticcheck.checks,
        Some(vec!["ST1001".into(), "ST1003".into(), "ST1013".into()])
    );
    // stylecheck overlay wins for initialisms (adds CUSTOM).
    assert_eq!(
        s.staticcheck.initialisms,
        Some(vec!["HTTP".into(), "API".into(), "CUSTOM".into()])
    );
    assert_eq!(
        s.staticcheck.dot_import_whitelist,
        Some(vec!["fmt".into()])
    );
    assert_eq!(
        s.staticcheck.http_status_code_whitelist,
        Some(vec!["200".into(), "404".into(), "506".into()])
    );

    let bag = s.to_bag();
    let opts = bag
        .get::<guff_staticcheck::StylecheckOptions>("staticcheck")
        .expect("staticcheck settings in bag");
    assert!(opts.effective_initialisms().contains("CUSTOM"));
    assert!(opts.effective_dot_import_whitelist().contains("fmt"));
    assert!(opts.http_status_whitelisted(506));
    assert!(!opts.http_status_whitelisted(400));
}

#[test]
fn errcheck_check_blank_true_flags_blank_assignment() {
    let dir = fixture_dir("errcheck_blank");
    let pkg = typecheck_fixture(&dir, "example.com/guff-test/errcheck_blank", "bad.go");
    assert!(!pkg.ill_typed, "{:?}", pkg.errors);

    let off = LinterSettings::default();
    let without = run_errcheck(Arc::clone(&pkg), &off);
    assert_eq!(
        without.raw_diagnostic_count(),
        0,
        "default errcheck should ignore `_ = returnsErr()`"
    );

    let on = LinterSettings {
        errcheck: ErrcheckSettings {
            check_blank: true,
            ..ErrcheckSettings::default()
        },
        ..LinterSettings::default()
    };
    let with = run_errcheck(pkg, &on);
    assert!(
        with.raw_diagnostic_count() > 0,
        "check-blank: true must flag `_ = returnsErr()`"
    );
}

#[test]
fn settings_bag_carries_errcheck_options() {
    let settings = LinterSettings {
        errcheck: ErrcheckSettings {
            check_blank: true,
            check_type_assertions: true,
            ..ErrcheckSettings::default()
        },
        ..LinterSettings::default()
    };
    let bag: Arc<SettingsBag> = settings.to_bag();
    let opts = bag
        .get::<guff_errcheck::Options>("errcheck")
        .expect("errcheck options");
    assert!(opts.check_blank);
    assert!(opts.check_asserts);
    assert!(!opts.disable_default_exclusions);
    assert!(opts.exclude_functions.is_empty());
}

#[test]
fn parse_v2_revive_severity_settings() {
    let contents = fs::read_to_string(testdata_config("v2_revive_severity.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.revive.severity.as_deref(), Some("warning"));
    let dot = settings
        .revive
        .rules
        .as_ref()
        .and_then(|rules| rules.iter().find(|r| r.name == "dot-imports"));
    assert_eq!(dot.and_then(|r| r.severity.as_deref()), Some("error"));
}

#[test]
fn parse_v2_revive_confidence_and_generated_header() {
    let contents = fs::read_to_string(testdata_config("v2_revive_confidence.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.revive.confidence, Some(0.9));
    assert!(settings.revive.ignore_generated_header);
    let bag = settings.to_bag();
    let revive = bag.get::<guff_revive::Settings>("revive").unwrap();
    assert_eq!(revive.confidence_threshold(), 0.9);
    assert!(revive.ignore_generated_header);
}

#[test]
fn parse_v2_revive_prometheus_style_rule_arguments() {
    let contents = fs::read_to_string(testdata_config("v2_revive_prometheus_args.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    let bag = settings.to_bag();
    let revive = bag
        .get::<guff_revive::Settings>("revive")
        .expect("revive settings");

    let ctx = revive.rule("context-as-argument").expect("context-as-argument");
    match ctx.arguments.first() {
        Some(guff_revive::RuleArgument::Map(map)) => {
            match map.get("allowTypesBefore") {
                Some(guff_revive::RuleArgument::String(s)) => {
                    assert_eq!(s, "*testing.T,testing.TB");
                }
                other => panic!("expected allowTypesBefore string, got {other:?}"),
            }
        }
        other => panic!("expected map argument, got {other:?}"),
    }

    for name in ["early-return", "indent-error-flow", "superfluous-else"] {
        let rule = revive.rule(name).unwrap_or_else(|| panic!("missing {name}"));
        assert!(
            rule.arguments.iter().any(|a| matches!(
                a,
                guff_revive::RuleArgument::String(s) if s == "preserveScope"
            )),
            "{name} should carry preserveScope: {:?}",
            rule.arguments
        );
    }

    let var_naming = revive.rule("var-naming").expect("var-naming");
    assert_eq!(var_naming.arguments.len(), 3, "{:?}", var_naming.arguments);
    match var_naming.arguments.first() {
        Some(guff_revive::RuleArgument::List(l)) if l.is_empty() => {}
        other => panic!("arg0 allowlist: {other:?}"),
    }
    match var_naming.arguments.get(1) {
        Some(guff_revive::RuleArgument::List(l)) if l.is_empty() => {}
        other => panic!("arg1 blocklist: {other:?}"),
    }
    match var_naming.arguments.get(2) {
        Some(guff_revive::RuleArgument::List(items)) => {
            let Some(guff_revive::RuleArgument::Map(map)) = items.first() else {
                panic!("expected options map in list, got {items:?}");
            };
            assert!(
                map.contains_key("skip-package-name-checks"),
                "prometheus skip-package-name-checks key: {map:?}"
            );
        }
        other => panic!("expected list third arg, got {other:?}"),
    }
}

#[test]
fn parse_v2_dupl_threshold_settings() {
    let contents = fs::read_to_string(testdata_config("v2_dupl_threshold.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.dupl.threshold, Some(30));
    let bag = settings.to_bag();
    let opts = bag.get::<guff_dupl::Options>("dupl").unwrap();
    assert_eq!(opts.threshold, 30);
}

#[test]
fn parse_v2_misspell_settings() {
    let contents = fs::read_to_string(testdata_config("v2_misspell_restricted.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.misspell.locale.as_deref(), Some("US"));
    assert_eq!(settings.misspell.ignore_words, vec!["amercia"]);
    assert_eq!(settings.misspell.mode.as_deref(), Some("restricted"));
    let bag = settings.to_bag();
    let opts = bag.get::<guff_misspell::Options>("misspell").unwrap();
    assert_eq!(opts.locale, "US");
    assert!(opts.restricted());
    assert_eq!(opts.ignore_words, vec!["amercia"]);
    assert_eq!(opts.extra_words.len(), 1);
}

#[test]
fn parse_v2_misspell_ignore_rules_alias() {
    let contents = fs::read_to_string(testdata_config("v2_misspell_ignore_rules.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(
        settings.misspell.ignore_words,
        vec!["Unknwon".to_string(), "Creater".to_string()]
    );
}

#[test]
fn parse_v2_style_linter_settings() {
    let contents = fs::read_to_string(testdata_config("v2_style_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.gocyclo.min_complexity, Some(50));
    assert_eq!(settings.dogsled.max_blank_identifiers, Some(4));
    assert_eq!(settings.funlen.statements, Some(50));
    assert_eq!(settings.cyclop.max_complexity, Some(20));
    assert_eq!(settings.lll.line_length, Some(200));
    assert_eq!(settings.nakedret.max_func_lines, Some(50));
    assert_eq!(settings.nlreturn.block_size, Some(10));
    let bag = settings.to_bag();
    assert_eq!(
        bag.get::<guff_style::GocycloOptions>("gocyclo")
            .unwrap()
            .min_complexity,
        50
    );
    assert_eq!(
        bag.get::<guff_style::DogsledOptions>("dogsled")
            .unwrap()
            .max_blank_identifiers,
        4
    );
    assert_eq!(
        bag.get::<guff_style::FunlenOptions>("funlen")
            .unwrap()
            .statements,
        50
    );
    assert_eq!(
        bag.get::<guff_style::CyclopOptions>("cyclop")
            .unwrap()
            .max_complexity,
        20
    );
    assert_eq!(
        bag.get::<guff_style::LllOptions>("lll").unwrap().line_length,
        200
    );
    assert_eq!(
        bag.get::<guff_style::NakedretOptions>("nakedret")
            .unwrap()
            .max_func_lines,
        50
    );
    assert_eq!(
        bag.get::<guff_style::NlreturnOptions>("nlreturn")
            .unwrap()
            .block_size,
        10
    );
}

#[test]
fn parse_funlen_negative_lines_disables_line_limit() {
    // Traefik: `lines: -1` must not fail deserialization (previously Option<usize>
    // rejected the whole funlen block and silently used defaults).
    let yaml = r#"
funlen:
  lines: -1
  statements: 120
"#;
    let value: serde_yaml::Value = serde_yaml::from_str(yaml).unwrap();
    let settings = LinterSettings::from_yaml(&value);
    assert_eq!(settings.funlen.lines, Some(-1));
    assert_eq!(settings.funlen.statements, Some(120));
    let opts = settings.funlen.to_guff_funlen();
    assert_eq!(opts.lines, usize::MAX);
    assert_eq!(opts.statements, 120);
}

#[test]
fn parse_v2_style_extended_linter_settings() {
    let contents =
        fs::read_to_string(testdata_config("v2_style_settings_extended.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.cyclop.package_average, Some(5.0));
    assert_eq!(settings.cyclop.skip_tests, Some(true));
    assert_eq!(settings.predeclared.ignore, vec!["len".to_string()]);
    assert_eq!(settings.predeclared.qualified, Some(true));
    assert_eq!(settings.perfsprint.integer_format, Some(false));
    assert_eq!(settings.perfsprint.int_conversion, Some(false));
    assert_eq!(settings.perfsprint.err_error, Some(true));
    assert_eq!(settings.perfsprint.errorf, Some(false));
    assert_eq!(settings.perfsprint.concat_loop, Some(false));
    assert_eq!(settings.perfsprint.loop_other_ops, Some(true));
    assert_eq!(settings.goconst.min_occurrences, Some(10));
    assert_eq!(settings.goconst.numbers, Some(true));
    assert_eq!(settings.goconst.min, Some(2));
    assert_eq!(settings.goconst.max, Some(5));
    assert_eq!(settings.goconst.match_constant, Some(false));
    assert_eq!(settings.goconst.find_duplicates, Some(true));
    assert_eq!(settings.mnd.checks.as_ref().map(|c| c.len()), Some(1));
    assert_eq!(settings.prealloc.range_loops, Some(false));
    assert_eq!(settings.tagalign.align, Some(false));
    assert_eq!(settings.wsl.strict_append, Some(false));
    let bag = settings.to_bag();
    assert_eq!(
        bag.get::<guff_style::CyclopOptions>("cyclop")
            .unwrap()
            .package_average,
        5.0
    );
    // The fixture sets `nakedret.skip-test-files: true`, but golangci-lint's
    // wrapper never passes it to the analyzer: test files stay checked.
    assert!(!bag.get::<guff_style::NakedretOptions>("nakedret").unwrap().skip_test_files);
    assert_eq!(
        bag.get::<guff_style::GoconstOptions>("goconst")
            .unwrap()
            .min_occurrences,
        10
    );
    assert!(bag.get::<guff_style::GoconstOptions>("goconst").unwrap().numbers);
    assert_eq!(
        bag.get::<guff_style::GoconstOptions>("goconst")
            .unwrap()
            .number_min,
        2
    );
    assert_eq!(
        bag.get::<guff_style::GoconstOptions>("goconst")
            .unwrap()
            .number_max,
        5
    );
    assert!(
        !bag.get::<guff_style::GoconstOptions>("goconst")
            .unwrap()
            .match_constant
    );
    assert!(
        bag.get::<guff_style::GoconstOptions>("goconst")
            .unwrap()
            .find_duplicates
    );
    assert!(
        !bag.get::<guff_style::PerfsprintOptions>("perfsprint")
            .unwrap()
            .concat_loop
    );
    assert!(
        bag.get::<guff_style::PerfsprintOptions>("perfsprint")
            .unwrap()
            .loop_other_ops
    );
    assert!(
        !bag.get::<guff_style::PerfsprintOptions>("perfsprint")
            .unwrap()
            .int_conversion
    );
    assert!(
        bag.get::<guff_style::PerfsprintOptions>("perfsprint")
            .unwrap()
            .err_error
    );
    assert!(
        !bag.get::<guff_style::PerfsprintOptions>("perfsprint")
            .unwrap()
            .errorf
    );
    assert_eq!(settings.copyloopvar.check_alias, Some(true));
    assert_eq!(settings.usetesting.os_setenv, Some(true));
    assert_eq!(settings.usetesting.os_temp_dir, Some(true));
    assert_eq!(settings.usetesting.os_mkdir_temp, Some(false));
    assert_eq!(settings.usestdlibvars.http_method, Some(false));
    assert_eq!(settings.usestdlibvars.http_status_code, Some(false));
    assert!(
        bag.get::<guff_style::CopyloopvarOptions>("copyloopvar")
            .unwrap()
            .check_alias
    );
    assert!(
        bag.get::<guff_style::UsetestingOptions>("usetesting")
            .unwrap()
            .os_setenv
    );
    assert!(
        !bag.get::<guff_style::UsetestingOptions>("usetesting")
            .unwrap()
            .os_mkdir_temp
    );
    assert!(
        !bag.get::<guff_style::UsestdlibvarsOptions>("usestdlibvars")
            .unwrap()
            .http_method
    );
}

#[test]
fn parse_v2_usestdlibvars_optional_settings() {
    let contents =
        fs::read_to_string(testdata_config("v2_usestdlibvars_optional.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.usestdlibvars.http_method, Some(false));
    assert_eq!(settings.usestdlibvars.http_status_code, Some(false));
    assert_eq!(settings.usestdlibvars.time_weekday, Some(true));
    assert_eq!(settings.usestdlibvars.time_month, Some(true));
    assert_eq!(settings.usestdlibvars.time_layout, Some(true));
    assert_eq!(settings.usestdlibvars.crypto_hash, Some(true));
    assert_eq!(settings.usestdlibvars.default_rpc_path, Some(true));
    assert_eq!(settings.usestdlibvars.sql_isolation_level, Some(true));
    assert_eq!(settings.usestdlibvars.tls_signature_scheme, Some(true));
    assert_eq!(settings.usestdlibvars.constant_kind, Some(true));
    assert_eq!(settings.usestdlibvars.time_date_month, Some(true));
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::UsestdlibvarsOptions>("usestdlibvars")
        .unwrap();
    assert!(!opts.http_method);
    assert!(opts.time_weekday);
    assert!(opts.crypto_hash);
    assert!(opts.time_date_month);
}

#[test]
fn parse_v2_unconvert_settings() {
    let contents = fs::read_to_string(testdata_config("v2_unconvert_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.unconvert.fast_math, Some(true));
    assert_eq!(settings.unconvert.safe, Some(true));
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::UnconvertOptions>("unconvert")
        .expect("unconvert options");
    assert!(opts.fast_math);
    assert!(opts.safe);
}

#[test]
fn parse_v2_exhaustruct_settings() {
    let contents = fs::read_to_string(testdata_config("v2_exhaustruct_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.exhaustruct.include, vec![r".*\.Included$"]);
    assert_eq!(settings.exhaustruct.exclude, vec![r".*\.SkipMe$"]);
    assert_eq!(settings.exhaustruct.allow_empty, Some(true));
    assert_eq!(
        settings.exhaustruct.allow_empty_rx,
        vec![r".*\.OptEmpty$"]
    );
    assert_eq!(settings.exhaustruct.allow_empty_returns, Some(true));
    assert_eq!(settings.exhaustruct.allow_empty_declarations, Some(true));
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::ExhaustructOptions>("exhaustruct")
        .expect("exhaustruct options");
    assert!(opts.allow_empty);
    assert!(opts.allow_empty_returns);
    assert!(opts.allow_empty_declarations);
    assert_eq!(opts.include.len(), 1);
}

#[test]
fn parse_v2_exhaustive_settings() {
    let contents = fs::read_to_string(testdata_config("v2_exhaustive_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.exhaustive.check, vec!["switch", "map"]);
    assert_eq!(settings.exhaustive.default_signifies_exhaustive, Some(true));
    assert_eq!(settings.exhaustive.default_case_required, Some(false));
    assert_eq!(
        settings.exhaustive.ignore_enum_members.as_deref(),
        Some(r"example\.com/exhaustive\.Skip.+")
    );
    assert_eq!(
        settings.exhaustive.ignore_enum_types.as_deref(),
        Some(r"example\.com/exhaustive\.IgnoreMe")
    );
    assert_eq!(settings.exhaustive.package_scope_only, Some(true));
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::ExhaustiveOptions>("exhaustive")
        .expect("exhaustive options");
    assert!(opts.check_switch);
    assert!(opts.check_map);
    assert!(opts.default_signifies_exhaustive);
    assert!(!opts.default_case_required);
    assert!(opts.package_scope_only);
    // The deprecated pattern strings become the first repeated flag.
    assert_eq!(opts.ignore_constants, vec![r"example\.com/exhaustive\.Skip.+"]);
    assert_eq!(opts.ignore_types, vec![r"example\.com/exhaustive\.IgnoreMe"]);
}

#[test]
fn parse_v2_musttag_settings() {
    let contents = fs::read_to_string(testdata_config("v2_musttag_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.musttag.functions.len(), 1);
    assert_eq!(
        settings.musttag.functions[0].name,
        "example.com/musttag.DecodeYAML"
    );
    assert_eq!(settings.musttag.functions[0].tag, "yaml");
    assert_eq!(settings.musttag.functions[0].arg_pos, 1);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::MusttagOptions>("musttag")
        .expect("musttag options");
    assert_eq!(opts.functions.len(), 1);
    assert_eq!(opts.functions[0].tag, "yaml");
}

#[test]
fn parse_v2_loggercheck_settings() {
    let contents = fs::read_to_string(testdata_config("v2_loggercheck_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.loggercheck.slog, Some(true));
    assert_eq!(settings.loggercheck.kitlog, Some(false));
    assert!(settings.loggercheck.require_string_key);
    assert!(settings.loggercheck.no_printf_like);
    assert_eq!(
        settings.loggercheck.rules,
        vec!["example.com/loggercheck.MyLog".to_string()]
    );
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::LoggercheckOptions>("loggercheck")
        .expect("loggercheck options");
    assert!(opts.slog);
    assert!(!opts.kitlog);
    assert!(opts.require_string_key);
    assert!(opts.no_printf_like);
    assert_eq!(opts.rules, vec!["example.com/loggercheck.MyLog".to_string()]);
}

#[test]
fn parse_v2_sloglint_settings() {
    let contents = fs::read_to_string(testdata_config("v2_sloglint_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(settings.sloglint.no_mixed_args);
    assert!(settings.sloglint.attr_only);
    assert_eq!(settings.sloglint.no_global.as_deref(), Some("all"));
    assert_eq!(settings.sloglint.context.as_deref(), Some("scope"));
    assert!(settings.sloglint.static_msg);
    assert_eq!(settings.sloglint.msg_style.as_deref(), Some("lowercased"));
    assert!(settings.sloglint.no_raw_keys);
    assert_eq!(settings.sloglint.key_naming_case.as_deref(), Some("snake"));
    assert_eq!(settings.sloglint.allowed_keys, vec!["user_id".to_string()]);
    assert_eq!(
        settings.sloglint.forbidden_keys,
        vec!["time".to_string(), "level".to_string()]
    );
    assert!(settings.sloglint.args_on_sep_lines);
    assert_eq!(settings.sloglint.custom_funcs.len(), 1);
    assert_eq!(
        settings.sloglint.custom_funcs[0].name,
        "example.com/sloglint.MyLog"
    );
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::SloglintOptions>("sloglint")
        .expect("sloglint options");
    assert!(opts.attr_only);
    assert_eq!(opts.no_global.as_deref(), Some("all"));
    assert_eq!(opts.custom_funcs.len(), 1);
    assert_eq!(opts.custom_funcs[0].msg_pos, 0);
}

#[test]
fn parse_v2_testifylint_settings() {
    let contents = fs::read_to_string(testdata_config("v2_testifylint_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(settings.testifylint.disable_all);
    assert!(!settings.testifylint.enable_all);
    assert_eq!(
        settings.testifylint.enable,
        vec![
            "bool-compare".to_string(),
            "empty".to_string(),
            "expected-actual".to_string(),
            "time-compare".to_string(),
            "formatter".to_string(),
            "suite-extra-assert-call".to_string(),
        ]
    );
    assert!(settings.testifylint.bool_compare.ignore_custom_types);
    assert_eq!(
        settings.testifylint.expected_actual.pattern.as_deref(),
        Some("^wanted$")
    );
    assert_eq!(
        settings
            .testifylint
            .time_compare
            .suppress_calls_pattern
            .as_deref(),
        Some("UTC|Round")
    );
    assert!(!settings.testifylint.formatter.check_format_string);
    assert!(settings.testifylint.formatter.require_f_funcs);
    assert!(!settings.testifylint.formatter.require_string_msg);
    assert_eq!(
        settings.testifylint.suite_extra_assert_call.mode.as_deref(),
        Some("require")
    );
    assert_eq!(
        settings.testifylint.require_error.fn_pattern.as_deref(),
        Some("^NoError$")
    );
    assert!(settings.testifylint.go_require.ignore_http_handlers);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::TestifylintOptions>("testifylint")
        .expect("testifylint options");
    assert!(opts.disable_all);
    assert_eq!(
        opts.require_error_fn_pattern.as_deref(),
        Some("^NoError$")
    );
    assert!(opts.go_require_ignore_http_handlers);
    assert_eq!(
        opts.enable,
        vec![
            "bool-compare".to_string(),
            "empty".to_string(),
            "expected-actual".to_string(),
            "time-compare".to_string(),
            "formatter".to_string(),
            "suite-extra-assert-call".to_string(),
        ]
    );
    assert!(opts.bool_compare_ignore_custom_types);
    assert_eq!(opts.expected_actual_pattern.as_deref(), Some("^wanted$"));
    assert_eq!(
        opts.time_compare_suppress_calls_pattern.as_deref(),
        Some("UTC|Round")
    );
    assert!(!opts.formatter_check_format_string);
    assert!(opts.formatter_require_f_funcs);
    assert!(!opts.formatter_require_string_msg);
    assert_eq!(
        opts.suite_extra_assert_call_mode,
        guff_style::SuiteExtraAssertCallMode::Require
    );
}

#[test]
fn parse_v2_errchkjson_settings() {
    use guff_lint::ErrchkjsonSettings;

    let contents = fs::read_to_string(testdata_config("v2_errchkjson_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(
        settings.errchkjson,
        ErrchkjsonSettings {
            check_error_free_encoding: true,
            report_no_exported: true,
        }
    );
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_error::ErrchkjsonOptions>("errchkjson")
        .expect("errchkjson options");
    assert!(!opts.omit_safe);
    assert!(opts.report_no_exported);
}

#[test]
fn parse_v2_wrapcheck_settings() {
    use guff_lint::WrapcheckSettings;

    let contents = fs::read_to_string(testdata_config("v2_wrapcheck_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(
        settings.wrapcheck,
        WrapcheckSettings {
            ignore_sigs: Some(vec![".Errorf(".into(), "errors.New(".into()]),
            extra_ignore_sigs: vec!["encoding/json.Marshal(".into()],
            ignore_sig_regexps: vec![r"\.New.*Error\(".into()],
            ignore_package_globs: vec!["encoding/*".into()],
            ignore_interface_regexps: vec!["Reader$".into()],
            report_internal_errors: true,
        }
    );
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_error::WrapcheckOptions>("wrapcheck")
        .expect("wrapcheck options");
    assert_eq!(
        opts.ignore_sigs.as_ref().map(|v| v.len()),
        Some(2)
    );
    assert_eq!(opts.extra_ignore_sigs.len(), 1);
    assert_eq!(opts.ignore_package_globs, vec!["encoding/*".to_string()]);
    assert!(opts.report_internal_errors);
}

#[test]
fn parse_v2_rowserrcheck_settings() {
    use guff_lint::RowserrcheckSettings;

    let contents = fs::read_to_string(testdata_config("v2_rowserrcheck_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(
        settings.rowserrcheck,
        RowserrcheckSettings {
            packages: vec!["github.com/jmoiron/sqlx".into()],
        }
    );
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_error::RowserrcheckOptions>("rowserrcheck")
        .expect("rowserrcheck options");
    assert_eq!(opts.packages, vec!["github.com/jmoiron/sqlx"]);
}

#[test]
fn parse_v2_bodyclose_settings() {
    use guff_lint::BodycloseSettings;

    let contents = fs::read_to_string(testdata_config("v2_bodyclose_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(
        settings.bodyclose,
        BodycloseSettings {
            check_consumption: true,
        }
    );
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_context::BodycloseOptions>("bodyclose")
        .expect("bodyclose options");
    assert!(opts.check_consumption);
}

#[test]
fn parse_v2_comment_settings() {
    use guff_lint::{DupwordSettings, GodotSettings, GodoxSettings};


    let contents = fs::read_to_string(testdata_config("v2_comment_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(
        settings.godot,
        GodotSettings {
            scope: Some("declarations".into()),
            exclude: vec!["^FIXME:".into(), "^TODO:".into()],
            period: Some(false),
            capital: Some(true),
        }
    );
    assert_eq!(
        settings.godox,
        GodoxSettings {
            keywords: vec!["NOTE".into(), "HACK".into()],
        }
    );
    assert_eq!(
        settings.dupword,
        DupwordSettings {
            keywords: vec!["the".into()],
            ignore: vec!["is".into()],
            comments_only: Some(true),
            skip_raw_strings: None,
        }
    );
    let bag = settings.to_bag();
    let godot = bag
        .get::<guff_comment::GodotOptions>("godot")
        .expect("godot options");
    assert!(!godot.period);
    assert!(godot.capital);
    assert_eq!(godot.exclude.len(), 2);
    let godox = bag
        .get::<guff_comment::GodoxOptions>("godox")
        .expect("godox options");
    assert_eq!(godox.keywords, vec!["NOTE".to_string(), "HACK".to_string()]);
    let dupword = bag
        .get::<guff_comment::DupwordOptions>("dupword")
        .expect("dupword options");
    assert!(dupword.comments_only);
    assert_eq!(dupword.keywords, vec!["the".to_string()]);
    assert_eq!(dupword.ignore, vec!["is".to_string()]);
}

#[test]
fn parse_v2_import_settings() {
    use guff_lint::{DepguardSettings, GomoddirectivesSettings};

    let contents = fs::read_to_string(testdata_config("v2_import_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());

    assert_eq!(settings.depguard.rules.len(), 1);
    let main = settings.depguard.rules.get("main").expect("Main rule, lowercased as viper does");
    assert_eq!(main.list_mode.as_deref(), Some("lax"));
    assert_eq!(main.files, vec!["$all".to_string(), "!$test".to_string()]);
    assert_eq!(main.allow, vec!["$gostd".to_string()]);
    assert_eq!(main.deny.len(), 1);
    assert_eq!(main.deny[0].pkg, "github.com/sirupsen/logrus");
    assert_eq!(main.deny[0].desc, "use log/slog");

    assert_eq!(
        settings.gomoddirectives,
        GomoddirectivesSettings {
            replace_allow_all: true,
            replace_local: true,
            replace_allow_list: vec!["launchpad.net/gocheck".into()],
            retract_allow_no_explanation: true,
            exclude_forbidden: true,
            toolchain_forbidden: true,
            tool_forbidden: true,
            go_debug_forbidden: true,
            ignore_forbidden: true,
            toolchain_pattern: r"^go1\.".into(),
            go_version_pattern: r"^1\.".into(),
            check_module_path: true,
        }
    );

    // Two linters, each with its own settings.
    let logrus = guff_import::BlockedModule {
        module: "github.com/sirupsen/logrus".into(),
        recommendations: vec!["log/slog".into()],
        reason: "use log/slog".into(),
    };
    let v1 = guff_import::GomodguardOptions {
        allowed_modules: vec!["example.com/a".into(), "example.com/b".into()],
        allowed_domains: vec!["golang.org".into()],
        blocked_modules: vec![logrus],
        blocked_versions: vec![guff_import::BlockedVersion {
            module: "example.com/c".into(),
            version: "1.5".into(),
            reason: "old".into(),
        }],
        local_replace_directives: true,
        work_dir: None,
    };
    let rule = |module: &str, match_type: &str, version: &str| guff_import::ModuleRule {
        module: module.into(),
        match_type: match_type.into(),
        version: version.into(),
    };
    let v2 = guff_import::GomodguardV2Options {
        allowed: vec![rule("example.com", "prefix", ">1")],
        blocked: vec![guff_import::BlockedRule {
            rule: rule("github.com/pkg/errors", "", ""),
            module: guff_import::BlockedModule {
                module: "github.com/pkg/errors".into(),
                recommendations: Vec::new(),
                reason: "use std errors".into(),
            },
        }],
        local_replace_directives: false,
        work_dir: None,
    };
    assert_eq!(settings.gomodguard, v1);
    assert_eq!(settings.gomodguard_v2, v2);

    let bag = settings.to_bag();
    let dep = bag
        .get::<guff_import::DepguardOptions>("depguard")
        .expect("depguard options");
    assert_eq!(dep.rules.len(), 1);
    assert_eq!(dep.rules[0].list_mode, guff_import::ListMode::Lax);
    let gmd = bag
        .get::<guff_import::GomoddirectivesOptions>("gomoddirectives")
        .expect("gomoddirectives options");
    assert!(gmd.replace_local);
    assert!(gmd.exclude_forbidden);
    assert!(gmd.check_module_path);
    assert_eq!(bag.get::<guff_import::GomodguardOptions>("gomodguard"), Some(&v1));
    assert_eq!(bag.get::<guff_import::GomodguardV2Options>("gomodguard_v2"), Some(&v2));

    // Smoke: empty DepguardSettings round-trips to empty rules (analyzer default).
    let _ = DepguardSettings::default();
}

/// v1 spelled it with underscores; v2 does not know that spelling.
#[test]
fn gomodguard_local_replace_key_depends_on_the_config_version() {
    let settings = "gomodguard: {blocked: {local_replace_directives: true}}";
    for (cfg, want) in [
        (format!("linters-settings: {{{settings}}}\n"), true),
        (format!("version: \"2\"\nlinters: {{settings: {{{settings}}}}}\n"), false),
    ] {
        let parsed = parse_config_str(&cfg).unwrap();
        let settings = LinterSettings::from_yaml(parsed.linter_settings_raw());
        assert_eq!(settings.gomodguard.local_replace_directives, want, "{cfg}");
    }
}

#[test]
fn parse_v2_modernize_settings() {
    let contents = fs::read_to_string(testdata_config("v2_modernize_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(
        settings.modernize.disable,
        vec![
            "omitzero".to_string(),
            "newexpr".to_string(),
            "any".to_string()
        ]
    );
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::ModernizeOptions>("modernize")
        .expect("modernize options");
    // `to_guff_modernize` appends its `SUITE_EXTRA_OFF` list — the checkers guff
    // implements that golangci-lint's vendored x/tools Suite does not enable — on
    // top of whatever the user disabled. So the length is 3 + that list, and
    // asserting a literal count made this test fail as soon as the list grew.
    // Assert the invariants instead: the user's entries lead, in order, and the
    // suite-extra defaults are appended without duplicating anything.
    assert_eq!(
        opts.disable
            .iter()
            .take(3)
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["omitzero", "newexpr", "any"],
    );
    assert!(
        opts.disable.iter().any(|d| d == "bloop"),
        "suite-extra defaults must be appended: {:?}",
        opts.disable
    );
    // stringscut is Suite's own (Index → Cut, x/tools v0.44) and stays on.
    assert!(
        !opts.disable.iter().any(|d| d == "stringscut"),
        "stringscut is in the Suite: {:?}",
        opts.disable
    );
    let mut deduped = opts.disable.clone();
    deduped.sort();
    deduped.dedup();
    assert_eq!(
        deduped.len(),
        opts.disable.len(),
        "duplicate disable entries: {:?}",
        opts.disable
    );
}

#[test]
fn parse_v2_gocritic_settings() {
    let contents = fs::read_to_string(testdata_config("v2_gocritic_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(settings.gocritic.enable_all);
    assert_eq!(
        settings.gocritic.disabled_checks,
        vec![
            "appendAssign".to_string(),
            "ifElseChain".to_string(),
            "underef".to_string(),
        ]
    );
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::GocriticOptions>("gocritic")
        .expect("gocritic options");
    assert!(opts.enable_all);
    assert!(opts.disabled_checks.iter().any(|d| d == "appendAssign"));
}

#[test]
fn parse_v2_forbidigo_settings() {
    let contents = fs::read_to_string(testdata_config("v2_forbidigo_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.forbidigo.forbid.len(), 2);
    assert_eq!(settings.forbidigo.exclude_godoc_examples, Some(true));
    assert!(!settings.forbidigo.analyze_types);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::ForbidigoOptions>("forbidigo")
        .expect("forbidigo options");
    assert_eq!(opts.forbid.len(), 2);
    assert_eq!(opts.forbid[0].pattern, r"^fmt\.Print.*$");
    assert_eq!(opts.forbid[0].msg, "Do not commit print statements.");
    assert!(opts.forbid[1].pattern.contains("ioutil"));
    assert!(opts.exclude_godoc_examples);
}

#[test]
fn parse_v2_asasalint_settings() {
    let contents = fs::read_to_string(testdata_config("v2_asasalint_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.asasalint.exclude, vec!["Append".to_string()]);
    assert!(!settings.asasalint.use_builtin_exclusions);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::AsasalintOptions>("asasalint")
        .expect("asasalint options");
    assert_eq!(opts.exclude, vec!["Append".to_string()]);
    assert!(!opts.use_builtin_exclusions);
}

#[test]
fn parse_v2_gosmopolitan_settings() {
    let contents = fs::read_to_string(testdata_config("v2_gosmopolitan_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(settings.gosmopolitan.allow_time_local);
    assert_eq!(settings.gosmopolitan.escape_hatches, vec!["i18n.T".to_string()]);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::GosmopolitanOptions>("gosmopolitan")
        .expect("gosmopolitan options");
    assert!(opts.allow_time_local);
    assert_eq!(opts.escape_hatches, vec!["i18n.T".to_string()]);
    assert_eq!(
        opts.watch_for_scripts,
        vec!["Han".to_string(), "Arabic".to_string()]
    );
}

#[test]
fn parse_v2_goheader_settings() {
    let contents = fs::read_to_string(testdata_config("v2_goheader_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(settings.goheader.template.contains("Copyright"));
    // viper lower-cases the keys; the template looks them up the same way.
    assert_eq!(
        settings.goheader.values.const_values.get("company").map(String::as_str),
        Some("Example Corp")
    );
    assert_eq!(
        settings.goheader.values.const_values.get("year").map(String::as_str),
        Some("2020")
    );
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::GoheaderOptions>("goheader")
        .expect("goheader options");
    assert!(opts.template.contains("Copyright"));
    assert_eq!(
        opts.const_values.get("company").map(String::as_str),
        Some("Example Corp")
    );
}

#[test]
fn parse_v2_reassign_settings() {
    let contents = fs::read_to_string(testdata_config("v2_reassign_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.reassign.patterns, vec![".*".to_string()]);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::ReassignOptions>("reassign")
        .expect("reassign options");
    assert_eq!(opts.patterns, vec![".*".to_string()]);
}

#[test]
fn parse_v2_recvcheck_settings() {
    let contents = fs::read_to_string(testdata_config("v2_recvcheck_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(settings.recvcheck.disable_builtin);
    assert_eq!(
        settings.recvcheck.exclusions,
        vec!["SQL.Value".to_string(), "*.Scan".to_string()]
    );
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::RecvcheckOptions>("recvcheck")
        .expect("recvcheck options");
    assert!(opts.disable_builtin);
    assert_eq!(
        opts.exclusions,
        vec!["SQL.Value".to_string(), "*.Scan".to_string()]
    );
}

#[test]
fn parse_v2_interfacebloat_settings() {
    let contents =
        fs::read_to_string(testdata_config("v2_interfacebloat_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.interfacebloat.max, 5);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::InterfacebloatOptions>("interfacebloat")
        .expect("interfacebloat options");
    assert_eq!(opts.max, 5);
}

#[test]
fn parse_v2_embeddedstructfieldcheck_settings() {
    let contents =
        fs::read_to_string(testdata_config("v2_embeddedstructfieldcheck_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(!settings.embeddedstructfieldcheck.empty_line);
    assert!(settings.embeddedstructfieldcheck.forbid_mutex);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::EmbeddedstructfieldcheckOptions>("embeddedstructfieldcheck")
        .expect("embeddedstructfieldcheck options");
    assert!(!opts.empty_line);
    assert!(opts.forbid_mutex);
}

#[test]
fn parse_v2_gochecksumtype_settings() {
    let contents =
        fs::read_to_string(testdata_config("v2_gochecksumtype_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(!settings.gochecksumtype.default_signifies_exhaustive);
    assert!(settings.gochecksumtype.include_shared_interfaces);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::GochecksumtypeOptions>("gochecksumtype")
        .expect("gochecksumtype options");
    assert!(!opts.default_signifies_exhaustive);
    assert!(opts.include_shared_interfaces);
}

#[test]
fn parse_v2_maintidx_settings() {
    let contents = fs::read_to_string(testdata_config("v2_maintidx_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.maintidx.under, 100);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::MaintidxOptions>("maintidx")
        .expect("maintidx options");
    assert_eq!(opts.under, 100);
}

#[test]
fn parse_v2_funcorder_settings() {
    // Defaults: constructor + struct-method on, alphabetical + function off.
    let default = guff_lint::FuncorderSettings::default();
    assert!(default.constructor);
    assert!(default.struct_method);
    assert!(!default.alphabetical);
    assert!(!default.function);

    let contents = fs::read_to_string(testdata_config("v2_funcorder_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(!settings.funcorder.constructor);
    assert!(!settings.funcorder.struct_method);
    assert!(settings.funcorder.alphabetical);
    assert!(settings.funcorder.function);

    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::FuncorderOptions>("funcorder")
        .expect("funcorder options");
    assert!(!opts.constructor);
    assert!(!opts.struct_method);
    assert!(opts.alphabetical);
    assert!(opts.function);
}

#[test]
fn parse_v2_varnamelen_settings() {
    let default = guff_lint::VarnamelenSettings::default();
    assert_eq!(default.max_distance, 5);
    assert_eq!(default.min_name_length, 3);
    assert!(!default.check_receiver);

    let contents = fs::read_to_string(testdata_config("v2_varnamelen_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.varnamelen.max_distance, 2);
    assert_eq!(settings.varnamelen.min_name_length, 2);
    assert!(settings.varnamelen.check_receiver);
    assert!(settings.varnamelen.check_return);
    assert!(settings.varnamelen.check_type_param);
    assert!(settings.varnamelen.ignore_type_assert_ok);
    assert!(settings.varnamelen.ignore_map_index_ok);
    assert!(settings.varnamelen.ignore_chan_recv_ok);
    assert_eq!(
        settings.varnamelen.ignore_names,
        vec!["x".to_string(), "err".to_string()]
    );
    assert_eq!(
        settings.varnamelen.ignore_decls,
        vec!["i int".to_string(), "const C".to_string()]
    );

    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::VarnamelenOptions>("varnamelen")
        .expect("varnamelen options");
    assert_eq!(opts.max_distance, 2);
    assert_eq!(opts.min_name_length, 2);
    assert!(opts.check_receiver);
    assert_eq!(opts.ignore_names, vec!["x".to_string(), "err".to_string()]);
}

#[test]
fn parse_v2_unparam_settings() {
    let default_settings = LinterSettings::default();
    assert!(!default_settings.unparam.check_exported);

    let contents = fs::read_to_string(testdata_config("v2_unparam_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(settings.unparam.check_exported);

    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::UnparamOptions>("unparam")
        .expect("unparam options");
    assert!(opts.check_exported);
}

#[test]
fn parse_v2_inamedparam_settings() {
    let contents =
        fs::read_to_string(testdata_config("v2_inamedparam_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(settings.inamedparam.skip_single_param);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::InamedparamOptions>("inamedparam")
        .expect("inamedparam options");
    assert!(opts.skip_single_param);
}

#[test]
fn parse_v2_nolintlint_allow_unused() {
    let yaml = r#"
version: "2"
linters:
  enable:
    - nolintlint
  settings:
    nolintlint:
      allow-unused: true
"#;
    let cfg = parse_config_str(yaml).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(settings.nolintlint.allow_unused);
}

#[test]
fn parse_v2_nonamedreturns_settings() {
    let contents =
        fs::read_to_string(testdata_config("v2_nonamedreturns_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(settings.nonamedreturns.report_error_in_defer);
    assert!(settings.nonamedreturns.allow_unused_named_returns);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::NonamedreturnsOptions>("nonamedreturns")
        .expect("nonamedreturns options");
    assert!(opts.report_error_in_defer);
    assert!(opts.allow_unused_named_returns);
}

#[test]
fn parse_v2_testpackage_settings() {
    let contents =
        fs::read_to_string(testdata_config("v2_testpackage_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.testpackage.skip_regexp, "^$");
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::TestpackageOptions>("testpackage")
        .expect("testpackage options");
    assert_eq!(opts.skip_regexp, "^$");
    assert_eq!(opts.allow_packages, vec!["allowed", "tools"]);
}

#[test]
fn parse_v2_paralleltest_settings() {
    let contents =
        fs::read_to_string(testdata_config("v2_paralleltest_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(settings.paralleltest.ignore_missing);
    assert!(settings.paralleltest.ignore_missing_subtests);
    assert!(settings.paralleltest.check_cleanup);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::ParalleltestOptions>("paralleltest")
        .expect("paralleltest options");
    assert!(opts.ignore_missing);
    assert!(opts.ignore_missing_subtests);
    assert!(opts.check_cleanup);
}

#[test]
fn parse_v2_tagliatelle_settings() {
    let contents =
        fs::read_to_string(testdata_config("v2_tagliatelle_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(
        settings.tagliatelle.case.rules.get("json").map(String::as_str),
        Some("snake")
    );
    assert_eq!(
        settings.tagliatelle.case.rules.get("yaml").map(String::as_str),
        Some("snake")
    );
    assert!(settings.tagliatelle.case.use_field_name);
    assert_eq!(
        settings.tagliatelle.case.ignored_fields,
        vec!["SkipMe".to_string()]
    );
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::TagliatelleOptions>("tagliatelle")
        .expect("tagliatelle options");
    assert_eq!(opts.rules.get("json").map(String::as_str), Some("snake"));
    assert!(opts.use_field_name);
    assert_eq!(opts.ignored_fields, vec!["SkipMe".to_string()]);
}

#[test]
fn parse_v2_decorder_settings() {
    let contents = fs::read_to_string(testdata_config("v2_decorder_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(!settings.decorder.disable_dec_order_check);
    assert!(!settings.decorder.disable_init_func_first_check);
    assert!(!settings.decorder.disable_dec_num_check);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::DecorderOptions>("decorder")
        .expect("decorder options");
    assert_eq!(opts.dec_order, ["type", "const", "var", "func"]);
    assert!(!opts.disable_dec_order_check);
    assert!(!opts.disable_init_func_first_check);
    assert!(!opts.disable_dec_num_check);
}

#[test]
fn parse_v2_iotamixing_settings() {
    let contents = fs::read_to_string(testdata_config("v2_iotamixing_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(settings.iotamixing.report_individual);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::IotamixingOptions>("iotamixing")
        .expect("iotamixing options");
    assert!(opts.report_individual);
}

#[test]
fn parse_v2_grouper_settings() {
    let contents = fs::read_to_string(testdata_config("v2_grouper_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(settings.grouper.const_require_single_const);
    assert!(settings.grouper.const_require_grouping);
    assert!(settings.grouper.import_require_single_import);
    assert!(settings.grouper.import_require_grouping);
    assert!(settings.grouper.type_require_single_type);
    assert!(settings.grouper.type_require_grouping);
    assert!(settings.grouper.var_require_single_var);
    assert!(settings.grouper.var_require_grouping);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::GrouperOptions>("grouper")
        .expect("grouper options");
    assert!(opts.const_require_single_const);
    assert!(opts.import_require_grouping);
    assert!(opts.var_require_single_var);
}

#[test]
fn parse_v2_ireturn_settings() {
    let contents = fs::read_to_string(testdata_config("v2_ireturn_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.ireturn.reject, vec!["empty".to_string()]);
    assert!(settings.ireturn.allow.is_empty());
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::IreturnOptions>("ireturn")
        .expect("ireturn options");
    assert_eq!(opts.reject, vec!["empty".to_string()]);
}

#[test]
fn parse_v2_gosec_settings() {
    let contents = fs::read_to_string(testdata_config("v2_gosec_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.gosec.includes, vec!["G501".to_string()]);
    assert_eq!(settings.gosec.excludes, vec!["G103".to_string()]);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::GosecOptions>("gosec")
        .expect("gosec options");
    assert_eq!(opts.includes, vec!["G501".to_string()]);
    assert_eq!(opts.excludes, vec!["G103".to_string()]);
}

/// A list item written as a bare `-` is YAML null, and it used to take the
/// whole `linters.settings.gosec` block down with it.
///
/// `string_or_seq` deserialised into `Vec<String>`, so the untagged enum
/// matched neither variant; `parse_settings` reports that and falls back to the
/// linter's defaults — meaning *every* excluded rule came back. cosmos-sdk
/// v0.55.0 has exactly one such entry in its `gosec.excludes`, which is why
/// guff reported G404 across the repo while golangci-lint reported nothing.
/// mapstructure's `WeaklyTypedInput` turns the null into `""`, an id no rule
/// carries, so the entry is inert on both sides.
#[test]
fn parse_v2_gosec_excludes_tolerates_a_null_item() {
    let contents = fs::read_to_string(testdata_config("v2_gosec_null_exclude.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(
        settings.gosec.excludes,
        vec!["G101".to_string(), String::new(), "G404".to_string()]
    );
    // The point of the regression: the rest of the block survives.
    assert_eq!(settings.gosec.confidence, "medium");
    // A key with nothing under it is an empty list, not a parse failure.
    assert!(settings.gosec.includes.is_empty());
}

#[test]
fn parse_v2_gosec_severity_and_g101_config() {
    let contents = fs::read_to_string(testdata_config("v2_gosec_severity_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.gosec.severity, "medium");
    assert_eq!(settings.gosec.confidence, "medium");
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::GosecOptions>("gosec")
        .expect("gosec options");
    assert_eq!(opts.severity, "medium");
    assert_eq!(opts.confidence, "medium");
    // Upstream reads the numeric G101 knobs as strings; quoted YAML must parse.
    assert_eq!(opts.g101.pattern, "(?i)example");
    assert!(opts.g101.ignore_entropy);
    assert!((opts.g101.entropy_threshold - 60.0).abs() < f64::EPSILON);
    assert!((opts.g101.per_char_threshold - 2.5).abs() < f64::EPSILON);
    assert_eq!(opts.g101.truncate, 32);
    assert_eq!(opts.g101.min_entropy_length, 4);
}

#[test]
fn gosec_g101_config_absent_keeps_upstream_defaults() {
    let contents = fs::read_to_string(testdata_config("v2_gosec_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    let opts = settings.gosec.to_guff_gosec();
    assert_eq!(opts.severity, "");
    assert_eq!(opts.confidence, "");
    assert_eq!(opts.g101, guff_style::G101Options::default());
}

#[test]
fn parse_v2_gocritic_per_check_settings() {
    let contents = fs::read_to_string(testdata_config("v2_gocritic_check_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    let opts = settings.gocritic.to_guff_gocritic();
    assert_eq!(opts.check_settings.too_many_results_max, 10);
    assert_eq!(opts.check_settings.if_else_chain_min_threshold, 4);
    assert!(opts.check_settings.unnamed_result_check_exported);
}

#[test]
fn gocritic_without_settings_keeps_go_critic_defaults() {
    let settings = LinterSettings::from_yaml(&serde_yaml::Value::Null);
    let opts = settings.gocritic.to_guff_gocritic();
    assert_eq!(
        opts.check_settings,
        guff_style::GocriticCheckSettings::default()
    );
    assert_eq!(opts.check_settings.too_many_results_max, 5);
    assert_eq!(opts.check_settings.if_else_chain_min_threshold, 2);
    assert!(!opts.check_settings.unnamed_result_check_exported);
}

#[test]
fn scalar_string_list_does_not_discard_the_whole_settings_block() {
    // golangci-lint decodes with mapstructure's WeaklyTypedInput, so a bare
    // string is a one-element list. Rejecting it used to drop every sibling
    // key too — `ignore-calls: false` silently reverted to the default `true`.
    let contents = fs::read_to_string(testdata_config("v2_goconst_scalar_ignore.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.goconst.ignore_string_values, vec!["foo.+".to_string()]);
    assert_eq!(settings.goconst.ignore_calls, Some(false));
    let opts = settings.goconst.to_guff_goconst();
    // `ignore-calls: false` with the default `exclude-types: [Call]` empties
    // the list: calls are counted.
    assert!(opts.exclude_types.is_empty());
    assert_eq!(opts.ignore_strings, vec!["foo.+".to_string()]);
}

#[test]
fn parse_v2_thelper_settings() {
    let contents = fs::read_to_string(testdata_config("v2_thelper_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.thelper.test.begin, Some(false));
    assert_eq!(settings.thelper.test.first, Some(false));
    assert_eq!(settings.thelper.test.name, Some(true));
    assert_eq!(settings.thelper.tb.name, Some(false));
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::ThelperOptions>("thelper")
        .expect("thelper options");
    assert!(!opts.test.begin);
    assert!(!opts.test.first);
    assert!(opts.test.name);
    assert!(!opts.tb.name);
    // Unspecified fuzz.name → default true.
    assert!(opts.fuzz.name);
}

#[test]
fn parse_v2_iface_settings() {
    let contents = fs::read_to_string(testdata_config("v2_iface_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(
        settings.iface.enable,
        vec!["identical".to_string(), "unused".to_string()]
    );
    assert_eq!(
        settings.iface.settings.unused.exclude,
        vec!["example.com/skip".to_string()]
    );
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::IfaceOptions>("iface")
        .expect("iface options");
    assert_eq!(
        opts.enable,
        vec!["identical".to_string(), "unused".to_string()]
    );
    assert_eq!(opts.unused_exclude, "example.com/skip");
    // golangci joins a list into the comma-separated flag; the analyzer trims.
    assert_eq!(opts.unusedmethod_exclude, "example.com/a, example.com/b");
}

#[test]
fn parse_v2_bidichk_settings() {
    let contents = fs::read_to_string(testdata_config("v2_bidichk_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(settings.bidichk.left_to_right_override);
    assert!(!settings.bidichk.right_to_left_override);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::BidichkOptions>("bidichk")
        .expect("bidichk options");
    assert_eq!(opts.disallowed_runes, vec!["LEFT-TO-RIGHT-OVERRIDE"]);
}

#[test]
fn parse_v2_importas_settings() {
    let contents = fs::read_to_string(testdata_config("v2_importas_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(settings.importas.no_unaliased);
    assert!(settings.importas.no_extra_aliases);
    assert_eq!(settings.importas.alias.len(), 2);
    assert_eq!(settings.importas.alias[0].pkg, "fmt");
    assert_eq!(settings.importas.alias[0].alias, "fmtpkg");
    assert_eq!(settings.importas.alias[1].pkg, r"net/(\w+)");
    assert_eq!(settings.importas.alias[1].alias, "$1pkg");
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_import::ImportasOptions>("importas")
        .expect("importas options");
    assert!(opts.no_unaliased);
    assert!(opts.no_extra_aliases);
    assert_eq!(opts.alias.len(), 2);
    assert_eq!(opts.alias[0].pkg, "fmt");
}

#[test]
fn parse_v2_godoclint_settings() {
    let contents = fs::read_to_string(testdata_config("v2_godoclint_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.godoclint.default_set.as_deref(), Some("none"));
    assert_eq!(
        settings.godoclint.enable,
        vec!["pkg-doc".to_string(), "start-with-name".to_string()]
    );
    assert_eq!(
        settings.godoclint.disable,
        vec!["start-with-name".to_string()]
    );
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_comment::GodoclintOptions>("godoclint")
        .expect("godoclint options");
    assert_eq!(opts.default, "none");
    assert_eq!(opts.enable, vec!["pkg-doc", "start-with-name"]);
    assert_eq!(opts.disable, vec!["start-with-name"]);
    let rules = opts.effective_rules();
    assert!(rules.contains("pkg-doc"));
    assert!(!rules.contains("start-with-name"));
}

/// `godoclint.options` is a three-key sub-table, and an *absent* key is not
/// `false` — upstream layers the plain config over its own `default.yaml` with
/// `transferIfNotNil`. This config sets `require-doc.ignore-exported` and
/// leaves `ignore-unexported` alone, so the latter must come back as the
/// upstream default `true` rather than the Rust zero value.
#[test]
fn parse_v2_godoclint_options() {
    let contents = fs::read_to_string(testdata_config("v2_godoclint_options.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.godoclint.options.max_len.length, Some(100));
    assert_eq!(
        settings.godoclint.options.require_doc.ignore_exported,
        Some(true)
    );
    assert_eq!(settings.godoclint.options.require_doc.ignore_unexported, None);
    assert_eq!(
        settings.godoclint.options.start_with_name.include_unexported,
        Some(true)
    );

    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_comment::GodoclintOptions>("godoclint")
        .expect("godoclint options");
    assert_eq!(opts.max_len_length, 100);
    assert!(opts.require_doc_ignore_exported);
    assert!(
        opts.require_doc_ignore_unexported,
        "an unset option keeps default.yaml's value, which is true here"
    );
    assert!(opts.start_with_name_include_unexported);
}

/// With no `options` block at all every field is the upstream default.
#[test]
fn godoclint_options_absent_keeps_upstream_defaults() {
    let contents = fs::read_to_string(testdata_config("v2_godoclint_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_comment::GodoclintOptions>("godoclint")
        .expect("godoclint options");
    assert_eq!(opts.max_len_length, 77);
    assert!(!opts.require_doc_ignore_exported);
    assert!(opts.require_doc_ignore_unexported);
    assert!(!opts.start_with_name_include_unexported);
}

#[test]
fn parse_v2_unqueryvet_settings() {
    let contents = fs::read_to_string(testdata_config("v2_unqueryvet_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(!settings.unqueryvet.check_aliased_wildcard);
    assert!(settings.unqueryvet.check_subqueries);
    assert_eq!(
        settings.unqueryvet.allowed_patterns,
        vec!["(?i)SELECT \\* FROM temp_.*".to_string()]
    );
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::UnqueryvetOptions>("unqueryvet")
        .expect("unqueryvet options");
    assert!(!opts.check_aliased_wildcard);
    assert!(opts.check_subqueries);
    assert!(opts.check_sql_builders);
    // The libraries the config does not name stay on.
    let builders = guff_style::UnqueryvetSqlBuilders { gorm: false, ..Default::default() };
    assert_eq!(opts.sql_builders, builders);
    assert_eq!(
        opts.allowed_patterns,
        vec!["(?i)SELECT \\* FROM temp_.*".to_string()]
    );
}

#[test]
fn parse_v2_promlinter_settings() {
    let contents = fs::read_to_string(testdata_config("v2_promlinter_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(settings.promlinter.strict);
    assert_eq!(
        settings.promlinter.disabled_linters,
        vec!["Help".to_string(), "Counter".to_string()]
    );
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::PromlinterOptions>("promlinter")
        .expect("promlinter options");
    assert!(opts.strict);
    assert_eq!(
        opts.disabled_linters,
        vec!["Help".to_string(), "Counter".to_string()]
    );
}

#[test]
fn parse_v2_ginkgolinter_settings() {
    let contents = fs::read_to_string(testdata_config("v2_ginkgolinter_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert!(settings.ginkgolinter.suppress_len_assertion);
    assert!(settings.ginkgolinter.allow_havelen_zero);
    assert!(settings.ginkgolinter.forbid_focus_container);
    assert!(settings.ginkgolinter.force_expect_to);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::GinkgolinterOptions>("ginkgolinter")
        .expect("ginkgolinter options");
    assert!(opts.suppress_len_assertion);
    assert!(opts.allow_havelen_zero);
    assert!(opts.forbid_focus_container);
    assert!(opts.force_expect_to);
}

#[test]
fn parse_v2_wsl_v5_settings() {
    let contents = fs::read_to_string(testdata_config("v2_wsl_v5_settings.yml")).unwrap();
    let cfg = parse_config_str(&contents).unwrap();
    let settings = LinterSettings::from_yaml(cfg.linter_settings_raw());
    assert_eq!(settings.wsl_v5.branch_max_lines, Some(4));
    assert_eq!(settings.wsl_v5.cuddle_max_statements, Some(2));
    assert_eq!(settings.wsl_v5.disable, vec!["err".to_string()]);
    let bag = settings.to_bag();
    let opts = bag
        .get::<guff_style::WslV5Options>("wsl_v5")
        .expect("wsl_v5 options");
    assert_eq!(opts.branch_max_lines, 4);
    assert_eq!(opts.cuddle_max_statements, 2);
    assert!(!opts.checks.contains(&guff_style::WslV5Check::Err));
    assert!(opts.checks.contains(&guff_style::WslV5Check::If));
}

/// Every key of golangci-lint 2.16.0's `WSLv4Settings` reaches the analyzer,
/// and the lists are decoded over their defaults element by element: a null
/// keeps the default's, and so does everything past the end of a shorter list.
/// Measured on golangci-lint 2.16.0.
#[test]
fn lists_are_decoded_over_their_defaults() {
    let bag = |linter: &str, key: &str, value: &str| {
        let yaml = format!("{linter}: {{ {key}: {value} }}");
        LinterSettings::from_yaml(&serde_yaml::from_str(&yaml).unwrap()).to_bag()
    };
    let dec_order = |v: &str| {
        let bag = bag("decorder", "dec-order", v);
        bag.get::<guff_style::DecorderOptions>("decorder").unwrap().dec_order.join("|")
    };
    for (value, want) in [
        ("[]", "type|const|var|func"),
        ("''", "type|const|var|func"),
        ("~", "type|const|var|func"),
        ("[~]", "type|const|var|func"),
        ("[func]", "func|const|var|func"),
        ("func", "func|const|var|func"),
        ("'func,var'", "func|var|var|func"),
        ("[~, '']", "type||var|func"),
        ("[~, ~, ~, ~, ~]", "type|const|var|func|"),
    ] {
        assert_eq!(dec_order(value), want, "{value}");
    }

    let allowed = |v: &str| {
        let bag = bag("testpackage", "allow-packages", v);
        bag.get::<guff_style::TestpackageOptions>("testpackage").unwrap().allow_packages.join("|")
    };
    for (value, want) in
        [("[]", "main"), ("[~, x]", "main|x"), ("[x]", "x"), ("['x,y']", "x|y"), ("['']", "")]
    {
        assert_eq!(allowed(value), want, "{value}");
    }

    let mode = |v: &str| {
        let bag = bag("predeclared", "mode", v);
        bag.get::<guff_style::PredeclaredOptions>("predeclared").unwrap().mode.clone()
    };
    for (value, want) in [("[]", "s"), ("[declare]", "d"), ("[~, declare]", "sd")] {
        assert_eq!(mode(value), want, "{value}");
    }
}

#[test]
fn wsl_settings_reach_the_analyzer_over_their_defaults() {
    let options = |keys: &str| {
        let yaml = format!("version: \"2\"\nlinters:\n  settings:\n    wsl: {{{keys}}}\n");
        let cfg = parse_config_str(&yaml).unwrap();
        LinterSettings::from_yaml(cfg.linter_settings_raw())
            .to_bag()
            .get::<guff_style::WslOptions>("wsl")
            .expect("wsl options")
            .clone()
    };
    let default = options("");
    assert!(default.strict_append && default.allow_assign_and_call && default.allow_multiline_assign);
    assert_eq!(default.error_variable_names, ["err"]);

    let all = options(
        "strict-append: false, allow-assign-and-call: false, allow-assign-and-anything: true, \
         allow-multiline-assign: false, force-case-trailing-whitespace: \"3\", \
         allow-trailing-comment: true, allow-separated-leading-comment: true, \
         allow-cuddle-declarations: true, allow-cuddle-used-in-block: true, \
         force-err-cuddling: true, force-short-decl-cuddling: true",
    );
    assert!(!all.strict_append && !all.allow_assign_and_call && !all.allow_multiline_assign);
    assert!(all.allow_assign_and_anything && all.allow_trailing_comment);
    assert!(all.allow_separated_leading_comment && all.allow_cuddle_declarations);
    assert!(all.allow_cuddle_used_in_block && all.force_err_cuddling);
    assert!(all.force_short_decl_cuddling);
    assert_eq!(all.force_case_trailing_whitespace, 3);

    for (list, want) in [
        ("[]", &["Lock", "RLock"][..]),
        ("~", &["Lock", "RLock"]),
        ("\"\"", &["Lock", "RLock"]),
        ("[~]", &["Lock", "RLock"]),
        ("[Foo]", &["Foo", "RLock"]),
        ("[Foo, ~]", &["Foo", "RLock"]),
        ("[~, Foo]", &["Lock", "Foo"]),
        ("[~, ~, ~]", &["Lock", "RLock", ""]),
        ("\"A,B,C\"", &["A", "B", "C"]),
    ] {
        let got = options(&format!("allow-cuddle-with-calls: {list}")).allow_cuddle_with_calls;
        assert_eq!(got, want, "{list}");
    }
}

/// `exhaustruct_v5` has an analyzer of its own: every key golangci-lint's
/// `exhaustruct.NewV5` maps reaches its options, and none of them touches v4's.
#[test]
fn exhaustruct_v5_settings_reach_their_own_analyzer() {
    let yaml = r#"
version: "2"
linters:
  settings:
    exhaustruct:
      allow-empty: false
    exhaustruct_v5:
      enforce-patterns: ['.*\.Enforced', '.*\.T#F']
      ignore-patterns: ['.*\.Ignored']
      optional-patterns: ['.*\.Opt']
      allow-empty: true
      allow-empty-patterns: ['.*\.Empty']
      allow-empty-returns: true
      allow-empty-declarations: true
      allow-empty-blank-assignments: true
      explicit-mode: true
"#;
    let s = LinterSettings::from_yaml(parse_config_str(yaml).unwrap().linter_settings_raw());
    assert_eq!(s.exhaustruct.allow_empty, Some(false), "v4 keeps its own key");
    let o = s.exhaustruct_v5.to_guff_exhaustruct_v5();
    assert_eq!(o.enforce_patterns, vec![r".*\.Enforced", r".*\.T#F"]);
    assert_eq!(o.ignore_patterns, vec![r".*\.Ignored"]);
    assert_eq!(o.optional_patterns, vec![r".*\.Opt"]);
    assert_eq!(o.allow_empty_patterns, vec![r".*\.Empty"]);
    assert!(o.allow_empty);
    assert!(o.allow_empty_returns);
    assert!(o.allow_empty_declarations);
    assert!(o.allow_empty_blank_assignments);
    assert!(o.explicit_mode);
}

/// nilnil's three keys, which serde used to drop. golangci-lint copies
/// `detect-opposite` always, `only-two` only when set and `checked-types`
/// only when non-empty, joining the list with `,` for the flag's `Set`.
#[test]
fn nilnil_settings_reach_the_analyzer() {
    use guff_gostaticanalysis::{NilnilCheckedType as T, NilnilOptions};
    let opts = |body: &str| -> NilnilOptions {
        let yaml = format!("version: \"2\"\nlinters:\n  settings:\n    nilnil:\n{body}");
        LinterSettings::from_yaml(parse_config_str(&yaml).unwrap().linter_settings_raw())
            .nilnil
            .to_guff_nilnil()
    };
    let d = opts("      {}\n");
    assert!(d.only_two && !d.detect_opposite && d.config_error.is_none());
    assert!(T::ALL.iter().all(|&t| d.checked_types.contains(t)));

    let o = opts("      only-two: false\n      detect-opposite: true\n      checked-types: [ptr, uintptr]\n");
    assert!(!o.only_two && o.detect_opposite);
    for t in T::ALL {
        assert_eq!(o.checked_types.contains(t), matches!(t, T::Ptr | T::Uintptr), "{t:?}");
    }
    // One string, a comma list inside a list, and empty fields all split the
    // way `checkedTypes.Set` does.
    for body in [
        "      checked-types: \"chan,map\"\n",
        "      checked-types: [\"chan,map\"]\n",
        "      checked-types: [\",chan,\", map]\n",
    ] {
        let o = opts(body);
        for t in T::ALL {
            assert_eq!(o.checked_types.contains(t), matches!(t, T::Chan | T::Map), "{body}{t:?}");
        }
    }
    // No names at all keeps the default set.
    for body in ["      checked-types: []\n", "      checked-types: [\",\"]\n"] {
        let o = opts(body);
        assert!(T::ALL.iter().all(|&t| o.checked_types.contains(t)), "{body}");
        assert!(o.config_error.is_none(), "{body}");
    }
    // A scalar is split on `,` by golangci-lint's decode hook, a list item
    // is not: only the rendered value tells them apart.
    let one = opts("      checked-types: \"ptr,bogus\"\n");
    assert!(one.config_error.as_deref().unwrap().contains("with value [\"ptr\" \"bogus\"]"));
    let item = opts("      checked-types: [\"ptr,bogus\"]\n");
    assert!(item.config_error.as_deref().unwrap().contains("with value [\"ptr,bogus\"]"));
    let bad = opts("      checked-types: [ptr, bogus]\n");
    assert_eq!(
        bad.config_error.as_deref(),
        Some(
            "failed to configure analyzer nilnil: failed to set analyzer setting \
             \"checked-types\" with value [\"ptr\" \"bogus\"]: unknown checked type name \
             \"bogus\" (see help)"
        )
    );
}

/// ineffassign's `check-escaping-errors`, which serde used to drop.
/// golangci-lint passes it to the analyzer's flag of the same name.
#[test]
fn ineffassign_check_escaping_errors_reaches_the_analyzer() {
    let opts = |body: &str| -> guff_ineffassign::Options {
        let yaml = format!("version: \"2\"\nlinters:\n  settings:\n    ineffassign:\n{body}");
        LinterSettings::from_yaml(parse_config_str(&yaml).unwrap().linter_settings_raw())
            .ineffassign
            .to_guff_ineffassign()
    };
    assert!(!opts("      {}\n").check_escaping_errors);
    assert!(opts("      check-escaping-errors: true\n").check_escaping_errors);
    assert!(!opts("      check-escaping-errors: false\n").check_escaping_errors);
}

/// protogetter's four settings, which serde used to drop. golangci-lint copies
/// them into protogetter's `Config`; a scalar list is split on `,` first, even
/// inside a gobwas brace (`{brace,curly}` becomes two patterns, as measured
/// with golangci-lint v2.15.0). `skip-any-generated` is read but not passed
/// on: protogetter resets it when it declares its flags.
#[test]
fn protogetter_settings_reach_the_analyzer() {
    let settings = |body: &str| {
        let yaml = format!("version: \"2\"\nlinters:\n  settings:\n    protogetter:\n{body}");
        LinterSettings::from_yaml(parse_config_str(&yaml).unwrap().linter_settings_raw()).protogetter
    };
    let defaults = settings("      {}\n").to_guff_protogetter();
    assert_eq!(defaults, guff_style::ProtogetterOptions::default());

    let s = settings(
        "      skip-generated-by: [\"mygen\", \" \"]\n      skip-files: [\"*.pb.go\", \"{a,b}.go\"]\n      \
         skip-any-generated: true\n      replace-first-arg-in-append: true\n",
    );
    assert!(s.skip_any_generated);
    let o = s.to_guff_protogetter();
    assert_eq!(o.skip_generated_by, vec!["mygen", " "]);
    assert_eq!(o.skip_files, vec!["*.pb.go", "{a,b}.go"]);
    assert!(o.replace_first_arg_in_append);

    let o = settings("      skip-generated-by: \"mygen\"\n      skip-files: \"skip_*.go,{brace,curly}s.go\"\n")
        .to_guff_protogetter();
    assert_eq!(o.skip_generated_by, vec!["mygen"]);
    assert_eq!(o.skip_files, vec!["skip_*.go", "{brace", "curly}s.go"]);
}
