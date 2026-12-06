//! `cgocall` — check for invalid cgo pointer passing.
//!
//! Port of x/tools v0.52 `go/analysis/passes/cgocall`. The analyzer does not
//! look at the package's own syntax: the files a pass sees for a cgo package
//! are the *cooked* ones cmd/cgo wrote (`C.f(x)` is gone, replaced by
//! `_Cfunc_f` calls and pointer-check closures). Upstream re-parses each raw
//! source file that imports `"C"` (found through the `//line` directive at
//! the top of the cooked file) and type-checks it against the cooked package
//! ([`type_check_cgo_source_files`]). Everything about the result follows
//! from that synthetic check, and is ported as is:
//!
//! - the raw file dot-imports the cooked package, so only *exported*
//!   package-level names resolve; an unexported package-level var, func or
//!   type (and a method receiver of an unexported type) is undefined there,
//!   its type invalid, and the call is not reported;
//! - the argument is not unparenthesized (`C.f((unsafe.Pointer(&c)))` has the
//!   type `unsafe.Pointer` and passes).

use std::collections::HashSet;
use std::sync::OnceLock;

use guff::ast::{
    BasicLit, CallExpr, Decl, Expr, File, GenDecl, Ident, ImportSpec, Spec, UnaryExpr,
};
use guff::token::Token;
use guff::walk::{self, NodeRef};
use guff_analysis::{AnalysisResult, Analyzer, Pass, RunError, RunFn};
use guff_types::arena::{ObjectArena, ObjectData, TypeArena, TypeData};
use guff_types::basic::BasicKind;
use guff_types::{Checker, Config, Info, TypeId};

use crate::govet_util::imports_package;

const MESSAGE: &str = "possibly passing Go type with embedded pointer to C";

/// The import path the synthetic files use for the cooked package.
const THIS_PKG: &str = "·this·";

fn run(pass: &mut Pass<'_>) -> Result<Option<AnalysisResult>, RunError> {
    // `typesinternal.Imports(pass.Pkg, "runtime/cgo")`: a cooked cgo package
    // imports it from `_cgo_gotypes.go`. A raw `import "C"` stands in when
    // the loader could not get the cooked files (no cgo toolchain): the files
    // are then the raw ones, and the re-parse below finds the same thing.
    if !imports_package(pass, "runtime/cgo") && !has_import_c(pass) {
        return Ok(None);
    }
    let Some(checked) = type_check_cgo_source_files(pass)? else {
        return Ok(None);
    };
    let mut pending: Vec<u32> = Vec::new();
    for file in &checked.files {
        check_cgo(&checked, file, &mut pending);
    }
    for pos in pending {
        pass.reportf(pos, MESSAGE);
    }
    Ok(None)
}

fn has_import_c(pass: &Pass<'_>) -> bool {
    pass.files()
        .iter()
        .flat_map(|f| &f.imports)
        .any(|spec| guff_types::resolver::validated_import_path(&spec.path.value).is_ok_and(|p| p == "C"))
}

/// The synthetic files and what their check left behind.
struct CgoCheck {
    files: Vec<File>,
    info: Info,
    types: TypeArena,
    objects: ObjectArena,
}

impl CgoCheck {
    fn type_of(&self, e: &Expr) -> Option<TypeId> {
        self.info.types.get(&e.id()).map(|tv| tv.typ)
    }

    fn is_unsafe_pointer(&self, e: &Expr) -> bool {
        self.type_of(e).is_some_and(|t| {
            matches!(
                self.types.get(t.underlying(&self.types)),
                TypeData::Basic(b) if b.kind() == BasicKind::UnsafePointer
            )
        })
    }
}

fn check_cgo(c: &CgoCheck, file: &File, pending: &mut Vec<u32>) {
    walk::inspect(NodeRef::File(file), |n| {
        let Some(NodeRef::CallExpr(call)) = n else {
            return true;
        };
        // Is this a C.f() call? (`ast.Unparen(call.Fun)`, but not `sel.X`.)
        let name = match crate::expreq::unparen(&call.fun) {
            Expr::SelectorExpr(sel) => match sel.x.as_ref() {
                Expr::Ident(id) if id.name == "C" => sel.sel.name.as_str(),
                _ => "",
            },
            _ => "",
        };
        if name.is_empty() || name == "CBytes" {
            return true;
        }
        check_args(c, call, pending);
        true
    });
}

fn check_args(c: &CgoCheck, call: &CallExpr, pending: &mut Vec<u32>) {
    for arg in &call.args {
        if !type_ok_for_cgo_call(c, cgo_base_type(c, arg), &mut HashSet::new()) {
            pending.push(arg.pos().0 as u32);
            break;
        }
        // Check for passing the address of a bad type.
        let mut arg = arg;
        if let Expr::CallExpr(conv) = arg {
            if conv.args.len() == 1 && c.is_unsafe_pointer(&conv.fun) {
                arg = &conv.args[0];
            }
        }
        if let Expr::UnaryExpr(UnaryExpr { op: Token::AND, x, .. }) = arg {
            if !type_ok_for_cgo_call(c, cgo_base_type(c, x), &mut HashSet::new()) {
                pending.push(arg.pos().0 as u32);
                break;
            }
        }
    }
}

/// `cgoBaseType`: look through `unsafe.Pointer(x)` and
/// `*(*unsafe.Pointer)(unsafe.Pointer(&x))` to `x`. No unparenthesizing.
fn cgo_base_type(c: &CgoCheck, arg: &Expr) -> Option<TypeId> {
    match arg {
        Expr::CallExpr(call) => {
            if call.args.len() == 1 && c.is_unsafe_pointer(&call.fun) {
                return cgo_base_type(c, &call.args[0]);
            }
        }
        Expr::StarExpr(star) => {
            if let Some(x) = star_unsafe_pointer_operand(c, &star.x) {
                return cgo_base_type(c, x);
            }
        }
        _ => {}
    }
    c.type_of(arg)
}

/// For `*(*unsafe.Pointer)(unsafe.Pointer(&v))` given its `X`, the `v`.
fn star_unsafe_pointer_operand<'e>(c: &CgoCheck, x: &'e Expr) -> Option<&'e Expr> {
    let Expr::CallExpr(call) = x else { return None };
    if call.args.len() != 1 {
        return None;
    }
    // Here arg is *f(v).
    let t = c.type_of(&call.fun)?;
    let TypeData::Pointer(ptr) = c.types.get(t.underlying(&c.types)) else {
        return None;
    };
    // Here arg is *(*p)(v)
    let elem = ptr.elem().underlying(&c.types);
    if !matches!(c.types.get(elem), TypeData::Basic(b) if b.kind() == BasicKind::UnsafePointer) {
        return None;
    }
    // Here arg is *(*unsafe.Pointer)(v)
    let Expr::CallExpr(call) = &call.args[0] else { return None };
    if call.args.len() != 1 || !c.is_unsafe_pointer(&call.fun) {
        return None;
    }
    // Here arg is *(*unsafe.Pointer)(unsafe.Pointer(v))
    let Expr::UnaryExpr(u) = &call.args[0] else { return None };
    if u.op != Token::AND {
        return None;
    }
    Some(&u.x)
}

/// `typeOKForCgoCall`: Go types with embedded pointers are not OK. `None`
/// (no type recorded) is OK.
fn type_ok_for_cgo_call(c: &CgoCheck, t: Option<TypeId>, seen: &mut HashSet<TypeId>) -> bool {
    let Some(t) = t else { return true };
    if !seen.insert(t) {
        return true;
    }
    match c.types.get(t.underlying(&c.types)) {
        TypeData::Chan(_) | TypeData::Map(_) | TypeData::Signature(_) | TypeData::Slice(_) => {
            false
        }
        TypeData::Pointer(p) => type_ok_for_cgo_call(c, Some(p.elem()), seen),
        TypeData::Array(a) => type_ok_for_cgo_call(c, Some(a.elem()), seen),
        TypeData::Struct(s) => (0..s.num_fields())
            .all(|i| type_ok_for_cgo_call(c, s.field(i).typ(&c.objects), seen)),
        _ => true,
    }
}

/// `typeCheckCgoSourceFiles`: re-parse each raw cgo source file of the
/// package, rewrite it so it declares nothing and dot-imports the cooked
/// package, and type-check the result. `None` when the package has no raw
/// file importing `"C"` or no type information.
fn type_check_cgo_source_files(pass: &Pass<'_>) -> Result<Option<CgoCheck>, RunError> {
    let pkg = pass.pkg();
    let (Some(artifacts), Some(predeclared), Some(info)) = (
        pkg.type_artifacts.as_ref(),
        pkg.predeclared.as_ref(),
        pass.types_info(),
    ) else {
        return Ok(None);
    };
    let fset = pass.fset();

    let mut import_map: rustc_hash::FxHashMap<String, guff_types::PackageId> =
        rustc_hash::FxHashMap::default();
    import_map.insert(THIS_PKG.to_string(), artifacts.type_pkg);
    let mut cgo_files: Vec<File> = Vec::new();
    for raw in pass.files() {
        // If raw is a cgo-generated file, its position reports the original
        // file, honoring //line directives (sic: Pos, not FileStart).
        let filename = fset.position(raw.package).filename;
        let mut f = guff::parser_interface::parse_file(
            fset,
            &filename,
            None,
            guff::parser::SKIP_OBJECT_RESOLUTION,
        )
        .map_err(|e| format!("can't parse raw cgo file: {e}"))?;
        if !f.imports.iter().any(|spec| spec.path.value == "\"C\"") {
            continue; // not a cgo file
        }

        // Record the original import map.
        for spec in &raw.imports {
            let path = unquote(&spec.path.value);
            let obj = match &spec.name {
                Some(name) => info.defs.get(&name.id).copied().flatten(),
                None => info.implicits.get(&spec.id).copied(),
            };
            if let Some(ObjectData::PkgName(pn)) = obj.map(|o| artifacts.objects.get(o)) {
                import_map.insert(path, pn.imported());
            }
        }

        // Add special dot-import declaration: import . "·this·"
        let this = ImportSpec {
            doc: None,
            name: Some(Ident::new_ident(".")),
            path: BasicLit {
                kind: Some(Token::STRING),
                value: format!("\"{THIS_PKG}\""),
                ..BasicLit::default()
            },
            comment: None,
            end_pos: Default::default(),
            id: 0,
        };
        let mut decls = vec![Decl::GenDecl(GenDecl {
            doc: None,
            tok_pos: Default::default(),
            tok: Some(Token::IMPORT),
            lparen: Default::default(),
            specs: vec![Spec::ImportSpec(this.clone())],
            rparen: Default::default(),
        })];
        f.imports.insert(0, this);

        // Transform declarations from the raw cgo file.
        for mut decl in std::mem::take(&mut f.decls) {
            match &mut decl {
                Decl::GenDecl(g) => match g.tok {
                    // Discard type declarations.
                    Some(Token::TYPE) => continue,
                    // Blank the declared var/const names.
                    Some(Token::VAR) | Some(Token::CONST) => {
                        for spec in &mut g.specs {
                            if let Spec::ValueSpec(vs) = spec {
                                for name in &mut vs.names {
                                    name.name = "_".into();
                                }
                            }
                        }
                    }
                    // Keep imports.
                    _ => {}
                },
                Decl::FuncDecl(fd) => {
                    // Blank the declared func name.
                    fd.name.name = "_".into();
                    // Turn a method receiver:  func (T) f(P) R {...}
                    // into regular parameter:  func _(T, P) R {...}
                    if let Some(recv) = fd.recv.take() {
                        let mut params = recv.list;
                        if let Some(p) = fd.ty.params.as_mut() {
                            params.append(&mut p.list);
                            p.list = params;
                        }
                    }
                }
                Decl::BadDecl(_) => {}
            }
            decls.push(decl);
        }
        f.decls = decls;
        cgo_files.push(f);
    }
    if cgo_files.is_empty() {
        return Ok(None); // nothing to do
    }

    // Type-check the synthetic files; errors are ignored.
    let conf = Config {
        fake_import_c: true,
        sizes: Some(pass.types_sizes()),
        go_version: artifacts.packages.get(artifacts.type_pkg).go_version().to_string(),
        ..Config::default()
    };
    let mut check = Checker::reopen(
        artifacts.types.clone(),
        artifacts.objects.clone(),
        artifacts.scopes.clone(),
        artifacts.packages.clone(),
        predeclared,
        import_map,
        conf,
    );
    check.packages.get_mut(check.pkg).set_path(pkg.pkg_path.clone());
    check.check_files(cgo_files);
    Ok(Some(CgoCheck {
        files: std::mem::take(&mut check.files),
        info: std::mem::take(&mut check.info),
        types: check.types,
        objects: check.objects,
    }))
}

/// `path, _ := strconv.Unquote(spec.Path.Value)`.
fn unquote(lit: &str) -> String {
    guff_types::resolver::validated_import_path(lit).unwrap_or_default()
}

pub fn analyzer() -> &'static Analyzer {
    static A: OnceLock<Analyzer> = OnceLock::new();
    A.get_or_init(|| Analyzer {
        name: "cgocall",
        doc: "check for invalid cgo pointer passing",
        url: "https://pkg.go.dev/golang.org/x/tools/go/analysis/passes/cgocall",
        run: run as RunFn,
        run_despite_errors: true,
        requires: vec![],
        fact_types: vec![],
    })
}
