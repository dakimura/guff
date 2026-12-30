//! Port of [`github.com/xen0n/gosmopolitan`](https://github.com/xen0n/gosmopolitan)
//! (golangci-lint wrapper in `pkg/golinters/gosmopolitan`).
//!
//! Reports certain i18n/l10n anti-patterns:
//! - string literals containing runes of a watched Unicode script
//!   (default `Han`), and
//! - usages of `time.Local` (unless `allow-time-local`).
//!
//! **Test files are looked at.** gosmopolitan's own default is
//! `LookAtTests: false`, but golangci-lint's wrapper pins the opposite —
//! `"lookattests": true`, commented "Should be managed with
//! `linters.exclusions.rules`" (`pkg/golinters/gosmopolitan/gosmopolitan.go`),
//! and the settings pointer it builds the config from is never nil
//! (`&cfg.Linters.Settings.Gosmopolitan`). So there is no knob not because the
//! default is kept but because it is forced on. Skipping `*_test.go` here cost
//! cert-manager's two `//nolint: gosmopolitan` directives in
//! `pkg/util/pki/asn1_util_test.go`, which guff then reported as unused.
//!
//! DEFERRED (see DEVELOPMENT.md R13/R14): dot-imported `Local` (the
//! `time.Local` check only matches the `time.Local` selector form).

use std::collections::HashSet;
use std::sync::OnceLock;

use guff::ast::Expr;
use guff::token::Token;
use guff::walk::{preorder, preorder_stack, NodeRef};
use guff_analysis::code::{object_of, selector_name};
use guff_analysis::passes::inspect;
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};

use crate::options::GosmopolitanOptions;

/// Strip the legacy `(pkg).name` parenthesised FQN form to `pkg.name`.
fn unquote_fqn(x: &str) -> String {
    if !x.starts_with('(') {
        return x.to_string();
    }
    let rest = &x[1..];
    match rest.split_once(')') {
        Some((before, after)) => format!("{before}{after}"),
        None => rest.to_string(),
    }
}

/// A watched script: its name and `unicode.Scripts` ranges.
type Script = (String, &'static [(u32, u32, u32)]);

/// `validateUnicodeScriptName`, which fails the run: the name has to be a key
/// of `unicode.Scripts`, so neither `han` nor a category such as `Lu` is one.
fn compile_scripts(scripts: &[String]) -> Result<Vec<Script>, RunError> {
    scripts
        .iter()
        .map(|s| match guff_gostd::regexp::unicode_script(s) {
            Some(ranges) => Ok((s.clone(), ranges)),
            None => Err(guff_analysis::run_failure(format!("invalid Unicode script name: {s}"))),
        })
        .collect()
}

fn in_ranges(ranges: &[(u32, u32, u32)], c: char) -> bool {
    let c = c as u32;
    let i = ranges.partition_point(|&(_, hi, _)| hi < c);
    ranges.get(i).is_some_and(|&(lo, _, stride)| lo <= c && (c - lo) % stride == 0)
}

/// Returns the watched-script name and byte offset of the earliest matching
/// rune in `value` (the raw literal text, including quotes).
fn first_script_match<'a>(scripts: &'a [Script], value: &str) -> Option<(&'a str, usize)> {
    value.char_indices().find_map(|(at, c)| {
        let (name, _) = scripts.iter().find(|(_, ranges)| in_ranges(ranges, c))?;
        Some((name.as_str(), at))
    })
}

/// Fully-qualified name (`pkg/path.Name`) of the referent of a call/composite
/// type expression, used for escape-hatch matching.
fn referent_fqn(pass: &Pass<'_>, e: &Expr) -> Option<String> {
    let ident = match e {
        Expr::Ident(id) => id,
        Expr::SelectorExpr(sel) => &sel.sel,
        _ => return None,
    };
    let obj = object_of(pass, ident)?;
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    match obj.pkg(&artifacts.objects) {
        Some(p) => Some(format!("{}.{}", artifacts.packages.get(p).path(), ident.name)),
        None => Some(ident.name.clone()),
    }
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let _ = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "gosmopolitan requires inspect analyzer".to_string())?;

    let opts = pass
        .settings::<GosmopolitanOptions>("gosmopolitan")
        .cloned()
        .unwrap_or_default();

    let scripts = if opts.watch_for_scripts.is_empty() {
        vec!["Han".to_string()]
    } else {
        opts.watch_for_scripts.clone()
    };
    let script_res = compile_scripts(&scripts)?;

    let escape: HashSet<String> = opts
        .escape_hatches
        .iter()
        .map(|s| unquote_fqn(s))
        .filter(|s| !s.is_empty())
        .collect();

    let pkg = pass.pkg();
    let fset = pass.fset();
    let mut pending: Vec<(u32, String)> = Vec::new();

    for file in pass.files() {
        // Pass 1: string literals containing watched-script runes.
        let mut stack = Vec::new();
        preorder_stack(NodeRef::File(file), &mut stack, |n, _| {
            match n {
                // Import blocks and type declarations can't hold interesting
                // runtime strings — skip their subtrees (upstream parity).
                NodeRef::ImportSpec(_) | NodeRef::TypeSpec(_) => return false,
                NodeRef::CallExpr(c) if !escape.is_empty() => {
                    if let Some(fqn) = referent_fqn(pass, &c.fun) {
                        if escape.contains(&fqn) {
                            return false;
                        }
                    }
                }
                NodeRef::CompositeLit(c) if !escape.is_empty() => {
                    if let Some(ty) = &c.ty {
                        if let Some(fqn) = referent_fqn(pass, ty) {
                            if escape.contains(&fqn) {
                                return false;
                            }
                        }
                    }
                }
                NodeRef::BasicLit(lit) if lit.kind == Some(Token::STRING) => {
                    if let Some((script, offset)) = first_script_match(&script_res, &lit.value) {
                        pending.push((
                            (lit.value_pos.0 + offset as i64) as u32,
                            format!("string literal contains rune in {script} script"),
                        ));
                    }
                }
                _ => {}
            }
            true
        });

        // Pass 2: time.Local usages.
        if !opts.allow_time_local {
            preorder(NodeRef::File(file), |n| {
                if let NodeRef::SelectorExpr(sel) = n {
                    if sel.sel.name == "Local"
                        && selector_name(pass, sel).as_deref() == Some("time.Local")
                    {
                        // Upstream walks `*ast.Ident` nodes and reports
                        // `n.Pos()`. The ident whose object is `time.Local` is
                        // `Local`; `time` is a PkgName and does not match.
                        pending.push((
                            sel.sel.name_pos.0 as u32,
                            "usage of time.Local".to_string(),
                        ));
                    }
                }
                true
            });
        }
    }

    for (pos, message) in pending {
        pass.reportf(pos, message);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "gosmopolitan",
        doc: "Report certain i18n/l10n anti-patterns in your Go codebase.",
        url: "https://github.com/xen0n/gosmopolitan",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn han_regexp_matches_chinese_runes() {
        let scripts = compile_scripts(&["Han".to_string()]).unwrap();
        assert!(first_script_match(&scripts, "\"你好\"").is_some());
        assert!(first_script_match(&scripts, "\"hello\"").is_none());
    }

    #[test]
    fn a_script_is_a_key_of_unicode_scripts() {
        for name in ["", "han", "Lu", " Han", "Olditalic"] {
            assert!(compile_scripts(&[name.to_string()]).is_err(), "{name:?}");
        }
        let old_italic = compile_scripts(&["Old_Italic".to_string()]).unwrap();
        assert_eq!(first_script_match(&old_italic, "a\u{10300}"), Some(("Old_Italic", 1)));
    }

    #[test]
    fn unquote_fqn_strips_parens() {
        assert_eq!(unquote_fqn("(foo/bar).Baz"), "foo/bar.Baz");
        assert_eq!(unquote_fqn("foo/bar.Baz"), "foo/bar.Baz");
    }
}
