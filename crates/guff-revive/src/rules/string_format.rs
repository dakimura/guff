//! `string-format` — warn on string literals that fail configured regex checks.

use guff::ast::{BasicLit, CallExpr, Expr, Ident, KeyValueExpr, SelectorExpr};
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::config;
use crate::failure::Failure;
use crate::util::{basic_lit_string_value, go_regex, GoRegex};

/// `stringFormatSubrule`.
struct Subrule {
    scopes: Vec<Scope>,
    regex: GoRegex,
    negated: bool,
    message: String,
}

/// `stringFormatSubruleScope`: `pkg.Func[1].Field`, where only the name of the
/// function is required.
struct Scope {
    /// What is before the dot of a call: a package, a variable, a field.
    qualifier: Option<String>,
    func: String,
    argument: usize,
    field: Option<String>,
}

pub struct Checker {
    rules: Vec<Subrule>,
    failures: Vec<Failure>,
}

impl Checker {
    pub fn try_new(pass: &Pass<'_>) -> Option<Self> {
        let rules: Vec<Subrule> = config::string_format_rules(pass)
            .iter()
            .filter_map(|argument| parse_argument(argument))
            .collect();
        if rules.is_empty() {
            return None;
        }
        Some(Self {
            rules,
            failures: Vec::new(),
        })
    }

    pub fn visit(&mut self, n: NodeRef<'_>) {
        let NodeRef::CallExpr(call) = n else {
            return;
        };
        let Some((qualifier, func)) = call_name(call) else {
            return;
        };
        for rule in &self.rules {
            for scope in &rule.scopes {
                if scope.func != func || scope.qualifier.as_deref() != qualifier {
                    continue;
                }
                let Some(lit) = string_arg(call, scope) else {
                    continue;
                };
                // The text between the quotes, escapes and all.
                let value = basic_lit_string_value(lit).unwrap_or_default();
                if rule.regex.is_match(value) == rule.negated {
                    self.failures.push(Failure {
                        rule: "string-format",
                        pos: lit.value_pos.0 as u32,
                        end: Some(lit.end().0 as u32),
                        message: rule.message.clone(),
                        ..Failure::default()
                    });
                }
            }
        }
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }
}

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let Some(mut c) = Checker::try_new(pass) else {
        return Vec::new();
    };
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

/// `parseArgument`. What it refuses, the settings check has reported.
fn parse_argument(argument: &[String]) -> Option<Subrule> {
    let [scopes, pattern, rest @ ..] = argument else {
        return None;
    };
    let scopes = scopes
        .split(',')
        .map(|scope| parse_scope(scope.trim()))
        .collect::<Option<_>>()?;
    // The first and the last byte are taken for slashes, whatever they are.
    let negated = pattern.starts_with('!');
    let source = pattern.get(if negated { 2 } else { 1 }..pattern.len().checked_sub(1)?)?;
    let message = match rest {
        // With more than three elements, none of them is the message.
        [message] if !message.is_empty() => message.clone(),
        _ if negated => format!("string literal matches user defined regex /{source}/"),
        _ => format!("string literal doesn't match user defined regex /{source}/"),
    };
    Some(Subrule {
        scopes,
        regex: go_regex(source)?,
        negated,
        message,
    })
}

fn parse_scope(scope: &str) -> Option<Scope> {
    let (name, rest) = scope.split_at(scope.find('[').unwrap_or(scope.len()));
    let (argument, field) = match rest.strip_prefix('[') {
        Some(rest) => {
            let (argument, field) = rest.split_once(']')?;
            (argument.parse().ok()?, field.strip_prefix('.'))
        }
        None => (0, None),
    };
    let (qualifier, func) = match name.split_once('.') {
        Some((qualifier, func)) => (Some(qualifier), func),
        None => (None, name),
    };
    Some(Scope {
        qualifier: qualifier.map(str::to_string),
        func: func.to_string(),
        argument,
        field: field.map(str::to_string),
    })
}

/// `getCallName`: `Func`, `x.Func`, or `y.Func` for `x.y.Func`.
fn call_name(call: &CallExpr) -> Option<(Option<&str>, &str)> {
    match &*call.fun {
        Expr::Ident(Ident { name, .. }) => Some((None, name)),
        Expr::SelectorExpr(SelectorExpr { x, sel, .. }) => {
            let qualifier = match &**x {
                Expr::Ident(Ident { name, .. }) => name,
                Expr::SelectorExpr(inner) => &inner.sel.name,
                _ => return None,
            };
            Some((Some(qualifier), &sel.name))
        }
        _ => None,
    }
}

fn string_lit(e: &Expr) -> Option<&BasicLit> {
    match e {
        Expr::BasicLit(lit) if lit.kind == Some(Token::STRING) => Some(lit),
        _ => None,
    }
}

fn string_arg<'a>(call: &'a CallExpr, scope: &Scope) -> Option<&'a BasicLit> {
    let arg = call.args.get(scope.argument)?;
    let Some(field) = &scope.field else {
        return string_lit(arg);
    };
    let Expr::CompositeLit(composite) = arg else {
        return None;
    };
    let mut found = None;
    for el in &composite.elts {
        let Expr::KeyValueExpr(KeyValueExpr { key, value, .. }) = el else {
            continue;
        };
        if matches!(&**key, Expr::Ident(Ident { name, .. }) if name == field) {
            // A map can have the key twice: the last one counts, and any that
            // is not a string literal ends the search.
            found = Some(string_lit(value)?);
        }
    }
    found
}
