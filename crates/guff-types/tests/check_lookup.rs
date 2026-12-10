//! Chunk-20a tests: `Checker::implements` / `Checker::missing_method`.

use guff_types::{
    add_method, new_func, new_interface_type, new_named, new_param, new_signature_type, new_struct,
    new_type_name, BasicKind, Checker, Config,
};

/// Build `type T struct{}` (a Named over an empty struct) on the checker's
/// arenas, returning its `TypeId`.
fn empty_named(c: &mut Checker, name: &str) -> guff_types::TypeId {
    let empty = new_struct(&mut c.types, vec![], vec![]);
    let tn = new_type_name(&mut c.objects, name, None);
    new_named(&mut c.types, &mut c.objects, tn, Some(empty), vec![])
}

/// Add a niladic method `name()` to Named type `t`.
fn add_niladic_method(c: &mut Checker, t: guff_types::TypeId, name: &str) {
    let recv = new_param(&mut c.objects, "r", t);
    let sig = new_signature_type(&mut c.types, Some(recv), &[], &[], None, None, false);
    let m = new_func(&mut c.objects, name, Some(sig));
    add_method(&mut c.types, &c.objects, t, m);
}

/// Build `interface { <names...>() }` with niladic methods.
fn niladic_iface(c: &mut Checker, names: &[&str]) -> guff_types::TypeId {
    let mut methods = Vec::new();
    for name in names {
        let sig = new_signature_type(&mut c.types, None, &[], &[], None, None, false);
        methods.push(new_func(&mut c.objects, *name, Some(sig)));
    }
    new_interface_type(&mut c.types, methods, vec![])
}

#[test]
fn empty_interface_is_satisfied_by_anything() {
    let mut c = Checker::new(Config::default());
    let empty_iface = new_interface_type(&mut c.types, vec![], vec![]);
    let int = c.basic(BasicKind::Int);
    assert!(c.implements(int, empty_iface, false).is_ok());

    let t = empty_named(&mut c, "T");
    assert!(c.implements(t, empty_iface, false).is_ok());
}

#[test]
fn named_type_with_method_implements_one_method_interface() {
    let mut c = Checker::new(Config::default());
    let t = empty_named(&mut c, "T");
    add_niladic_method(&mut c, t, "M");

    let iface = niladic_iface(&mut c, &["M"]);
    assert!(c.implements(t, iface, false).is_ok());
    assert!(c.missing_method(t, iface, true).is_none());
}

#[test]
fn type_lacking_method_does_not_implement() {
    let mut c = Checker::new(Config::default());
    // T has no methods at all.
    let t = empty_named(&mut c, "T");
    let iface = niladic_iface(&mut c, &["M"]);

    let res = c.implements(t, iface, false);
    assert!(res.is_err());
    let cause = res.unwrap_err();
    assert!(cause.contains("missing method M"), "cause was: {cause}");

    // missing_method pinpoints M.
    let mm = c.missing_method(t, iface, true).expect("M is missing");
    assert_eq!(mm.method.name(&c.objects), "M");
    assert!(!mm.wrong_type); // absent, not wrong signature
}

#[test]
fn type_with_different_method_does_not_implement() {
    let mut c = Checker::new(Config::default());
    let t = empty_named(&mut c, "T");
    add_niladic_method(&mut c, t, "N"); // has N, not M
    let iface = niladic_iface(&mut c, &["M"]);

    assert!(c.implements(t, iface, false).is_err());
}

#[test]
fn non_interface_target_is_not_implemented() {
    let mut c = Checker::new(Config::default());
    let t = empty_named(&mut c, "T");
    let int = c.basic(BasicKind::Int);
    let res = c.implements(t, int, false);
    assert!(res.is_err());
    assert!(res.unwrap_err().contains("not an interface"));
}

#[test]
fn implements_bool_wrapper_matches() {
    let mut c = Checker::new(Config::default());
    let t = empty_named(&mut c, "T");
    add_niladic_method(&mut c, t, "M");
    let iface = niladic_iface(&mut c, &["M"]);
    assert!(c.implements_bool(t, iface));

    let t2 = empty_named(&mut c, "T2");
    assert!(!c.implements_bool(t2, iface));
}

/// `implements_ok` skips rendering the cause (and the lookups that only pick
/// its wording); it must answer exactly like `implements(..).is_ok()` for
/// every failure shape: missing / wrong-name (case-folded retry) / wrong
/// signature / pointer receiver / field, interface-to-interface, type sets
/// with and without the missing `~`, comparable, empty type sets, and a
/// non-interface target.
#[test]
fn implements_ok_matches_implements_is_ok() {
    use guff::parser::{parse_file, Mode};
    use guff::position::FileSet;
    use guff_types::check_lookup::{implements, implements_ok};
    use guff_types::scope::lookup as scope_lookup;

    let src = r#"package p

type MyInt int
type Str string
type F struct{ M int }
type Low struct{}
func (Low) m() {}
type Upper struct{}
func (Upper) MM() {}
type Wrong struct{}
func (Wrong) M(int) {}
type Ptr struct{}
func (*Ptr) M() {}
type Ok struct{}
func (Ok) M() {}
type E struct{}
func (E) Error() string { return "" }
type Sub interface{ M(); N() }
type Other interface{ N() }
type Emb struct{ Ok }

type IM interface{ M() }
type IMM interface{ MM() }
type IErr interface{ Error() string }
type Ints interface{ int | int64 }
type TInts interface{ ~int | ~int64 }
type Strs interface{ string }
type Cmp interface{ comparable }
type Empty interface{ int; string }
type Ment interface{ MyInt | []MyInt }
type Fn func()

var (
	vMyInt MyInt
	vStr Str
	vF F
	vLow Low
	vUpper Upper
	vWrong Wrong
	vPtr Ptr
	vPPtr *Ptr
	vOk Ok
	vE E
	vPE *E
	vSub Sub
	vOther Other
	vEmb Emb
	vInt int
	vInt64 int64
	vString string
	vSlice []int
	vMap map[string]int
	vFn Fn
	vAny any
	vErr error
	vIM IM
)
"#;
    let fset = FileSet::new();
    let file = parse_file(&fset, "test.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut c = Checker::new(Config::default());
    c.check_files(vec![file]);
    assert!(c.errors.is_empty(), "{:?}", c.errors.iter().map(|e| &e.msg).collect::<Vec<_>>());
    let scope = c.packages.get(c.pkg).scope();
    let typ_of = |c: &Checker, name: &str| {
        let obj = scope_lookup(&c.scopes, scope, name).expect(name);
        obj.typ(&c.objects).expect(name)
    };
    let vs = [
        "vMyInt", "vStr", "vF", "vLow", "vUpper", "vWrong", "vPtr", "vPPtr", "vOk", "vE", "vPE",
        "vSub", "vOther", "vEmb", "vInt", "vInt64", "vString", "vSlice", "vMap", "vFn", "vAny",
        "vErr", "vIM",
    ];
    let ts = [
        "IM", "IMM", "IErr", "Ints", "TInts", "Strs", "Cmp", "Empty", "Ment", "Sub", "Other",
        "MyInt",
    ];
    let (mut yes, mut no) = (0, 0);
    for v in vs {
        for t in ts {
            for constraint in [false, true] {
                let vt = typ_of(&c, v);
                let tt = typ_of(&c, t);
                // `implements_ok` first, so it cannot lean on lazy state that
                // only the cause path (which does more lookups) fills in.
                let got = implements_ok(&mut c.types, &c.objects, &c.packages, vt, tt, constraint);
                let want =
                    implements(&mut c.types, &c.objects, &c.packages, vt, tt, constraint).is_ok();
                assert_eq!(got, want, "{v} {t} constraint={constraint}");
                if want {
                    yes += 1;
                } else {
                    no += 1;
                }
            }
        }
    }
    // Both answers are exercised (not a vacuous all-false matrix).
    assert!(yes >= 40 && no >= 300, "yes={yes} no={no}");
}
