//! Port of [`github.com/julz/importas`](https://github.com/julz/importas)
//! (golangci-lint wrapper in `pkg/golinters/importas`).
//!
//! Enforces consistent import aliases from `linters.settings.importas`.
//! SuggestedFix rewrites the import line *and* every qualified identifier that
//! denotes it — renaming the alias alone leaves the old name undefined.

use std::sync::OnceLock;

use guff::ast::ImportSpec;
use guff::walk::{self, NodeRef};
use guff_analysis::passes::inspect;
use guff_analysis::{
    AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn, SuggestedFix, TextEdit,
};
use guff_types::arena::ObjectData;
use guff_gostd::regexp::Template;
use regex::{Captures, Regex};

use crate::options::{ImportasAlias, ImportasOptions};

/// `strconv.Unquote(node.Path.Value)` (importas analyzer.go): escapes are
/// decoded, so `f "f\x6dt"` is checked as `fmt`. On error upstream reports
/// "import not quoted" and goes on with `""`; the scanner never hands such a
/// literal to an analyzer, so only the `""` is kept.
fn unquote_import(path: &str) -> String {
    guff_gostd::strconv::unquote(path).unwrap_or_default()
}

struct CompiledRule {
    re: Regex,
    alias: Template,
}

impl CompiledRule {
    fn compile(a: &ImportasAlias) -> Option<Self> {
        let pattern = format!("^{}$", a.pkg);
        Some(Self {
            re: guff_analysis::regex_cache::cached_go_regex(&pattern).ok()?,
            alias: Template::new(&pattern, &a.alias)?,
        })
    }

    /// `Rule.aliasFor`. The match need not be the whole path (`^fmt|os$`), and
    /// an empty one is no alias.
    fn alias_for(&self, path: &str) -> Option<String> {
        let matched = self.re.find(path).filter(|m| !m.is_empty())?;
        let expand = |c: &Captures<'_>| self.alias.expand(|i| c.get(i).map(|m| m.as_str()));
        Some(self.re.replace_all(matched.as_str(), expand).into_owned())
    }
}

fn compile_rules(opts: &ImportasOptions) -> Vec<CompiledRule> {
    opts.alias.iter().filter_map(CompiledRule::compile).collect()
}

fn find_required(rules: &[CompiledRule], path: &str) -> Option<String> {
    // `Config.AliasFor` asks the first rule that matches, and no other.
    rules.iter().find(|rule| rule.re.is_match(path))?.alias_for(path)
}

fn import_pos(imp: &ImportSpec) -> u32 {
    if let Some(n) = &imp.name {
        n.pos().0 as u32
    } else {
        imp.path.value_pos.0 as u32
    }
}

fn import_end(imp: &ImportSpec) -> u32 {
    if imp.end_pos.0 != 0 {
        imp.end_pos.0 as u32
    } else {
        imp.path.end().0 as u32
    }
}

fn import_line_text(path: &str, required: &str) -> String {
    if required.is_empty() {
        format!("\"{path}\"")
    } else {
        format!("{required} \"{path}\"")
    }
}

/// The qualifier that replaces the old one at every use site.
///
/// Upstream falls back to the import path's last segment when the rule only
/// asks for the alias to go. That is an approximation — `gopkg.in/yaml.v3`
/// declares package `yaml`, not `yaml.v3` — but it is the approximation
/// golangci-lint ships, and this tier compares bytes.
fn package_replacement<'a>(import_path: &'a str, required: &'a str, original: &'a str) -> &'a str {
    if !required.is_empty() {
        return required;
    }
    // `strings.Split` never yields an empty slice, so upstream's `original`
    // fallback is unreachable; it is kept for the same reason it is there.
    import_path.rsplit('/').next().unwrap_or(original)
}

/// Every identifier in the package that denotes the package `imp_pos` imports.
///
/// Upstream walks `types.Info.Uses` directly: Go keys that map by `*ast.Ident`,
/// so each entry already carries the position to edit. guff keys it by node id,
/// so the identifiers have to come from a syntax walk and the map answers which
/// object each one denotes.
///
/// The `PkgName`'s own position is what ties a use back to one import spec —
/// two files can both spell it `f` and mean different packages.
fn use_site_edits(pass: &Pass<'_>, imp_pos: u32, replacement: &str) -> Vec<TextEdit> {
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return Vec::new();
    };
    let mut edits = Vec::new();
    for file in pass.files() {
        walk::inspect(NodeRef::File(file), |n| {
            let Some(NodeRef::Ident(id)) = n else {
                return true;
            };
            let Some(obj) = info.uses.get(&id.id).copied() else {
                return true;
            };
            if !matches!(artifacts.objects.get(obj), ObjectData::PkgName(_)) {
                return true;
            }
            if obj.pos(&artifacts.objects) != imp_pos {
                return true;
            }
            let pos = id.pos().0 as u32;
            let mut end = id.end().0 as u32;
            let mut new_text = replacement.to_string();
            if replacement == "." {
                // A dot import carries no qualifier, so the name and the `.`
                // after it both go.
                new_text.clear();
                end += 1;
            }
            edits.push(TextEdit { pos, end, new_text, empty_non_nil: false });
            true
        });
    }
    edits
}

fn visit_import(
    pass: &Pass<'_>,
    opts: &ImportasOptions,
    rules: &[CompiledRule],
    imp: &ImportSpec,
    pending: &mut Vec<Diagnostic>,
) {
    let alias = imp.name.as_ref().map(|n| n.name.as_str()).unwrap_or("");

    if !opts.no_unaliased && alias.is_empty() {
        return;
    }

    if alias == "." {
        return;
    }
    if alias.starts_with('_') {
        return;
    }

    let path = unquote_import(&imp.path.value);
    let path = path.as_str();
    let pos = import_pos(imp);
    let end = import_end(imp);

    if let Some(required) = find_required(rules, path) {
        if required != alias {
            let message = if alias.is_empty() {
                format!(
                    "import {path:?} imported without alias but must be with alias {required:?} according to config"
                )
            } else {
                format!(
                    "import {path:?} imported as {alias:?} but must be {required:?} according to config"
                )
            };
            pending.push(Diagnostic {
                pos,
                end,
                message,
                suggested_fixes: vec![SuggestedFix {
                    message: "Use correct alias".into(),
                    text_edits: {
                        let mut edits = vec![TextEdit {
                            pos,
                            end,
                            new_text: import_line_text(path, &required),
                            empty_non_nil: false,
                        }];
                        edits.extend(use_site_edits(
                            pass,
                            pos,
                            package_replacement(path, &required, alias),
                        ));
                        edits
                    },
                }],
                ..Diagnostic::default()
            });
        }
    } else if opts.no_extra_aliases && !alias.is_empty() {
        pending.push(Diagnostic {
            pos,
            end,
            message: format!("import {path:?} has alias {alias:?} which is not part of config"),
            suggested_fixes: vec![SuggestedFix {
                message: "remove alias".into(),
                text_edits: {
                    let mut edits = vec![TextEdit {
                        pos,
                        end,
                        new_text: import_line_text(path, ""),
                        empty_non_nil: false,
                    }];
                    edits.extend(use_site_edits(pass, pos, package_replacement(path, "", alias)));
                    edits
                },
            }],
            ..Diagnostic::default()
        });
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "importas requires inspect analyzer".to_string())?;

    let opts = pass
        .settings::<ImportasOptions>("importas")
        .cloned()
        .unwrap_or_default();
    let rules = compile_rules(&opts);

    // With no alias rules and both flags off, there is nothing to report
    // (golangci logs a hint but does not fail the run).
    if rules.is_empty() && !opts.no_unaliased && !opts.no_extra_aliases {
        return Ok(None);
    }

    let mut pending = Vec::new();
    for file in pass.files() {
        for imp in &file.imports {
            visit_import(pass, &opts, &rules, imp, &mut pending);
        }
    }

    for diag in pending {
        pass.report(diag);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "importas",
        doc: "Enforces consistent import aliases",
        url: "https://github.com/julz/importas",
        run: run as RunFn,
        run_despite_errors: true,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::ImportasAlias;

    #[test]
    fn regex_capture_alias() {
        let rules = compile_rules(&ImportasOptions {
            alias: vec![ImportasAlias {
                pkg: r"github\.com/foo/(\w+)".into(),
                alias: "${1}pkg".into(),
            }],
            ..ImportasOptions::default()
        });
        assert_eq!(
            find_required(&rules, "github.com/foo/bar").as_deref(),
            Some("barpkg")
        );
        assert_eq!(find_required(&rules, "fmt"), None);
    }

    #[test]
    fn literal_alias() {
        let rules = compile_rules(&ImportasOptions {
            alias: vec![ImportasAlias {
                pkg: "fmt".into(),
                alias: "fmtpkg".into(),
            }],
            ..ImportasOptions::default()
        });
        assert_eq!(
            find_required(&rules, "fmt").as_deref(),
            Some("fmtpkg")
        );
    }
}
