//! `import-shadowing` — spot identifiers that shadow an import name.

use std::collections::HashSet;

use guff::token::Token;
use guff::ast::{Decl, File, Ident, ImportSpec, Spec};
use guff::walk::{self, NodeRef};
use guff_analysis::Pass;

use crate::failure::Failure;
use crate::util::{label_of, parser_obj};

pub fn apply(pass: &Pass<'_>) -> Vec<Failure> {
    let mut failures = Vec::new();
    for file in pass.files() {
        let import_names = collect_import_names(file);
        if import_names.is_empty() {
            continue;
        }
        let mut walker = ImportShadowingWalker {
            pass,
            file,
            import_names,
            already_seen: HashSet::new(),
            skip_idents: HashSet::new(),
            label: None,
            labels_seen: HashSet::new(),
            failures: &mut failures,
        };
        walk::inspect(NodeRef::File(file), |n| walker.visit(n));
    }
    failures
}

fn collect_import_names(file: &File) -> HashSet<String> {
    let mut names = HashSet::new();
    for decl in &file.decls {
        let Decl::GenDecl(g) = decl else {
            continue;
        };
        if g.tok != Some(Token::IMPORT) {
            continue;
        }
        for spec in &g.specs {
            let Spec::ImportSpec(is) = spec else {
                continue;
            };
            names.insert(import_name(is));
        }
    }
    names
}

fn import_name(spec: &ImportSpec) -> String {
    if let Some(name) = &spec.name {
        return name.name.clone();
    }
    let path = spec.path.value.trim_matches('"');
    let mut parts: Vec<&str> = path.split('/').collect();
    let last = parts.pop().unwrap_or(path);
    // `parts` no longer holds the last segment: upstream's `len(parts) >= 2`.
    if is_version(last) && !parts.is_empty() {
        return parts[parts.len() - 1].to_string();
    }
    last.to_string()
}

fn is_version(name: &str) -> bool {
    name.len() >= 2
        && name.starts_with(['v', 'V'])
        && name[1..].chars().all(|c| c.is_ascii_digit())
}

struct ImportShadowingWalker<'a> {
    pass: &'a Pass<'a>,
    file: &'a File,
    import_names: HashSet<String>,
    /// `map[*ast.Object]struct{}`, keyed as [`parser_obj`] identifies one. nil
    /// is a key too: every use of an import has no object, so the first one
    /// reported silences the rest of the file's.
    already_seen: HashSet<Option<i64>>,
    skip_idents: HashSet<u32>,
    /// The label of the statement being entered. A label has one object per
    /// function, which the type checker does not record.
    label: Option<u32>,
    labels_seen: HashSet<String>,
    failures: &'a mut Vec<Failure>,
}

impl ImportShadowingWalker<'_> {
    fn visit(&mut self, n: Option<NodeRef<'_>>) -> bool {
        let Some(n) = n else {
            return true;
        };
        if let Some(label) = label_of(n) {
            self.label = Some(label.id);
        }
        match n {
            NodeRef::AssignStmt(assign) => {
                if assign.tok == Some(Token::DEFINE) {
                    return true;
                }
                false
            }
            NodeRef::CallExpr(_)
            | NodeRef::ImportSpec(_)
            | NodeRef::KeyValueExpr(_)
            | NodeRef::ReturnStmt(_)
            | NodeRef::SelectorExpr(_)
            | NodeRef::StructType(_) => false,
            NodeRef::FuncDecl(f) => {
                self.labels_seen.clear();
                if f.recv.is_some() {
                    self.skip_idents.insert(f.name.id);
                }
                true
            }
            NodeRef::Ident(id) => {
                self.check_ident(id);
                true
            }
            _ => true,
        }
    }

    fn check_ident(&mut self, id: &Ident) {
        // "skip the ident corresponding to the package name": that node only.
        if std::ptr::eq(id, &self.file.name) || id.name == "_" {
            return;
        }
        if !self.import_names.contains(&id.name) {
            return;
        }
        if self.skip_idents.contains(&id.id) {
            return;
        }
        let new = if self.label == Some(id.id) {
            self.labels_seen.insert(id.name.clone())
        } else {
            self.already_seen
                .insert(parser_obj(self.pass, self.file, id))
        };
        if !new {
            return;
        }
        self.failures.push(Failure {
            rule: "import-shadowing",
            pos: id.name_pos.0 as u32,
            message: format!("The name '{}' shadows an import name", id.name),
            ..Failure::default()
        });
    }
}
