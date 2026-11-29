//! `shadow` — variables that may have been unintentionally shadowed.
//!
//! Port of `golang.org/x/tools/go/analysis/passes/shadow` (x/tools v0.52.0).
//! Not in golangci-lint's default govet set: it runs only under `enable-all`
//! or an explicit `enable: [shadow]`.
//!
//! The `-strict` flag comes from `linters.settings.govet.settings.shadow.strict`
//! (see [`ShadowOptions`]).
//!
//! Every `:=` and `var` declaration is checked. An identifier shadows when
//! `obj.Parent().Parent().LookupParent(name, obj.Pos())` finds an object that
//! is not in the universe, the two types are `types.Identical`, and:
//!
//! * not strict — the declaration lies inside the *span* of the shadowed
//!   object: from the start of its first mention (`Defs`, `Uses`, or the
//!   colon of a type-switch case for an implicit case variable) to the end of
//!   its last mention, across every file of the package;
//! * strict — the shadowed object is declared before the identifier.
//!
//! `i := i`, `x := x.(T)` (every pair) and `var i, j = i, j` are idiomatic and
//! skipped. Upstream's `var` check *returns* from the whole `GenDecl` at the
//! first idiomatic spec, so `var ( a = a; b = 1 )` does not look at `b`; that
//! is kept.

use std::collections::HashMap;
use std::sync::OnceLock;

use guff::ast::{AssignStmt, Expr, GenDecl, Ident, Spec};
use guff::node_mask;
use guff::position::Pos;
use guff::token::Token;
use guff::walk::{preorder, NodeRef};
use guff_analysis::passes::inspect;
use guff_gostd::strconv::quote;
use guff_analysis::{AnalysisResult, Analyzer, Diagnostic, Pass, RunError, RunFn};
use guff_types::arena::{ObjectArena, ObjectId, ScopeArena, TypeArena};

/// Settings-bag key for [`ShadowOptions`].
pub const SHADOW_SETTINGS_KEY: &str = "govet.shadow";

/// The `shadow` analyzer's flags.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShadowOptions {
    /// `-strict`: report every shadowing of an earlier declaration, not only
    /// the ones inside the shadowed variable's span. Default false.
    pub strict: bool,
}

/// `span`: `[min, max)` of the byte positions mentioning an object.
#[derive(Clone, Copy)]
struct Span {
    min: u32,
    max: u32,
}

impl Span {
    fn contains(self, pos: u32) -> bool {
        self.min <= pos && pos < self.max
    }
}

fn grow_span(spans: &mut HashMap<ObjectId, Span>, obj: ObjectId, pos: u32, end: u32) {
    spans
        .entry(obj)
        .and_modify(|s| {
            if s.min > pos {
                s.min = pos;
            }
            if s.max < end {
                s.max = end;
            }
        })
        .or_insert(Span { min: pos, max: end });
}

fn ident_pos(id: &Ident) -> u32 {
    id.name_pos.0 as u32
}

fn ident_end(id: &Ident) -> u32 {
    ident_pos(id) + id.name.len() as u32
}

struct Checker<'p, 'a> {
    pass: &'p Pass<'a>,
    strict: bool,
    spans: HashMap<ObjectId, Span>,
    /// Scratch type arena for `identical` (interface type sets are computed
    /// lazily and need `&mut`).
    scratch: Option<TypeArena>,
    pending: Vec<Diagnostic>,
}

impl Checker<'_, '_> {
    fn report(&mut self, id: &Ident, message: String) {
        self.pending.push(Diagnostic {
            pos: ident_pos(id),
            end: ident_end(id),
            message,
            ..Diagnostic::default()
        });
    }

    /// `checkShadowAssignment`.
    fn check_assign(&mut self, a: &AssignStmt) {
        if a.tok != Some(Token::DEFINE) {
            return;
        }
        if idiomatic_short_redecl(a) {
            return;
        }
        for expr in &a.lhs {
            // The parser only accepts identifiers on the left of `:=`, and a
            // package with syntax errors is not analysed, so upstream's
            // "invalid AST" report cannot fire.
            let Expr::Ident(id) = expr else {
                return;
            };
            self.check_shadowing(id);
        }
    }

    /// `checkShadowDecl`.
    fn check_decl(&mut self, d: &GenDecl) {
        if d.tok != Some(Token::VAR) {
            return;
        }
        for spec in &d.specs {
            let Spec::ValueSpec(vs) = spec else {
                return;
            };
            // Upstream returns here, skipping the rest of the specs.
            if idiomatic_redecl(&vs.names, &vs.values) {
                return;
            }
            for id in &vs.names {
                self.check_shadowing(id);
            }
        }
    }

    /// `checkShadowing`.
    fn check_shadowing(&mut self, ident: &Ident) {
        if ident.name == "_" {
            return;
        }
        let pass = self.pass;
        let (Some(info), Some(art)) = (pass.types_info(), pass.pkg().type_artifacts.as_ref()) else {
            return;
        };
        let (scopes, objects): (&ScopeArena, &ObjectArena) = (&art.scopes, &art.objects);
        let Some(Some(obj)) = info.defs.get(&ident.id).copied() else {
            return;
        };
        // obj.Parent().Parent() is the surrounding scope.
        let Some(outer) = obj.parent(objects).and_then(|s| scopes.get(s).parent()) else {
            return;
        };
        let name = obj.name(objects);
        let Some((shadowed_scope, shadowed)) =
            guff_types::scope::lookup_parent(scopes, objects, outer, name, obj.pos(objects))
        else {
            return;
        };
        // Shadowing a universe identifier is fine (the universe is the only
        // scope without a parent).
        if scopes.get(shadowed_scope).parent().is_none() {
            return;
        }
        let pos = ident_pos(ident);
        if self.strict {
            if shadowed.pos(objects) > pos {
                return;
            }
        } else {
            let Some(span) = self.spans.get(&shadowed).copied() else {
                let message = format!("internal error: no range for {}", quote(&ident.name));
                self.report(ident, message);
                return;
            };
            if !span.contains(pos) {
                return;
            }
        }
        let (Some(t1), Some(t2)) = (obj.typ(objects), shadowed.typ(objects)) else {
            return;
        };
        let identical = t1 == t2 || {
            let types = self.scratch.get_or_insert_with(|| art.types.clone());
            guff_types::predicates::identical(types, objects, &art.packages, t1, t2)
        };
        if identical {
            // DEFERRED: an object of another package (reachable only through a
            // dot import) has position 0 in guff's source seed, so the line
            // prints as 0 where upstream prints the line in the dependency's
            // file, and strict's `shadowed.Pos() > ident.Pos()` always passes
            // (upstream compares offsets in the shared FileSet, whose order
            // depends on load order). Needs importer positions; see the
            // govet-shadow-strict golden config.
            let line = pass.fset().position(Pos(shadowed.pos(objects) as i64)).line;
            let message = format!(
                "declaration of {} shadows declaration at line {line}",
                quote(name)
            );
            self.report(ident, message);
        }
    }
}

/// `idiomaticShortRedecl`: `i := i`, `n := n.(type)`, pairwise.
fn idiomatic_short_redecl(a: &AssignStmt) -> bool {
    if a.rhs.len() != a.lhs.len() {
        return false;
    }
    for (l, r) in a.lhs.iter().zip(&a.rhs) {
        let Expr::Ident(lhs) = l else {
            return true;
        };
        match r {
            Expr::Ident(rhs) => {
                if lhs.name != rhs.name {
                    return false;
                }
            }
            Expr::TypeAssertExpr(ta) => {
                if let Expr::Ident(id) = ta.x.as_ref() {
                    if lhs.name != id.name {
                        return false;
                    }
                }
            }
            _ => return false,
        }
    }
    true
}

/// `idiomaticRedecl`: `var i, j = i, j`.
fn idiomatic_redecl(names: &[Ident], values: &[Expr]) -> bool {
    if names.len() != values.len() {
        return false;
    }
    names.iter().zip(values).all(|(l, r)| matches!(r, Expr::Ident(r) if r.name == l.name))
}

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    let strict = pass
        .settings::<ShadowOptions>(SHADOW_SETTINGS_KEY)
        .is_some_and(|o| o.strict);
    let inspect = pass
        .result_of::<inspect::InspectResult>(inspect::analyzer())
        .ok_or_else(|| "shadow requires inspect analyzer".to_string())?
        .clone();
    if pass.types_info().is_none() || pass.pkg().type_artifacts.is_none() {
        return Ok(None);
    }

    let mut checker = Checker {
        pass: &*pass,
        strict,
        spans: HashMap::new(),
        scratch: None,
        pending: Vec::new(),
    };

    // `growSpan` is a no-op under strict, so the spans stay empty.
    if !strict {
        let info = pass.types_info().expect("checked above");
        for file in pass.files() {
            preorder(NodeRef::File(file), |n| {
                match n {
                    NodeRef::Ident(id) => {
                        // `Defs` with a nil object (package names, the
                        // symbolic `t` of `t := x.(type)`) are skipped.
                        if let Some(Some(obj)) = info.defs.get(&id.id).copied() {
                            grow_span(&mut checker.spans, obj, ident_pos(id), ident_end(id));
                        }
                        if let Some(obj) = info.uses.get(&id.id).copied() {
                            grow_span(&mut checker.spans, obj, ident_pos(id), ident_end(id));
                        }
                    }
                    // The implicit per-case variable of a type switch is
                    // taken to be declared at the case's colon.
                    NodeRef::CaseClause(cc) => {
                        if let Some(obj) = info.implicits.get(&cc.id).copied() {
                            let colon = cc.colon.0 as u32;
                            grow_span(&mut checker.spans, obj, colon, colon);
                        }
                    }
                    _ => {}
                }
                true
            });
        }
    }

    inspect.preorder_typed(node_mask!(AssignStmt, GenDecl), pass.files(), |n| match n {
        NodeRef::AssignStmt(a) => checker.check_assign(a),
        NodeRef::GenDecl(d) => checker.check_decl(d),
        _ => {}
    });

    let pending = std::mem::take(&mut checker.pending);
    for d in pending {
        pass.report(d);
    }
    Ok(None)
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "shadow",
        doc: "check for possible unintended shadowing of variables",
        url: "https://pkg.go.dev/golang.org/x/tools/go/analysis/passes/shadow",
        run: run as RunFn,
        run_despite_errors: false,
        requires: vec![inspect::analyzer()],
        fact_types: vec![],
    })
}
