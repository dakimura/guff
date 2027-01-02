//! `datarace` — spot goroutines capturing named returns or range variables.
//!
//! Upstream keys on `*ast.Object`, the identity `go/parser` gives a declared
//! name, so an inner declaration that reuses an outer name is a different key
//! and never matches. [`parser_obj`] reproduces it, nil included: ranging over
//! `for _ = range s`, or over a variable of another file, puts nil among the
//! range variables, and every name of the goroutine go/parser leaves
//! unresolved then counts as captured.

use std::collections::HashSet;

use guff::ast::{BlockStmt, Decl, Expr, File, FuncDecl, GoStmt, RangeStmt};
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;
use crate::util::{go_version_at_least, label_of, parser_key_obj, parser_obj};

/// `*ast.Object`: the declaration's position, `None` for nil.
type Obj = Option<i64>;

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let go122_for = go_version_at_least(pass, 1, 22);
    let mut failures = Vec::new();
    for file in pass.files() {
        for decl in &file.decls {
            let Decl::FuncDecl(f) = decl else {
                continue;
            };
            let Some(body) = &f.body else {
                continue;
            };
            let mut v = Visitor {
                pass,
                file,
                return_ids: return_ids(pass, file, f),
                range_ids: HashSet::new(),
                go122_for,
                failures: &mut failures,
            };
            v.walk(body);
        }
    }
    failures
}

struct Visitor<'a> {
    pass: &'a Pass<'a>,
    file: &'a File,
    return_ids: HashSet<Obj>,
    range_ids: HashSet<Obj>,
    go122_for: bool,
    failures: &'a mut Vec<Failure>,
}

impl Visitor<'_> {
    fn walk(&mut self, block: &BlockStmt) {
        walk::inspect(NodeRef::BlockStmt(block), |n| match n {
            // Only the body: a goroutine in the range expression is not seen.
            Some(NodeRef::RangeStmt(r)) => {
                let ids = self.range_vars(r);
                self.range_ids.extend(ids.iter().copied());
                self.walk(&r.body);
                for id in ids {
                    self.range_ids.remove(&id);
                }
                false
            }
            Some(NodeRef::GoStmt(go)) => {
                self.check_go_stmt(go);
                false
            }
            _ => true,
        });
    }

    fn range_vars(&self, r: &RangeStmt) -> Vec<Obj> {
        [&r.key, &r.value]
            .into_iter()
            .flatten()
            .filter_map(|e| match e {
                Expr::Ident(id) => Some(parser_obj(self.pass, self.file, id)),
                _ => None,
            })
            .collect()
    }

    fn check_go_stmt(&mut self, go: &GoStmt) {
        let Expr::FuncLit(lit) = &*go.call.fun else {
            return;
        };
        if self.return_ids.is_empty() && (self.go122_for || self.range_ids.is_empty()) {
            return;
        }
        // Names go/parser does not look up like the others.
        let mut keys: HashSet<u32> = HashSet::new();
        let mut selected: HashSet<u32> = HashSet::new();
        let mut labels: HashSet<u32> = HashSet::new();
        walk::inspect(NodeRef::BlockStmt(&lit.body), |n| {
            let Some(n) = n else {
                return true;
            };
            labels.extend(label_of(n).map(|id| id.id));
            match n {
                NodeRef::CompositeLit(lit) => {
                    for elt in &lit.elts {
                        if let Expr::KeyValueExpr(kv) = elt {
                            if let Expr::Ident(id) = &*kv.key {
                                keys.insert(id.id);
                            }
                        }
                    }
                }
                NodeRef::SelectorExpr(s) => {
                    selected.insert(s.sel.id);
                }
                NodeRef::Ident(id) if !labels.contains(&id.id) => {
                    let obj = if selected.contains(&id.id) {
                        None
                    } else if keys.contains(&id.id) {
                        parser_key_obj(self.pass, self.file, id)
                    } else {
                        parser_obj(self.pass, self.file, id)
                    };
                    self.check_name(&id.name, id.name_pos.0 as u32, obj);
                }
                _ => {}
            }
            true
        });
    }

    fn check_name(&mut self, name: &str, pos: u32, obj: Obj) {
        let (message, confidence) = if !self.go122_for && self.range_ids.contains(&obj) {
            (format!("datarace: range value {name} is captured (by-reference) in goroutine"), 1.0)
        } else if self.return_ids.contains(&obj) {
            let message = format!(
                "potential datarace: return value {name} is captured (by-reference) in goroutine"
            );
            (message, 0.8)
        } else {
            return;
        };
        self.failures
            .push(Failure::with_confidence("datarace", pos, message, confidence));
    }
}

/// The objects of the named results.
fn return_ids(pass: &Pass<'_>, file: &File, f: &FuncDecl) -> HashSet<Obj> {
    let results = f.ty.results.iter().flat_map(|r| &r.list);
    results
        .flat_map(|field| &field.names)
        .map(|name| parser_obj(pass, file, name))
        .collect()
}
