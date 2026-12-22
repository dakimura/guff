//! `ast.Ident.Obj.Decl` — go/parser's per-file object resolution, which guff's
//! lint inputs do not carry — reproduced from the type checker.
//!
//! An identifier's declaration is the node (assignment, `ValueSpec`, parameter
//! `Field`, `range`, …) that defines its object when that is in the same file,
//! so every name of `a, b := f()` or `var a, b error` has the **same** one. An
//! object declared in another file, which go/parser leaves unresolved, gets a
//! key no declaration of this file shares.

use std::collections::HashMap;

use guff::ast::{Expr, File, Ident};
use guff::token::Token;
use guff::walk::{inspect, NodeRef};
use guff_types::arena::{ObjectData, ObjectId};

use crate::pass::Pass;

/// What `ident.Obj.Decl` identifies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeclKey {
    /// The declaring node in this file ([`NodeRef::erased_ptr`]).
    Node(*const ()),
    /// An object go/parser would not have resolved in this file.
    Obj(ObjectId),
}

/// Defining identifier position → declaring node, for every declaration
/// go/parser's resolver would give an `Obj.Decl` in one file.
pub struct FileDecls {
    by_pos: HashMap<i64, *const ()>,
}

impl FileDecls {
    pub fn new(file: &File) -> Self {
        let mut by_pos = HashMap::new();
        inspect(NodeRef::File(file), |n| {
            let Some(n) = n else {
                return true;
            };
            let mut declare = |id: &Ident| {
                by_pos.entry(id.name_pos.0).or_insert(n.erased_ptr());
            };
            match n {
                NodeRef::AssignStmt(a) if a.tok == Some(Token::DEFINE) => {
                    for l in &a.lhs {
                        if let Expr::Ident(id) = l {
                            declare(id);
                        }
                    }
                }
                NodeRef::RangeStmt(r) if r.tok == Some(Token::DEFINE) => {
                    for e in [&r.key, &r.value].into_iter().flatten() {
                        if let Expr::Ident(id) = e {
                            declare(id);
                        }
                    }
                }
                NodeRef::ValueSpec(vs) => vs.names.iter().for_each(declare),
                NodeRef::Field(f) => f.names.iter().for_each(declare),
                NodeRef::FuncDecl(fd) => declare(&fd.name),
                NodeRef::TypeSpec(ts) => declare(&ts.name),
                _ => {}
            }
            true
        });
        Self { by_pos }
    }

    /// `ident.Obj.Decl`; `None` where go/parser never resolves the name (the
    /// blank identifier, packages, predeclared nil and builtins).
    pub fn key(&self, pass: &Pass<'_>, id: &Ident) -> Option<DeclKey> {
        if id.name == "_" {
            return None;
        }
        let info = pass.types_info()?;
        let obj = info
            .uses
            .get(&id.id)
            .copied()
            .or_else(|| info.defs.get(&id.id).copied().flatten())?;
        let a = pass.pkg().type_artifacts.as_ref()?;
        match a.objects.get(obj) {
            ObjectData::Var(_)
            | ObjectData::Const(_)
            | ObjectData::TypeName(_)
            | ObjectData::Func(_) => {}
            _ => return None,
        }
        let pos = obj.pos(&a.objects) as i64;
        Some(match self.by_pos.get(&pos) {
            Some(p) => DeclKey::Node(*p),
            None => DeclKey::Obj(obj),
        })
    }
}
