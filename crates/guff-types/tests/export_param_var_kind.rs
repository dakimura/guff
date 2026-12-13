//! x/tools v0.53 `internal/gcimporter/ureader.go` `param(kind)`: every
//! variable of an imported signature carries its role — `ParamVar` for
//! parameters, `ResultVar` for results and `RecvVar` for receivers (v0.52
//! left them all `ParamVar`). Exercised over unified export data from
//! `go list -export` so the method, generic-method (Go 1.27 methods with
//! their own type parameters, `read_generic_method`) and interface paths of
//! the reader are all covered. Expected kinds are x/tools v0.53.0
//! `gcexportdata.Read` on the same source.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use guff::ast::File;
use guff::parser::{parse_file, Mode};
use guff::position::FileSet;

use guff_exportdata::ExportImporter;
use guff_types::arena::{ObjectData, TypeData};
use guff_types::scope::lookup as scope_lookup;
use guff_types::{Checker, Config, ObjectId, TypeId, VarKind};

fn go_available() -> bool {
    Command::new("go")
        .arg("version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

const SRC: &str = r#"
package kinds

func F(a int, b ...string) (r int, err error) { return 0, nil }

func G(int, _ string) bool { return false }

func H() {}

type T struct{}

func (t *T) M(x int) (y int) { return x }

func (T) N() {}

type I interface {
	M(x int) (y int)
}

type Box[E any] struct{ v E }

func (b *Box[E]) Get(k int) (v E) { return b.v }

func Gen[P any](p P) (q P) { return p }

func (T) GM[P any](p P, n int) (q P) { return p }

func (b *Box[E]) BM[P any](p P) (e E) { return b.v }

var FV func(a int) (b int)
"#;

fn build_archive(dir: &Path) -> PathBuf {
    fs::write(dir.join("go.mod"), "module example.com/kinds\n\ngo 1.27\n").unwrap();
    fs::write(dir.join("kinds.go"), SRC).unwrap();
    let out = Command::new("go")
        .args(["list", "-export", "-f", "{{.Export}}", "example.com/kinds"])
        .current_dir(dir)
        .env("GO111MODULE", "on")
        .output()
        .expect("go list -export");
    assert!(
        out.status.success(),
        "go list -export failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let export = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let dest = dir.join("kinds.a");
    fs::copy(&export, &dest).expect("copy .a");
    dest
}

fn parse(src: &str) -> File {
    let fset = FileSet::new();
    parse_file(&fset, "test.go", src.as_bytes(), Mode::NONE).expect("parse")
}

fn kind(check: &Checker, v: ObjectId) -> VarKind {
    match check.objects.get(v) {
        ObjectData::Var(v) => v.kind(),
        _ => panic!("not a var"),
    }
}

fn tuple_kinds(check: &Checker, t: Option<TypeId>) -> Vec<VarKind> {
    let Some(t) = t else { return Vec::new() };
    match check.types.get(t) {
        TypeData::Tuple(tup) => (0..tup.len()).map(|i| kind(check, tup.at(i))).collect(),
        _ => panic!("not a tuple"),
    }
}

/// (recv kind, param kinds, result kinds) of a signature.
fn sig_kinds(check: &Checker, sig: TypeId) -> (Option<VarKind>, Vec<VarKind>, Vec<VarKind>) {
    match check.types.get(sig) {
        TypeData::Signature(s) => (
            s.recv().map(|r| kind(check, r)),
            tuple_kinds(check, s.params()),
            tuple_kinds(check, s.results()),
        ),
        _ => panic!("not a signature"),
    }
}

fn func_sig(check: &Checker, f: ObjectId) -> TypeId {
    match check.objects.get(f) {
        ObjectData::Func(f) => f.typ().expect("func type"),
        _ => panic!("not a func"),
    }
}

fn obj_type(check: &Checker, o: ObjectId) -> TypeId {
    match check.objects.get(o) {
        ObjectData::TypeName(t) => t.typ().expect("type"),
        ObjectData::Var(v) => v.typ(),
        _ => panic!("unexpected object"),
    }
}

fn named_method(check: &Checker, named: TypeId, name: &str) -> ObjectId {
    match check.types.get(named) {
        TypeData::Named(n) => (0..n.num_methods())
            .map(|i| n.method(i))
            .find(|&m| m.name(&check.objects) == name)
            .expect("method"),
        _ => panic!("not named"),
    }
}

#[test]
fn imported_signature_vars_carry_their_role() {
    use VarKind::{Param, Recv, Result};
    if !go_available() {
        eprintln!("skipping: go not on PATH");
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let archive = build_archive(dir.path());

    let mut importer = ExportImporter::with_fset(FileSet::new());
    importer.set_path("example.com/kinds", archive);
    let mut check = Checker::new(Config::default());
    check.set_importer(Box::new(importer));
    let src = r#"
package main

import "example.com/kinds"

var _ = kinds.F
var _ = kinds.G
var _ = kinds.H
var _ = kinds.Gen[int]
var _ = kinds.FV
var _ kinds.T
var _ kinds.I
var _ kinds.Box[int]
"#;
    check.check_files(vec![parse(src)]);
    assert!(check.errors.is_empty(), "{:?}", check.errors);

    let pkg = check
        .packages
        .get(check.pkg)
        .imports()
        .iter()
        .copied()
        .find(|&p| check.packages.get(p).path() == "example.com/kinds")
        .expect("imported package");
    let scope = check.packages.get(pkg).scope();
    let look = |name: &str| scope_lookup(&check.scopes, scope, name).expect(name);

    // Plain functions: parameters (variadic included), results, the
    // unnamed and blank forms, and the empty tuples.
    assert_eq!(
        sig_kinds(&check, func_sig(&check, look("F"))),
        (None, vec![Param, Param], vec![Result, Result])
    );
    assert_eq!(
        sig_kinds(&check, func_sig(&check, look("G"))),
        (None, vec![Param, Param], vec![Result])
    );
    assert_eq!(sig_kinds(&check, func_sig(&check, look("H"))), (None, vec![], vec![]));
    // Generic function.
    assert_eq!(
        sig_kinds(&check, func_sig(&check, look("Gen"))),
        (None, vec![Param], vec![Result])
    );
    // A function-typed variable's signature goes through the same reader.
    assert_eq!(
        sig_kinds(&check, obj_type(&check, look("FV"))),
        (None, vec![Param], vec![Result])
    );

    // Methods of a named type (pointer and value receivers).
    let t = obj_type(&check, look("T"));
    assert_eq!(
        sig_kinds(&check, func_sig(&check, named_method(&check, t, "M"))),
        (Some(Recv), vec![Param], vec![Result])
    );
    assert_eq!(
        sig_kinds(&check, func_sig(&check, named_method(&check, t, "N"))),
        (Some(Recv), vec![], vec![])
    );

    // Generic methods (own type parameters) take the
    // `read_generic_method` path.
    assert_eq!(
        sig_kinds(&check, func_sig(&check, named_method(&check, t, "GM"))),
        (Some(Recv), vec![Param, Param], vec![Result])
    );

    // Method of a generic type, plain and generic.
    let b = obj_type(&check, look("Box"));
    assert_eq!(
        sig_kinds(&check, func_sig(&check, named_method(&check, b, "Get"))),
        (Some(Recv), vec![Param], vec![Result])
    );
    assert_eq!(
        sig_kinds(&check, func_sig(&check, named_method(&check, b, "BM"))),
        (Some(Recv), vec![Param], vec![Result])
    );

    // Interface method: the receiver was already `Recv`; its params and
    // results now carry their roles too.
    let i = obj_type(&check, look("I"));
    let iface = i.underlying(&check.types);
    let m = match check.types.get(iface) {
        TypeData::Interface(it) => (0..it.num_explicit_methods())
            .map(|k| it.explicit_method(k))
            .find(|&m| m.name(&check.objects) == "M")
            .expect("I.M"),
        _ => panic!("not an interface"),
    };
    assert_eq!(
        sig_kinds(&check, func_sig(&check, m)),
        (Some(Recv), vec![Param], vec![Result])
    );
}
