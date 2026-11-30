//! go1.27 `Checker.recordInstance` (go.dev/issue/79657): the instance of a
//! generic method selected as a method value or a method expression is
//! recorded with the receiver put back. A method value stores the declared
//! method's receiver (`recvold`); a method expression moves its first
//! parameter back to the receiver (`methodExprSentinel`).
//!
//! Every expectation was measured with go1.27.1's go/types (a small main that
//! prints each `Info.Instances` entry and its Signature's receiver).

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff::walk::{inspect, NodeRef};
use guff_types::{Checker, Config};

/// Every recorded instance as
/// `line:col name targs=[..] type=.. recv="name":type nparams=N tparams=N`,
/// sorted like the probe.
fn instances(src: &str) -> Vec<String> {
    let fset = FileSet::new();
    let mut file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    file.go_version = "go1.27".to_string();
    let mut idents = std::collections::HashMap::new();
    inspect(NodeRef::File(&file), |n| {
        if let Some(NodeRef::Ident(id)) = n {
            idents.insert(id.id(), (id.name.clone(), id.pos()));
        }
        true
    });
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    assert!(check.errors.is_empty(), "errors: {:?}", check.errors);
    let mut out: Vec<String> = check
        .info
        .instances
        .iter()
        .map(|(id, inst)| {
            let (name, pos) = &idents[id];
            let p = fset.position(Pos(pos.0));
            let targs: Vec<String> = inst.type_args.iter().map(|&t| check.type_str(t)).collect();
            let mut s = format!(
                "{}:{} {} targs=[{}] type={}",
                p.line,
                p.column,
                name,
                targs.join(" "),
                check.type_str(inst.typ)
            );
            if matches!(check.types.get(inst.typ), guff_types::TypeData::Signature(_)) {
                match guff_types::signature::signature_recv(&check.types, inst.typ) {
                    Some(r) => {
                        let rt = r.typ(&check.objects).map(|t| check.type_str(t)).unwrap_or_default();
                        s += &format!(" recv={:?}:{}", r.name(&check.objects), rt);
                    }
                    None => s += " recv=nil",
                }
                let np = guff_types::tuple::tuple_len(
                    &check.types,
                    guff_types::signature::signature_params(&check.types, inst.typ),
                );
                let nt = guff_types::signature::signature_type_params(&check.types, inst.typ)
                    .map(|l| l.list().len())
                    .unwrap_or(0);
                s += &format!(" nparams={} tparams={}", np, nt);
            }
            s
        })
        .collect();
    out.sort();
    out
}

const SRC: &str = include_str!("testdata/instances_recv.go");

/// The shapes: a method value (explicit and inferred), a method expression
/// (explicit and by reverse inference from the assignment), both on an
/// instance of a generic type, a promoted method (the value keeps the
/// declaring method's receiver, the expression gets the embedding type), a
/// pointer method expression, unnamed / no parameters (the method
/// expression's first parameter, and so the restored receiver, is unnamed),
/// a generic method passed as an inferred generic argument (to a generic and
/// to a non-generic callee, two instances' methods in one call), a partially
/// written instantiation completed by inference (callee and argument; the
/// instantiated identifier is under the index expression), a pointer
/// receiver, a variadic method expression, a method promoted from an embedded
/// instance, plain generic functions (no receiver), and the
/// receiver type `G[F]` of a method declaration (recorded like an
/// instantiation, go1.27 `collectRecv`). Non-generic `t.N` / `T.N` record
/// nothing.
#[test]
fn method_instances_get_their_receiver_back() {
    let want = [
        "11:9 G targs=[F] type=G[F]",
        "19:8 M targs=[int] type=func(p int) int recv=\"t\":T nparams=1 tparams=0",
        "20:8 M targs=[int] type=func(p int) int recv=\"t\":T nparams=1 tparams=0",
        "21:8 M targs=[int] type=func(p int) int recv=\"t\":T nparams=1 tparams=0",
        "22:29 M targs=[int] type=func(p int) int recv=\"t\":T nparams=1 tparams=0",
        "24:15 W targs=[*string] type=func(p *string) (int, *string) recv=\"g\":G[int] nparams=1 tparams=0",
        "24:6 G targs=[int] type=G[int]",
        "25:13 W targs=[bool] type=func(p bool) (int, bool) recv=\"g\":G[int] nparams=1 tparams=0",
        "25:6 G targs=[int] type=G[int]",
        "27:8 M targs=[uint] type=func(p uint) uint recv=\"t\":T nparams=1 tparams=0",
        "28:8 M targs=[int8] type=func(p int8) int8 recv=\"t\":E nparams=1 tparams=0",
        "29:11 M targs=[int16] type=func(p int16) int16 recv=\"t\":*T nparams=1 tparams=0",
        "32:6 Gen targs=[int] type=func(x int) int recv=nil nparams=1 tparams=0",
        "33:6 Gen targs=[int] type=func(x int) int recv=nil nparams=1 tparams=0",
        "42:8 U targs=[int] type=func(int) recv=\"\":T nparams=1 tparams=0",
        "43:8 Z targs=[int] type=func() recv=\"\":T nparams=0 tparams=0",
        "44:8 U targs=[int] type=func(int) recv=\"t\":T nparams=1 tparams=0",
        "55:10 Gen targs=[int] type=func(x int) int recv=nil nparams=1 tparams=0",
        "55:6 app targs=[int] type=func(f func(int) int, a int) int recv=nil nparams=2 tparams=0",
        "56:12 M targs=[int] type=func(p int) int recv=\"t\":T nparams=1 tparams=0",
        "56:6 app targs=[int] type=func(f func(int) int, a int) int recv=nil nparams=2 tparams=0",
        "57:14 M targs=[int] type=func(p int) int recv=\"t\":T nparams=1 tparams=0",
        "57:2 app2 targs=[int] type=func(f func(T, int) int) recv=nil nparams=1 tparams=0",
        "58:9 M targs=[int] type=func(p int) int recv=\"t\":T nparams=1 tparams=0",
        "59:7 Gen targs=[int] type=func(x int) int recv=nil nparams=1 tparams=0",
        "74:9 Box targs=[X] type=Box[X]",
        "76:17 Box targs=[int] type=Box[int]",
        "82:8 Gen2 targs=[int string] type=func(a int, b string) recv=nil nparams=2 tparams=0",
        "83:2 Gen2 targs=[int string] type=func(a int, b string) recv=nil nparams=2 tparams=0",
        "84:10 Pair targs=[int string] type=func(a int, b string) recv=\"t\":T nparams=2 tparams=0",
        "85:4 Pair targs=[int string] type=func(a int, b string) recv=\"t\":T nparams=2 tparams=0",
        "86:8 G targs=[int] type=G[int]",
        "88:8 PM targs=[int] type=func(p int) recv=\"t\":*T nparams=1 tparams=0",
        "89:8 V targs=[int] type=func(p ...int) recv=\"t\":T nparams=1 tparams=0",
        "90:11 V targs=[int] type=func(p ...int) recv=\"t\":*T nparams=1 tparams=0",
        "92:9 Id targs=[string] type=func(p string) int recv=\"b\":Box[int] nparams=1 tparams=0",
        "93:9 Id targs=[string] type=func(p string) int recv=\"b\":EB nparams=1 tparams=0",
        "94:8 Box targs=[int] type=Box[int]",
        "95:8 Box targs=[bool] type=Box[bool]",
        "96:10 Id targs=[string] type=func(p string) int recv=\"b\":Box[int] nparams=1 tparams=0",
        "96:16 Id targs=[string] type=func(p string) bool recv=\"b\":Box[bool] nparams=1 tparams=0",
    ];
    assert_eq!(instances(SRC), want);
}

/// A generic function argument instantiated by inference has its
/// instantiated type recorded (`arguments` → `check.record(arg)`), not the
/// generic signature it was evaluated with.
#[test]
fn inferred_generic_arguments_record_the_instantiated_type() {
    let fset = FileSet::new();
    let mut file = parse_file(&fset, "a.go", SRC.as_bytes(), Mode::NONE).expect("parse");
    file.go_version = "go1.27".to_string();
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file.clone()]);
    let mut got = Vec::new();
    inspect(NodeRef::File(&file), |n| {
        if let Some(NodeRef::CallExpr(c)) = n {
            for a in &c.args {
                let p = fset.position(a.pos());
                if p.line < 55 || matches!(a, guff::ast::Expr::BasicLit(_) | guff::ast::Expr::CompositeLit(_)) {
                    continue;
                }
                let typ = check.info.types.get(&a.id()).map(|tv| check.type_str(tv.typ));
                got.push(format!(
                    "{}:{} {} {}",
                    p.line,
                    p.column,
                    guff_types::exprstring::expr_string(a),
                    typ.unwrap_or_default()
                ));
            }
        }
        true
    });
    let want = [
        "55:10 Gen func(x int) int",
        "56:10 t.M func(p int) int",
        "57:12 T.M func(t T, p int) int",
        "58:7 t.M func(p int) int",
        "59:7 Gen func(x int) int",
        "82:8 Gen2[int] func(a int, b string)",
        "84:8 t.Pair[int] func(a int, b string)",
        "96:8 a.Id func(p string) int",
        "96:14 b.Id func(p string) bool",
    ];
    assert_eq!(got, want);
}

/// The first parameter of a method expression's signature is named only when
/// the method's first parameter is (with `_` for an unnamed receiver), so the
/// signature never mixes named and unnamed parameters (go/types `selector`).
#[test]
fn method_expression_first_parameter_name() {
    let src = r#"package p

type T struct{}

func (t T) N(int)     {}
func (t T) N2(x int)  {}
func (T) N3(x int)    {}
func (t T) N4()       {}
func (t T) N5(_ int)  {}

var _ int = T.N
var _ int = T.N2
var _ int = T.N3
var _ int = T.N4
var _ int = T.N5
"#;
    let fset = FileSet::new();
    let file = parse_file(&fset, "b.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    let got: Vec<String> = check
        .errors
        .iter()
        .map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            format!("{}:{}: {}", p.line, p.column, e.msg)
        })
        .collect();
    let want = [
        "11:13: cannot use T.N (value of type func(T, int)) as int value in variable declaration",
        "12:13: cannot use T.N2 (value of type func(t T, x int)) as int value in variable declaration",
        "13:13: cannot use T.N3 (value of type func(_ T, x int)) as int value in variable declaration",
        "14:13: cannot use T.N4 (value of type func(T)) as int value in variable declaration",
        "15:13: cannot use T.N5 (value of type func(t T, _ int)) as int value in variable declaration",
    ];
    assert_eq!(got, want);
}

