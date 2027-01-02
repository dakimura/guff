//! `error-strings` — error strings should not be capitalized or end with punctuation.

use guff::ast::{CallExpr, Expr};
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;
use crate::settings::RuleArgument;
use crate::util::is_pkg_dot_name;

const MESSAGE: &str =
    "error strings should not be capitalized or end with punctuation or a newline";

pub struct Checker {
    /// `arguments: ["pkg.Function", …]`: checked besides the known functions.
    custom: Vec<(String, String)>,
    failures: Vec<Failure>,
}

impl Checker {
    pub fn new(pass: &Pass<'_>) -> Self {
        let custom = crate::config::rule_arguments(pass, "error-strings")
            .iter()
            .filter_map(|arg| match arg {
                RuleArgument::String(s) => s.trim().split_once('.'),
                _ => None,
            })
            .map(|(pkg, function)| (pkg.to_string(), function.to_string()))
            .collect();
        Self {
            custom,
            failures: Vec::new(),
        }
    }

    pub fn visit(&mut self, n: NodeRef<'_>) {
            
                    if let NodeRef::CallExpr(call) = n {
                        check_call(call, &self.custom, &mut self.failures);
                    }
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut c = Checker::new(pass);
    for file in pass.files() {
        walk::inspect(NodeRef::File(file), |n| {
            if let Some(n) = n {
                c.visit(n);
            }
            true
        });
    }
    c.into_failures()
}


fn matches_error_fn(fun: &Expr) -> bool {
    is_pkg_dot_name(fun, "fmt", "Errorf")
        || is_pkg_dot_name(fun, "errors", "New")
        || is_pkg_dot_name(fun, "errors", "Errorf")
        || is_pkg_dot_name(fun, "errors", "WithMessage")
        || is_pkg_dot_name(fun, "errors", "Wrap")
        || is_pkg_dot_name(fun, "errors", "WithMessagef")
        || is_pkg_dot_name(fun, "errors", "Wrapf")
}

fn check_call(call: &CallExpr, custom: &[(String, String)], failures: &mut Vec<Failure>) {
    let known = matches_error_fn(&call.fun)
        || custom
            .iter()
            .any(|(pkg, function)| is_pkg_dot_name(&call.fun, pkg, function));
    if !known {
        return;
    }
    // `getMessage`: the first argument if it is a string literal, else the
    // second.
    let msg = call.args.iter().take(2).find_map(|a| match a {
        Expr::BasicLit(lit) if lit.kind == Some(Token::STRING) => Some(lit),
        _ => None,
    });
    let Some(lit) = msg else {
        return;
    };
    // The value, not its spelling: `"…\n"` ends with a newline.
    let Ok(s) = guff_gostd::strconv::unquote(&lit.value) else {
        return;
    };
    if s.is_empty() {
        return;
    }
    let (clean, conf) = lint_error_string(&s);
    if clean {
        return;
    }
    failures.push(Failure {
        // A raw string literal can span lines.
        end: Some(lit.end().0 as u32),
        ..Failure::with_confidence("error-strings", lit.pos().0 as u32, MESSAGE, conf)
    });
}

fn lint_error_string(s: &str) -> (bool, f64) {
    /// Upstream: basicConfidence = 0.8, capConfidence = 0.6.
    const BASIC: f64 = 0.8;
    const CAP: f64 = 0.6;

    let Some(last) = s.chars().last() else {
        return (true, 0.0);
    };
    if last == '.' || last == ':' || last == '!' || last == '\n' {
        return (false, BASIC);
    }
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return (true, 0.0);
    };
    if !first.is_uppercase() {
        return (true, 0.0);
    }
    for c in chars {
        if c.is_whitespace() {
            break;
        }
        if c.is_uppercase() || c.is_ascii_digit() {
            return (true, 0.0);
        }
    }
    // Capitalization-only: confidence 0.6 is below the default 0.8 threshold.
    (false, CAP)
}
