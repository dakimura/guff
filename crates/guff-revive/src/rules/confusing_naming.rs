//! `confusing-naming` — warn on methods/fields that differ only by capitalization.

use std::collections::HashMap;

use guff::ast::{Expr, File, FuncDecl, Ident};
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;
use crate::names::to_upper_str;
use crate::util::{confusing_naming_holder, CgoExports};

const PACKAGE_FUNCS: &str = "_";

pub struct Checker<'a> {
    pass: &'a Pass<'a>,
    /// The file being walked, the name revive knows it by, and what it
    /// exports to C.
    file: Option<&'a File>,
    file_name: String,
    cgo_exports: CgoExports,
    failures: Vec<Failure>,
    methods: HashMap<String, HashMap<String, (String, String)>>,
}

impl<'a> Checker<'a> {
    pub fn new(pass: &'a Pass<'a>) -> Self {
        Self {
            pass,
            file: None,
            file_name: String::new(),
            cgo_exports: CgoExports::default(),
            failures: Vec::new(),
            methods: HashMap::new(),
        }
    }

    pub fn visit(&mut self, n: NodeRef<'a>) {
        match n {
            NodeRef::File(file) => {
                self.file = Some(file);
                self.file_name = revive_file_name(self.pass, file);
                self.cgo_exports = CgoExports::default();
            }
            NodeRef::FuncDecl(f) => {
                if self.file.is_some_and(|file| self.cgo_exports.exempts(self.pass, file, f)) {
                    return;
                }
                check_method_name(
                    receiver_holder(f),
                    &f.name,
                    &self.file_name,
                    &mut self.methods,
                    &mut self.failures,
                );
            }
            // Any type declaration, also one inside a function.
            NodeRef::TypeSpec(ts) => {
                if let Expr::StructType(st) = &ts.ty {
                    check_struct_fields(&ts.name.name, &st.fields.list, &mut self.failures);
                }
            }
            _ => {}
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

/// The name revive knows `file` by: `lint.File.Name`, which is the name
/// golangci-lint handed it (`internal.GetGoFileNames`) — the package clause's
/// `//line`-adjusted file when that is a `.go` file, else the physical file.
/// Upstream compares it with the name stored for the earlier declaration and
/// prints the stored one when they differ, so a duplicate in another file of
/// the package names that file (an absolute path), never "the same source
/// file".
fn revive_file_name(pass: &Pass<'_>, file: &File) -> String {
    let fset = pass.fset();
    let adjusted = fset.position(file.package).filename;
    if adjusted.ends_with(".go") {
        return adjusted;
    }
    fset.file(file.pos())
        .map(|f| f.name().to_string())
        .unwrap_or(adjusted)
}

fn receiver_holder(f: &FuncDecl) -> String {
    f.recv
        .as_ref()
        .and_then(|r| r.list.first())
        .map(|field| confusing_naming_holder(field.ty.as_ref().expect("recv type")))
        .unwrap_or_else(|| PACKAGE_FUNCS.into())
}

fn check_method_name(
    holder: String,
    id: &Ident,
    file_name: &str,
    methods: &mut HashMap<String, HashMap<String, (String, String)>>,
    failures: &mut Vec<Failure>,
) {
    if id.name == "init" && holder == PACKAGE_FUNCS {
        return;
    }
    let norm = to_upper_str(&id.name);
    let entry = methods.entry(holder.clone()).or_default();
    if let Some((ref_file, ref_name)) = entry.get(&norm) {
        let kind = if holder == PACKAGE_FUNCS {
            "function"
        } else {
            "method"
        };
        let where_ = if ref_file == file_name {
            "the same source file"
        } else {
            ref_file.as_str()
        };
        failures.push(Failure {
            rule: "confusing-naming",
            pos: id.name_pos.0 as u32,
            message: format!(
                "Method '{}' differs only by capitalization to {} '{}' in {}",
                id.name, kind, ref_name, where_
            ),
            ..Failure::default()
        });
        return;
    }
    entry.insert(norm, (file_name.to_string(), id.name.clone()));
}

fn check_struct_fields(struct_name: &str, fields: &[guff::ast::Field], failures: &mut Vec<Failure>) {
    let mut seen = HashMap::new();
    for field in fields {
        for id in &field.names {
            if id.name == "_" {
                continue;
            }
            let norm = to_upper_str(&id.name);
            if seen.contains_key(&norm) {
                failures.push(Failure {
                    rule: "confusing-naming",
                    pos: id.name_pos.0 as u32,
                    message: format!(
                        "Field '{}' differs only by capitalization to other field in the struct type {}",
                        id.name, struct_name
                    ),
                    ..Failure::default()
                });
            } else {
                seen.insert(norm, ());
            }
        }
    }
}
