//! enumerated v0.18 `constantValueFact` for a constant of a package this run
//! does not analyse (std, another module).
//!
//! golangci-lint runs the enumerated pass over every dependency's syntax, so a
//! dependency constant's fact says whether its value expression uses `iota` /
//! a bitwise operator, through the constants it names — of its own package
//! and, through their facts, of the packages it imports. guff imports such a
//! package from export data, which has the constant's value but not its
//! expression, so this module reads the package's files and answers the same
//! questions over them.
//!
//! The files are parsed only (no type check). A package-level constant's value
//! expression can name only package-level declarations, imported packages and
//! the universe, so names resolve without one:
//!
//! * a bare identifier is a constant of the package when the package declares a
//!   constant of that name, nothing upstream counts when it declares anything
//!   else of that name, a constant of a dot-imported package when one exports
//!   it, and the universe otherwise (`iota` is the one that counts);
//! * `X.Sel` with `X` an import of the file names the constant `Sel` of that
//!   package; with any other `X` the selector is a field or method (never a
//!   constant: `unsafe.Sizeof(v.f)`), and only `X` is looked at.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use guff::ast::{Decl, Expr, File, Spec};
use guff::parser::{parse_file, SKIP_FUNC_BODIES, SKIP_OBJECT_RESOLUTION};
use guff::position::FileSet;
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::Package;

use super::{is_bitwise_op, ConstValueFact};

/// The syntax of one dependency package, as far as its constants need it.
struct DepSyntax {
    files: Vec<File>,
    /// Package-level constant → (file, decl, spec, value) indices of its value
    /// expression (an implicit repetition points at the repeated one).
    consts: HashMap<String, (usize, usize, usize, usize)>,
    /// Every other package-level name (types, variables, functions).
    others: HashSet<String>,
    /// Per file: import name → import path, and the dot-imported paths.
    imports: Vec<(HashMap<String, String>, Vec<String>)>,
}

impl DepSyntax {
    fn value(&self, name: &str) -> Option<(usize, &Expr)> {
        let &(f, d, s, v) = self.consts.get(name)?;
        let Decl::GenDecl(gen) = &self.files[f].decls[d] else {
            return None;
        };
        let Spec::ValueSpec(vs) = &gen.specs[s] else {
            return None;
        };
        Some((f, vs.values.get(v)?))
    }
}

fn source_files(pkg: &Package) -> Vec<std::path::PathBuf> {
    let files = if pkg.compiled_go_files.is_empty() {
        &pkg.go_files
    } else {
        &pkg.compiled_go_files
    };
    // Not filtered by extension: `go list -compiled` names a cgo package's
    // cooked files by their build-cache paths.
    files
        .iter()
        .map(|p| if p.is_absolute() { p.clone() } else { pkg.dir.join(p) })
        .collect()
}

/// Parsed dependencies, by package id and file list (the same id can name
/// different files across the fixtures a test process loads).
fn syntax_of(pkg: &Package) -> Option<Arc<DepSyntax>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<DepSyntax>>>> = OnceLock::new();
    let paths = source_files(pkg);
    if paths.is_empty() {
        return None;
    }
    let mut key = pkg.id.clone();
    for p in &paths {
        key.push('\0');
        key.push_str(&p.to_string_lossy());
    }
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(s) = cache.lock().unwrap().get(&key) {
        return Some(Arc::clone(s));
    }
    let syntax = Arc::new(parse_dep(pkg, &paths));
    cache
        .lock()
        .unwrap()
        .entry(key)
        .or_insert_with(|| Arc::clone(&syntax));
    Some(syntax)
}

fn parse_dep(pkg: &Package, paths: &[std::path::PathBuf]) -> DepSyntax {
    let fset = FileSet::new();
    let mut syntax = DepSyntax {
        files: Vec::new(),
        consts: HashMap::new(),
        others: HashSet::new(),
        imports: Vec::new(),
    };
    for path in paths {
        let Ok(src) = std::fs::read(path) else {
            continue;
        };
        let Ok(file) = parse_file(
            &fset,
            &path.to_string_lossy(),
            &src,
            SKIP_OBJECT_RESOLUTION | SKIP_FUNC_BODIES,
        ) else {
            continue;
        };
        let fi = syntax.files.len();
        let mut named = HashMap::new();
        let mut dots = Vec::new();
        for spec in &file.imports {
            let path = spec.path.value.trim_matches(|c| c == '"' || c == '`').to_string();
            match spec.name.as_ref().map(|n| n.name.as_str()) {
                Some(".") => dots.push(path),
                Some("_") => {}
                Some(n) => {
                    named.insert(n.to_string(), path);
                }
                None => {
                    let name = match resolve_import(pkg, &path) {
                        Some(dep) => dep.name.clone(),
                        None => path.rsplit('/').next().unwrap_or(&path).to_string(),
                    };
                    named.insert(name, path);
                }
            }
        }
        syntax.imports.push((named, dots));
        for (di, decl) in file.decls.iter().enumerate() {
            match decl {
                Decl::FuncDecl(f) => {
                    if f.recv.is_none() {
                        syntax.others.insert(f.name.name.clone());
                    }
                }
                Decl::GenDecl(gen) => {
                    let mut last: Option<usize> = None;
                    for (si, spec) in gen.specs.iter().enumerate() {
                        match spec {
                            Spec::TypeSpec(ts) => {
                                syntax.others.insert(ts.name.name.clone());
                            }
                            Spec::ValueSpec(vs) if gen.tok == Some(Token::CONST) => {
                                // Go spec: an empty list repeats the first
                                // preceding non-empty one.
                                if !vs.values.is_empty() {
                                    last = Some(si);
                                }
                                for (i, ident) in vs.names.iter().enumerate() {
                                    if ident.name == "_" {
                                        continue;
                                    }
                                    if let Some(ls) = last {
                                        syntax.consts.insert(ident.name.clone(), (fi, di, ls, i));
                                    }
                                }
                            }
                            Spec::ValueSpec(vs) => {
                                for ident in &vs.names {
                                    syntax.others.insert(ident.name.clone());
                                }
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        syntax.files.push(file);
    }
    syntax
}

/// `pkg`'s import of `path`: the key go list wrote, or the vendored package
/// it stands for.
fn resolve_import(pkg: &Package, path: &str) -> Option<Arc<Package>> {
    if let Some(dep) = pkg.imports.get(path) {
        return Some(Arc::clone(dep));
    }
    let vendored = format!("vendor/{path}");
    let suffix = format!("/vendor/{path}");
    pkg.imports
        .values()
        .find(|d| d.pkg_path == vendored || d.pkg_path.ends_with(&suffix))
        .cloned()
}

/// The package of import path `path` among `from`'s dependencies.
fn find_dep(from: &Package, path: &str) -> Option<Arc<Package>> {
    if let Some(dep) = from.imports.get(path) {
        if dep.pkg_path == path {
            return Some(Arc::clone(dep));
        }
    }
    let mut seen: HashSet<&str> = HashSet::new();
    let mut stack: Vec<&Arc<Package>> = from.imports.values().collect();
    while let Some(p) = stack.pop() {
        if !seen.insert(p.id.as_str()) {
            continue;
        }
        if p.pkg_path == path {
            return Some(Arc::clone(p));
        }
        stack.extend(p.imports.values());
    }
    None
}

/// What an expression refers to, in preorder.
enum Ref {
    Bitwise,
    Bare(String),
    Qualified(String, String),
}

/// Upstream reads `TypesInfo.Uses`, so a name that only declares something —
/// a struct field or parameter name, a struct literal's field key — is never
/// looked at.
fn collect(node: NodeRef<'_>, imports: &HashMap<String, String>, out: &mut Vec<Ref>) {
    walk::inspect(node, |n| match n {
        Some(NodeRef::Field(f)) => {
            if let Some(t) = &f.ty {
                collect(walk::expr_ref(t), imports, out);
            }
            false
        }
        Some(NodeRef::CompositeLit(lit)) => {
            collect_lit(lit, None, imports, out);
            false
        }
        Some(NodeRef::BinaryExpr(b)) => {
            if is_bitwise_op(b.op) {
                out.push(Ref::Bitwise);
            }
            true
        }
        Some(NodeRef::UnaryExpr(u)) => {
            if is_bitwise_op(u.op) {
                out.push(Ref::Bitwise);
            }
            true
        }
        Some(NodeRef::Ident(id)) => {
            out.push(Ref::Bare(id.name.clone()));
            true
        }
        Some(NodeRef::SelectorExpr(sel)) => {
            if let Expr::Ident(x) = &*sel.x {
                if let Some(path) = imports.get(&x.name) {
                    out.push(Ref::Qualified(path.clone(), sel.sel.name.clone()));
                    return false;
                }
            }
            collect(walk::expr_ref(&sel.x), imports, out);
            false
        }
        _ => true,
    });
}

/// A composite literal; `elided` is the type an elided literal type stands
/// for, as far as its syntax says. A bare-identifier key is a constant only
/// in an array, slice or map literal; anything else is taken for a struct
/// literal, whose keys name fields.
fn collect_lit(
    lit: &guff::ast::CompositeLit,
    elided: Option<&Expr>,
    imports: &HashMap<String, String>,
    out: &mut Vec<Ref>,
) {
    fn elem(ty: Option<&Expr>) -> Option<&Expr> {
        match ty? {
            Expr::ArrayType(a) => Some(&a.elt),
            Expr::MapType(m) => Some(&m.value),
            _ => None,
        }
    }
    fn key_ty(ty: Option<&Expr>) -> Option<&Expr> {
        match ty? {
            Expr::MapType(m) => Some(&m.key),
            _ => None,
        }
    }
    if let Some(t) = &lit.ty {
        collect(walk::expr_ref(t), imports, out);
    }
    let ty = lit.ty.as_deref().or(elided);
    let keys_are_values = matches!(ty, Some(Expr::ArrayType(_) | Expr::MapType(_)));
    let mut part = |e: &Expr, elided: Option<&Expr>, out: &mut Vec<Ref>| match e {
        Expr::CompositeLit(inner) if inner.ty.is_none() => collect_lit(inner, elided, imports, out),
        _ => collect(walk::expr_ref(e), imports, out),
    };
    for elt in &lit.elts {
        if let Expr::KeyValueExpr(kv) = elt {
            if keys_are_values || !matches!(&*kv.key, Expr::Ident(_)) {
                part(&kv.key, key_ty(ty), out);
            }
            part(&kv.value, elem(ty), out);
        } else {
            part(elt, elem(ty), out);
        }
    }
}

/// Answers for one pass; dependency syntax is shared process-wide.
#[derive(Default)]
pub(super) struct Facts {
    /// (package id, constant, iota) → uses.
    memo: HashMap<(String, String, bool), bool>,
    /// Import path → package, among the pass package's dependencies.
    deps: HashMap<String, Option<Arc<Package>>>,
}

impl Facts {
    /// [`find_dep`], memoized.
    pub(super) fn dep(&mut self, from: &Package, path: &str) -> Option<Arc<Package>> {
        self.deps
            .entry(path.to_string())
            .or_insert_with(|| find_dep(from, path))
            .clone()
    }

    /// `constantValueFact` of the package-level constant `name` of `pkg`, or
    /// `None` when its declaration cannot be read.
    pub(super) fn fact(&mut self, pkg: &Arc<Package>, name: &str) -> Option<ConstValueFact> {
        let syntax = syntax_of(pkg)?;
        syntax.consts.get(name)?;
        Some(ConstValueFact {
            bitwise: self.uses(pkg, &syntax, name, false),
            iota: self.uses(pkg, &syntax, name, true),
        })
    }

    fn uses(&mut self, pkg: &Arc<Package>, syntax: &DepSyntax, name: &str, iota: bool) -> bool {
        let key = (pkg.id.clone(), name.to_string(), iota);
        if let Some(&v) = self.memo.get(&key) {
            return v;
        }
        // A cycle is a type error; answering false while in progress ends it.
        self.memo.insert(key.clone(), false);
        let v = match syntax.value(name) {
            Some((fi, expr)) => self.expr_uses(pkg, syntax, fi, expr, iota),
            None => false,
        };
        self.memo.insert(key, v);
        v
    }

    fn expr_uses(
        &mut self,
        pkg: &Arc<Package>,
        syntax: &DepSyntax,
        fi: usize,
        expr: &Expr,
        iota: bool,
    ) -> bool {
        let (imports, dots) = &syntax.imports[fi];
        let mut refs = Vec::new();
        collect(walk::expr_ref(expr), imports, &mut refs);
        for r in refs {
            let hit = match r {
                Ref::Bitwise => !iota,
                Ref::Bare(n) => {
                    if syntax.consts.contains_key(&n) {
                        self.uses(pkg, syntax, &n, iota)
                    } else if syntax.others.contains(&n) {
                        false
                    } else if let Some(v) = self.dot_imported(pkg, dots, &n, iota) {
                        v
                    } else {
                        iota && n == "iota"
                    }
                }
                Ref::Qualified(path, n) => match resolve_import(pkg, &path) {
                    Some(dep) => match syntax_of(&dep) {
                        Some(s) if s.consts.contains_key(&n) => self.uses(&dep, &s, &n, iota),
                        _ => false,
                    },
                    None => false,
                },
            };
            if hit {
                return true;
            }
        }
        false
    }

    /// The answer for `name` when a dot-imported package exports a constant of
    /// that name.
    fn dot_imported(
        &mut self,
        pkg: &Arc<Package>,
        dots: &[String],
        name: &str,
        iota: bool,
    ) -> Option<bool> {
        if !guff_types::object::is_exported(name) {
            return None;
        }
        for path in dots {
            let Some(dep) = resolve_import(pkg, path) else {
                continue;
            };
            let Some(s) = syntax_of(&dep) else {
                continue;
            };
            if s.consts.contains_key(name) {
                return Some(self.uses(&dep, &s, name, iota));
            }
        }
        None
    }
}
