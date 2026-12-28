//! Module plugins declared under `linters.settings.custom`.
//!
//! The stock `guff` has no plugin, so this test is also a guff that has some:
//! run with `GUFF_WITH_PLUGINS` set it is the CLI, as the `main` that
//! `guff custom` generates would be, and otherwise it runs the cases against
//! itself.
//!
//! Every expectation is what golangci-lint 2.16.0, built by
//! `golangci-lint custom` with the same plugins, answers for the same config
//! and arguments. Where only Go could load the plugin (`type: goplugin`) it is
//! the answer of the released binary.

use std::fs;
use std::process::{Command, ExitCode, Stdio};
use std::sync::OnceLock;

use guff_plugin::{AnalysisResult, Analyzer, LinterPlugin, LoadMode, Pass, PluginError, RunError};
use serde_yaml::Value;

/// A plugin that reports the `package` clause of every file.
macro_rules! plugin {
    ($module:ident, $name:literal, $mode:expr) => {
        mod $module {
            use super::*;

            struct Plugin;

            impl LinterPlugin for Plugin {
                fn build_analyzers(&self) -> Result<Vec<&'static Analyzer>, PluginError> {
                    static ANALYZER: OnceLock<Analyzer> = OnceLock::new();
                    Ok(vec![ANALYZER.get_or_init(|| Analyzer {
                        name: $name,
                        doc: "reports the package",
                        url: "",
                        run,
                        run_despite_errors: false,
                        requires: vec![],
                        fact_types: vec![],
                    })])
                }

                fn load_mode(&self) -> LoadMode {
                    $mode
                }
            }

            fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
                // Written `greetingText` in the config.
                let greeting = pass
                    .settings::<Value>($name)
                    .and_then(|s| s.get("greetingtext")?.as_str().map(|s| format!(": {s}")))
                    .unwrap_or_default();
                for file in pass.files() {
                    pass.reportf(file.package.0 as u32, format!("{} ran{greeting}", $name));
                }
                Ok(None)
            }

            guff_plugin::register!($name, |_| Ok(Box::new(Plugin)));
        }
    };
}

plugin!(syn, "syn", LoadMode::Syntax);
plugin!(typ, "typ", LoadMode::TypesInfo);
plugin!(odd, "odd", LoadMode::default());
plugin!(caps, "caps", LoadMode::Syntax);
plugin!(undeclared, "undeclared", LoadMode::Syntax);
// Named like a linter outside `standard`, one inside, and a formatter.
plugin!(dogsled, "dogsled", LoadMode::Syntax);
plugin!(errcheck, "errcheck", LoadMode::TypesInfo);
// An alias `enable` and `//nolint` rewrite, and a linter without analyzers.
plugin!(vet, "vet", LoadMode::Syntax);
plugin!(nolintlint, "nolintlint", LoadMode::Syntax);
plugin!(gofmt, "gofmt", LoadMode::Syntax);

/// Two analyzers, neither named like the plugin.
struct Multi;

impl LinterPlugin for Multi {
    fn build_analyzers(&self) -> Result<Vec<&'static Analyzer>, PluginError> {
        static ANALYZERS: OnceLock<[Analyzer; 2]> = OnceLock::new();
        fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
            for file in pass.files() {
                pass.reportf(file.package.0 as u32, "hello");
            }
            Ok(None)
        }
        let analyzers = ANALYZERS.get_or_init(|| {
            ["first", "second"].map(|name| Analyzer {
                name,
                doc: "says hello",
                url: "",
                run,
                run_despite_errors: false,
                requires: vec![],
                fact_types: vec![],
            })
        });
        Ok(analyzers.iter().collect())
    }
}

guff_plugin::register!("multi", |_| Ok(Box::new(Multi)));

struct BuildFails;

impl LinterPlugin for BuildFails {
    fn build_analyzers(&self) -> Result<Vec<&'static Analyzer>, PluginError> {
        Err("no analyzers today".into())
    }
}

guff_plugin::register!("newfail", |_| Err("bad settings".into()));
guff_plugin::register!("buildfail", |_| Ok(Box::new(BuildFails)));

const CHILD: &str = "GUFF_WITH_PLUGINS";

fn main() -> ExitCode {
    if std::env::var_os(CHILD).is_some() {
        return guff_lint::cli::main();
    }
    declared_plugins_are_standard_linters();
    findings_name_the_analyzer_and_belong_to_the_plugin();
    a_plugin_replaces_the_linter_it_is_named_like();
    nolint_knows_the_declared_plugins();
    names_and_types_are_read_as_viper_leaves_them();
    what_cannot_be_built_ends_the_process();
    settings_reach_the_plugin_in_lower_case();
    the_listing_shows_groups_and_speed();
    a_syntax_plugin_runs_on_code_that_does_not_type_check();
    println!("module plugins: ok");
    ExitCode::SUCCESS
}

struct Module(tempfile::TempDir);

impl Module {
    /// `linters` is the body of the `linters` section.
    fn new(linters: &str) -> Self {
        // `os.Remove` is errcheck's.
        Self::with_source(linters, "package m\n\nimport \"os\"\n\nfunc F() { os.Remove(\"x\") }\n")
    }

    fn with_source(linters: &str, source: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
        fs::write(dir.path().join("a.go"), source).unwrap();
        let config = format!("version: \"2\"\nlinters:\n{linters}");
        fs::write(dir.path().join(".golangci.yml"), config).unwrap();
        Self(dir)
    }

    fn guff(&self, args: &[&str]) -> (i32, String, String) {
        let output = Command::new(std::env::current_exe().unwrap())
            .args(args)
            .current_dir(self.0.path())
            .env(CHILD, "1")
            .env("HOME", self.0.path())
            .env("GUFF_CACHE", self.0.path().join("cache"))
            .env_remove("PWD")
            .env_remove("GOFLAGS")
            .env_remove("GOWORK")
            .stdin(Stdio::null())
            .output()
            .expect("spawn itself");
        let text = |b| String::from_utf8(b).unwrap();
        (output.status.code().unwrap(), text(output.stdout), text(output.stderr))
    }

    /// `(linter, text)` of every finding of `run` with `args`.
    #[track_caller]
    fn findings(&self, args: &[&str]) -> Vec<(String, String)> {
        let args = [&["run", "--no-cache", "--uniq-by-line=false", "--show-stats=false", "--out-format=json"], args];
        let (code, stdout, stderr) = self.guff(&args.concat());
        assert!(code == 0 || code == 1, "{code}: {stderr}");
        let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();
        let issues = json["Issues"].as_array().into_iter().flatten();
        let field = |issue: &serde_json::Value, key: &str| issue[key].as_str().unwrap().to_string();
        issues.map(|i| (field(i, "FromLinter"), field(i, "Text"))).collect()
    }

    /// The linters with a finding, sorted. A plugin's own finding is `name!`.
    #[track_caller]
    fn ran(&self, args: &[&str]) -> String {
        let findings = self.findings(args);
        let mut ran: Vec<String> = findings
            .into_iter()
            .map(|(linter, text)| if text == format!("{linter} ran") { linter + "!" } else { linter })
            .collect();
        ran.sort();
        ran.dedup();
        ran.join(" ")
    }
}

/// The `settings.custom` block with these entries.
fn custom(entries: &[&str]) -> String {
    let entries: String = entries.iter().map(|e| format!("      {e}\n")).collect();
    format!("  settings:\n    custom:\n{entries}")
}

const SYN: &str = "syn: {type: module}";
const TYP: &str = "typ: {type: module}";

fn declared_plugins_are_standard_linters() {
    for (selection, args, want) in [
        ("", &[][..], "errcheck syn! typ!"),
        ("  default: standard\n", &[], "errcheck syn! typ!"),
        ("  default: all\n  disable: [paralleltest]\n", &["--enable-only=syn,errcheck"], "errcheck syn!"),
        ("  default: none\n", &["-Etyp"], "typ!"),
        ("  default: none\n  enable: [syn]\n", &[], "syn!"),
        ("  default: fast\n", &[], "syn!"),
        ("  default: fast\n  enable: [typ]\n", &[], "syn! typ!"),
        ("  fast-only: true\n", &[], "syn!"),
        ("  enable: [typ]\n  fast-only: true\n", &[], "syn!"),
        ("  disable: [syn]\n", &[], "errcheck typ!"),
        ("  enable: [syn]\n  disable: [syn]\n", &[], "errcheck typ!"),
        ("", &["-Dsyn"], "errcheck typ!"),
        ("", &["--default=fast"], "syn!"),
        ("", &["--fast-only"], "syn!"),
        ("", &["--enable-only=syn"], "syn!"),
    ] {
        let module = Module::new(&format!("{selection}{}", custom(&[SYN, TYP])));
        assert_eq!(module.ran(args), want, "{selection:?} {args:?}");
    }

    let all = Module::new(&format!("  default: all\n{}", custom(&[SYN, TYP])));
    let ran = all.ran(&[]);
    assert!(ran.contains("syn!") && ran.contains("typ!") && !ran.contains("undeclared"), "{ran}");

    let none = Module::new(&format!("  default: none\n{}", custom(&[SYN])));
    let (code, _, stderr) = none.guff(&["run"]);
    assert_ne!(code, 0);
    assert!(stderr.contains("no linters enabled"), "{stderr}");

    // The binary has the plugin, but no config declares it.
    let undeclared = Module::new("  enable: [undeclared]\n");
    assert_refused(&undeclared, "unknown linters: 'undeclared', run");
    assert_eq!(Module::new("  default: standard\n").ran(&[]), "errcheck");
}

fn a_plugin_replaces_the_linter_it_is_named_like() {
    let errcheck = custom(&["errcheck: {type: module}"]);
    assert_eq!(Module::new(&errcheck).ran(&[]), "errcheck!");
    assert_eq!(Module::new(&format!("  disable: [errcheck]\n{errcheck}")).ran(&[]), "");
    assert_eq!(Module::new(&format!("  default: fast\n{errcheck}")).ran(&[]), "");
    let dogsled = custom(&["dogsled: {type: module}"]);
    assert_eq!(Module::new(&dogsled).ran(&[]), "dogsled! errcheck");
    let vet = custom(&["vet: {type: module}"]);
    assert_eq!(Module::new(&format!("  default: none\n  enable: [vet]\n{vet}")).ran(&[]), "vet!");
    assert_eq!(Module::new(&custom(&["nolintlint: {type: module}"])).ran(&[]), "errcheck nolintlint!");
    // A formatter's name is not selected by any group.
    assert_eq!(Module::new(&custom(&["gofmt: {type: module}"])).ran(&[]), "errcheck");
}

fn findings_name_the_analyzer_and_belong_to_the_plugin() {
    let linters = format!("  default: none\n  enable: [multi]\n{}", custom(&["multi: {type: module}"]));
    let mut findings = Module::new(&linters).findings(&[]);
    findings.sort();
    let multi = |text: &str| ("multi".to_string(), text.to_string());
    assert_eq!(findings, [multi("first: hello"), multi("second: hello")]);
    let excluded = format!("{linters}  exclusions: {{rules: [{{linters: [multi], text: '^first: '}}]}}\n");
    assert_eq!(Module::new(&excluded).findings(&[]), [multi("second: hello")]);
}

fn nolint_knows_the_declared_plugins() {
    let entries = custom(&[SYN, "vet: {type: module}"]);
    let linters = format!("  default: none\n  enable: [syn, vet, nolintlint]\n{entries}");
    let run = |directive: &str| {
        let module = Module::with_source(&linters, &format!("//nolint:{directive} // why\npackage m\n"));
        let (_, _, stderr) = module.guff(&["run", "--no-cache"]);
        (module.ran(&[]), stderr.lines().find(|l| l.contains("unknown linters")).map(str::to_string))
    };
    assert_eq!(run("syn,vet"), (String::new(), None));
    assert_eq!(run("vet"), ("syn!".into(), None));
    let (ran, warning) = run("syn,undeclared");
    assert_eq!(ran, "vet!");
    assert!(warning.is_some_and(|w| w.ends_with("undeclared")));
}

fn names_and_types_are_read_as_viper_leaves_them() {
    for (entry, want) in [
        ("Caps: {type: module}", "caps! errcheck"),
        ("CAPS: {TYPE: module, Description: d}", "caps! errcheck"),
        // `path` next to `module` is let through.
        ("syn: {type: module, path: x.so}", "errcheck syn!"),
        // Neither builder knows these types, so nothing is declared.
        ("syn: {type: weird}", "errcheck"),
        ("syn: {type: Module, path: x.so}", "errcheck"),
        // viper drops what has no value in it.
        ("syn:", "errcheck"),
        ("syn: {}", "errcheck"),
        ("syn: {type: }", "errcheck"),
        ("syn: {settings: {}}", "errcheck"),
    ] {
        assert_eq!(Module::new(&custom(&[entry])).ran(&[]), want, "{entry}");
    }
    let caps = |name: &str| Module::new(&format!("  default: none\n  enable: [{name}]\n{}", custom(&["Caps: {type: module}"])));
    assert_eq!(caps("caps").ran(&[]), "caps!");
    assert_refused(&caps("Caps"), "unknown linters: 'Caps', run");
    let weird = format!("  enable: [syn]\n{}", custom(&["syn: {type: weird, path: x.so}"]));
    assert_refused(&Module::new(&weird), "unknown linters: 'syn', run");
}

/// `run` and `linters` both exit 3 with `reason`.
#[track_caller]
fn assert_refused(module: &Module, reason: &str) {
    for command in ["run", "linters"] {
        let (code, stdout, stderr) = module.guff(&[command]);
        assert_eq!((code, stdout.as_str()), (3, ""), "{command}: {stderr}");
        assert!(stderr.starts_with(&format!("guff: {reason}")), "{command}: {stderr}");
    }
}

fn what_cannot_be_built_ends_the_process() {
    for (selection, entries, reason) in [
        ("", &["newfail: {type: module}"][..], "plugin(newfail): newPlugin bad settings"),
        ("  disable: [newfail]\n", &["newfail: {type: module}"], "plugin(newfail): newPlugin bad settings"),
        ("  enable: [nosuch]\n", &["newfail: {type: module}"], "plugin(newfail): newPlugin bad settings"),
        ("", &["buildfail: {type: module}"], "plugin(buildfail): BuildAnalyzers no analyzers today"),
        ("", &["nosuch: {type: module}"], "plugin(nosuch): plugin \"nosuch\" not found"),
        ("", &["syn: {type: goplugin, path: x.so}"], GO_PLUGIN),
        ("  disable: [syn]\n", &["syn: {path: x.so}"], GO_PLUGIN),
        ("", &["syn: {description: d}"], "unable to load custom analyzer \"syn\": , plugin: not implemented"),
        // Module plugins are built first.
        ("", &["syn: {type: goplugin, path: x.so}", "zzz: {type: module}"], "plugin(zzz): plugin \"zzz\" not found"),
    ] {
        let module = Module::new(&format!("{selection}{}", custom(entries)));
        assert_refused(&module, &format!("build linters: {reason}\n"));
    }
}

const GO_PLUGIN: &str = "unable to load custom analyzer \"syn\": x.so, plugin: not implemented";

/// viper's doing: Go's decoders do not notice, a plugin's serde struct does.
fn settings_reach_the_plugin_in_lower_case() {
    let module = Module::new(&custom(&["Caps: {type: module, settings: {greetingText: Hi}}"]));
    let findings = module.findings(&["--enable-only=caps"]);
    assert_eq!(findings, [("caps".to_string(), "caps ran: Hi".to_string())]);
}

fn the_listing_shows_groups_and_speed() {
    let module = Module::new(&format!("  disable: [syn]\n{}", custom(&[SYN, TYP, "dogsled: {type: module}"])));
    let (code, stdout, stderr) = module.guff(&["linters", "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let find = |list: &str, name: &str| -> Vec<serde_json::Value> {
        json[list].as_array().unwrap().iter().filter(|l| l["name"] == name).cloned().collect()
    };
    let [syn] = &find("Disabled", "syn")[..] else { panic!("{stdout}") };
    assert_eq!((syn["fast"].as_bool(), syn["groups"].to_string()), (Some(true), r#"["all","fast","standard"]"#.into()));
    let [typ] = &find("Enabled", "typ")[..] else { panic!("{stdout}") };
    assert_eq!((typ["fast"].as_bool(), typ["groups"].to_string()), (Some(false), r#"["all","standard"]"#.into()));
    // The built-in linter and the plugin of the same name are both listed.
    assert_eq!(find("Enabled", "dogsled").len(), 2);
}

/// `LoadModeSyntax` for the whole run: no type error is reported and the
/// plugin still runs.
fn a_syntax_plugin_runs_on_code_that_does_not_type_check() {
    let broken = "package m\n\nvar X int = \"s\"\n";
    let run = |entry: &str| {
        Module::with_source(&format!("  default: none\n  enable: [syn, typ]\n{}", custom(&[SYN, TYP])), broken)
            .ran(&[&format!("--enable-only={entry}")])
    };
    assert_eq!(run("syn"), "syn!");
    assert_eq!(run("typ"), "typecheck");
}
