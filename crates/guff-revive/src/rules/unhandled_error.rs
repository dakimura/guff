//! `unhandled-error` — warn on unhandled errors returned by function calls.

use guff::ast::{CallExpr, Expr};
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;
use guff_types::arena::TypeData;
use guff_types::operand::OperandMode;
use guff_types::TypeId;
use regex::Regex;

use crate::config::rule_arg_strings;
use crate::astfmt::expr_gofmt;
use crate::failure::Failure;
use crate::util::type_of;

pub struct Checker<'a> {
    pass: &'a Pass<'a>,
    /// `ignoreList`: every argument is a regular expression that must match a
    /// function's whole name.
    ignore: Vec<Regex>,
    /// Span of the last statement whose sub-tree upstream's `Visit` skips.
    skip: (i64, i64),
    failures: Vec<Failure>,
}

impl<'a> Checker<'a> {
    pub fn try_new(pass: &'a Pass<'a>) -> Option<Self> {
        if pass.types_info().is_none() {
            return None;
        }
        let ignore = rule_arg_strings(pass, "unhandled-error")
            .iter()
            .filter_map(|arg| Regex::new(arg.trim_matches(' ')).ok())
            .collect();
        Some(Self {
            pass,
            ignore,
            skip: (0, 0),
            failures: Vec::new(),
        })
    }

    pub fn visit(&mut self, n: NodeRef<'_>) {
        let NodeRef::ExprStmt(stmt) = n else {
            return;
        };
        let pos = stmt.x.pos().0;
        if self.skip.0 <= pos && pos < self.skip.1 {
            return;
        }
        let call = match &stmt.x {
            Expr::CallExpr(call) => match returns_error(self.pass, call) {
                Some(true) => call,
                Some(false) => return,
                None => {
                    self.skip = (pos, stmt.x.end().0);
                    return;
                }
            },
            _ => {
                self.skip = (pos, stmt.x.end().0);
                return;
            }
        };
        let name = func_name(self.pass, call);
        // `len(pattern.FindString(name)) == len(name)`: the leftmost match, not
        // "some match spans it".
        let ignored = self
            .ignore
            .iter()
            .any(|re| re.find(&name).map_or(name.is_empty(), |m| m.len() == name.len()));
        if ignored || is_safe_fprintf_to_buffer(self.pass, call) {
            return;
        }
        self.failures.push(Failure {
            rule: "unhandled-error",
            pos: call.fun.pos().0 as u32,
            end: crate::failure::node_end(NodeRef::CallExpr(call)),
            message: format!("Unhandled error in call to function {name}"),
            ..Failure::default()
        });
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

/// The decision in `lintUnhandledErrors.Visit`. `None` is its `return nil`,
/// which skips the statement's sub-tree: no type information, or a single
/// result that is not an error. A call with no result or several is walked
/// into either way.
///
/// The type is the one guff loaded; what revive's own check cannot see is taken
/// away by the replay in [`crate::revive_types`].
fn returns_error(pass: &Pass<'_>, call: &CallExpr) -> Option<bool> {
    let artifacts = pass.pkg().type_artifacts.as_ref()?;
    // `isTypeError` type-asserts `*types.Named`: an alias of error is not one.
    let is_error = |t: TypeId| match artifacts.types.get(t) {
        TypeData::Named(n) => {
            let obj = n.obj();
            obj.pkg(&artifacts.objects).is_none() && obj.name(&artifacts.objects) == "error"
        }
        _ => false,
    };
    let tv = pass.types_info()?.types.get(&call.id)?;
    // `(*types.Tuple)(nil)`, an empty tuple, in go/types.
    if tv.mode == OperandMode::NoValue {
        return Some(false);
    }
    let typ = tv.typ;
    match artifacts.types.get(typ) {
        TypeData::Tuple(t) => {
            Some((0..t.len()).any(|i| t.at(i).typ(&artifacts.objects).is_some_and(is_error)))
        }
        _ => is_error(typ).then_some(true),
    }
}

/// `isSafeFprintfToBuffer`: `fmt.Fprintf` into a `*bytes.Buffer` or a
/// `*strings.Builder` never fails.
fn is_safe_fprintf_to_buffer(pass: &Pass<'_>, call: &CallExpr) -> bool {
    let (Some(arg), Expr::SelectorExpr(sel)) = (call.args.first(), call.fun.as_ref()) else {
        return false;
    };
    let (Some(info), Some(artifacts)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref())
    else {
        return false;
    };
    let is_fprintf = info.uses.get(&sel.sel.id).is_some_and(|&obj| {
        matches!(
            artifacts.objects.get(obj),
            guff_types::arena::ObjectData::Func(_)
        ) && full_name(pass, obj) == "fmt.Fprintf"
    });
    if !is_fprintf {
        return false;
    }
    // `IsPointerToPkgDotType`: an alias of the pointer is not a `*types.Pointer`.
    let Some(TypeData::Pointer(ptr)) = type_of(pass, arg).map(|t| artifacts.types.get(t)) else {
        return false;
    };
    let TypeData::Named(named) = artifacts.types.get(ptr.elem()) else {
        return false;
    };
    let obj = named.obj();
    let Some(pkg) = obj.pkg(&artifacts.objects) else {
        return false;
    };
    matches!(
        (artifacts.packages.get(pkg).path(), obj.name(&artifacts.objects)),
        ("bytes", "Buffer") | ("strings", "Builder")
    )
}

/// Upstream `lintUnhandledErrors.funcName`: for a selector call whose selected
/// object is a `*types.Func`, the object's `FullName()` with `(`, `)` and `*`
/// removed; for anything else, the callee as `go/printer` writes it — so a
/// plain call to a package-level function prints as the bare identifier, not
/// as `example.com/pkg.f`.
fn func_name(pass: &Pass<'_>, call: &CallExpr) -> String {
    if let Expr::SelectorExpr(sel) = call.fun.as_ref() {
        if let (Some(info), Some(artifacts)) =
            (pass.types_info(), pass.pkg().type_artifacts.as_ref())
        {
            if let Some(obj) = info.uses.get(&sel.sel.id).copied() {
                if matches!(
                    artifacts.objects.get(obj),
                    guff_types::arena::ObjectData::Func(_)
                ) {
                    return full_name(pass, obj).replace(['(', ')', '*'], "");
                }
            }
        }
    }
    expr_gofmt(&call.fun)
}

/// `fn.FullName()` as revive computes it. revive type-checks the package
/// itself, under its *name* (`config.Check(file.Name.Name, …)`), so the
/// package's own types print as `inst.W[string]`, not with the import path
/// golangci-lint knows them by. Imported ones keep their path.
fn full_name(pass: &Pass<'_>, obj: guff_types::ObjectId) -> String {
    let Some(artifacts) = pass.pkg().type_artifacts.as_ref() else {
        return String::new();
    };
    let this = artifacts.type_pkg;
    let qualify = |pkg: guff_types::arena::PackageId, packages: &guff_types::arena::PackageArena| {
        let p = packages.get(pkg);
        if pkg == this {
            p.name().to_string()
        } else {
            p.path().to_string()
        }
    };
    let name = obj.name(&artifacts.objects);
    let recv = obj
        .typ(&artifacts.objects)
        .and_then(|sig| guff_types::signature::signature_recv(&artifacts.types, sig))
        .and_then(|r| r.typ(&artifacts.objects));
    match recv {
        // An interface literal is not printed in full.
        Some(recv) if matches!(artifacts.types.get(recv), TypeData::Interface(_)) => {
            format!("(interface).{name}")
        }
        Some(recv) => {
            let recv_str = guff_types::typestring::type_string(
                &artifacts.types,
                &artifacts.objects,
                &artifacts.packages,
                recv,
                Some(&qualify),
            );
            format!("({recv_str}).{name}")
        }
        None => match obj.pkg(&artifacts.objects) {
            Some(pkg) => format!("{}.{name}", qualify(pkg, &artifacts.packages)),
            None => name.to_string(),
        },
    }
}
