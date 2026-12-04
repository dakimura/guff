//! Binary and comparison operators: `matchTypes` (with its `mayConvert`
//! guard), `binary`'s mismatch report, `check.op`, `comparison`'s
//! errOp/cause and the switch-case form, and `implicitTypeAndValue` for
//! interface and nilable targets.
//!
//! Both fixtures were produced by go1.27.1's go/types: the `.errs` file is
//! every reported error (`Config.Error`), the `.types` file the recorded
//! type (`Info.Types`) of every basic literal and `nil`.

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff::walk::{inspect, NodeRef};

use guff_types::{Checker, Config};

fn check(src: &str) -> (Checker, std::sync::Arc<FileSet>, guff::ast::File) {
    let fset = FileSet::new();
    let mut file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    file.go_version = "go1.27".to_string();
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file.clone()]);
    (check, fset, file)
}

#[test]
fn binary_and_comparison_errors_match_go_types() {
    let (check, fset, _) = check(include_str!("testdata/types_binary_mismatch.go"));
    let got: Vec<String> = check
        .errors
        .iter()
        .map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            format!("a.go:{}:{}: {}", p.line, p.column, e.msg)
        })
        .collect();
    let want: Vec<String> = include_str!("testdata/types_binary_mismatch.errs")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got, want);
}

/// An untyped operand meeting an empty interface takes its default type, and
/// `nil` stays `untyped nil` against pointers, funcs, slices, maps, chans and
/// interfaces (go.dev/issue/13061) — in comparisons, assignments, calls and
/// switch cases alike.
#[test]
fn untyped_nil_and_default_types_are_recorded_as_go_types_does() {
    let (check, fset, file) = check(include_str!("testdata/types_untyped_nil_default.go"));
    assert!(check.errors.is_empty(), "{:?}", check.errors);
    let mut got = Vec::new();
    inspect(NodeRef::File(&file), |n| {
        let (id, pos) = match n {
            Some(NodeRef::BasicLit(b)) => (b.id, b.value_pos),
            Some(NodeRef::Ident(i)) if i.name == "nil" => (i.id(), i.name_pos),
            _ => return true,
        };
        let p = fset.position(pos);
        let typ = match check.info.types.get(&id) {
            Some(tv) => check.type_str(tv.typ),
            None => "<none>".to_string(),
        };
        got.push(format!("{}:{} {}", p.line, p.column, typ));
        true
    });
    let want: Vec<String> = include_str!("testdata/types_untyped_nil_default.types")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got, want);
}
