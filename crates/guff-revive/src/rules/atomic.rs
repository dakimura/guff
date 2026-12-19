//! `atomic` — check for mistaken direct assignment to atomic values.
//!
//! Port of revive v1.17.1 `rule/atomic.go`. The rule reads
//! `file.Pkg.TypesInfo()` without type-checking the package itself, so what it
//! matches depends on whether another rule has already called `TypeCheck`
//! (`crate::typecheck`). With type information, the selector's operand must
//! be an identifier that `Uses` resolves to a `PkgName` importing
//! `sync/atomic`; without it, any `X.AddInt64(…)` matches by name — another
//! package's function, a method, a field's method.

use guff::ast::{AssignStmt, Expr, SelectorExpr, StarExpr, UnaryExpr};
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;
use guff_types::arena::ObjectData;

use crate::astfmt::expr_gofmt;
use crate::failure::Failure;

pub struct Checker<'a> {
    pass: &'a Pass<'a>,
    /// `pkgTypesInfo != nil`. Only "never" is decidable: when some rule calls
    /// `TypeCheck`, guff takes the answer for the case where it ran first.
    typed: bool,
    /// Span of the last assignment whose sub-tree upstream's `Visit` skips
    /// (`return nil`). The walk is preorder, so any assignment nested in a
    /// skipped one is visited while this still holds the outermost.
    skip: (u32, u32),
    failures: Vec<Failure>,
}

impl<'a> Checker<'a> {
    pub fn try_new(pass: &'a Pass<'a>) -> Option<Self> {
        Some(Self {
            pass,
            typed: !crate::typecheck::TypeCheckCalls::of(pass)
                .is_some_and(|calls| calls.never_type_checked()),
            skip: (0, 0),
            failures: Vec::new(),
        })
    }

    pub fn visit(&mut self, n: NodeRef<'_>) {
        let NodeRef::AssignStmt(assign) = n else {
            return;
        };
        let pos = assign.lhs[0].pos().0 as u32;
        if self.skip.0 <= pos && pos < self.skip.1 {
            return;
        }
        if assign.lhs.len() != assign.rhs.len()
            || (assign.lhs.len() == 1 && assign.tok == Some(Token::DEFINE))
        {
            self.skip = (pos, assign.rhs.last().map_or(pos, |r| r.end().0 as u32));
            return;
        }
        self.check_assign(assign);
    }

    pub fn into_failures(self) -> Vec<Failure> {
        self.failures
    }

    fn check_assign(&mut self, assign: &AssignStmt) {
        for (left, right) in assign.lhs.iter().zip(&assign.rhs) {
            // No `unparen` anywhere: upstream type-asserts the nodes as they are.
            let Expr::CallExpr(call) = right else {
                continue;
            };
            let Expr::SelectorExpr(SelectorExpr { x, sel, .. }) = &*call.fun else {
                continue;
            };
            if self.typed && !self.is_sync_atomic(x) {
                continue;
            }
            if !matches!(
                sel.name.as_str(),
                "AddInt32" | "AddInt64" | "AddUint32" | "AddUint64" | "AddUintptr"
            ) || call.args.len() != 2
            {
                continue;
            }
            let arg = &call.args[0];
            let broken = match (arg, left) {
                (Expr::UnaryExpr(UnaryExpr { op: Token::AND, x, .. }), _) => {
                    expr_gofmt(left) == expr_gofmt(x)
                }
                (_, Expr::StarExpr(StarExpr { x, .. })) => expr_gofmt(x) == expr_gofmt(arg),
                _ => false,
            };
            if broken {
                self.failures.push(Failure {
                    rule: "atomic",
                    pos: assign.lhs[0].pos().0 as u32,
                    end: crate::failure::node_end(guff::walk::NodeRef::AssignStmt(assign)),
                    message: "direct assignment to atomic value".into(),
                    ..Failure::default()
                });
            }
        }
    }

    /// `pkgTypesInfo.Uses[pkgIdent].(*types.PkgName)` importing `sync/atomic`.
    fn is_sync_atomic(&self, x: &Expr) -> bool {
        let Expr::Ident(ident) = x else {
            return false;
        };
        let (Some(info), Some(artifacts)) =
            (self.pass.types_info(), self.pass.pkg().type_artifacts.as_ref())
        else {
            return false;
        };
        let Some(&obj) = info.uses.get(&ident.id) else {
            return false;
        };
        let ObjectData::PkgName(pn) = artifacts.objects.get(obj) else {
            return false;
        };
        artifacts.packages.get(pn.imported()).path() == "sync/atomic"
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
