//! `func_name_is` / `type_func_name_is` must answer exactly what comparing the
//! rendered `func_name` / `type_func_name` would. They exist only so hot
//! "is this a call to X?" checks stop allocating; a single disagreement would
//! silently change which calls every analyzer recognises.

use guff::parser::{parse_file, Mode};
use guff::position::FileSet;
use guff_analysis::code::{
    func_name, func_name_in_package, func_name_is, type_func_name, type_func_name_is,
};
use guff_types::arena::ObjectData;
use guff_types::{Checker, Config};

const SRC: &str = r#"package p

type T struct{}
type I interface{ M(); N() int }
type G[X any] struct{ x X }
type A = T

func F()                {}
func (T) V()            {}
func (*T) P()           {}
func (g G[X]) Gv() X    { return g.x }
func (g *G[X]) Gp()     {}
func H[X any](x X) X    { return x }

func use_(i I, g G[int]) { i.M(); _ = i.N(); _ = g.Gv(); g.Gp(); _ = H(1); var a A; a.V() }
func useErr(e error) string { return e.Error() } // universe method: no package
"#;

fn mutations(s: &str) -> Vec<String> {
    let mut out = vec![
        String::new(),
        s.to_string(),
        format!("{s}x"),
        format!("x{s}"),
        format!("({s})"),
        s.replace('.', "/"),
        s.replace('*', ""),
        s.replace("(", "(*"),
        format!("(interface).{s}"),
        format!("(*{s}).{s}"),
        "interface".to_string(),
        "(interface).M".to_string(),
        "(interface).N".to_string(),
        "().V".to_string(),
        ".F".to_string(),
        "F".to_string(),
    ];
    for i in 0..s.len() {
        if s.is_char_boundary(i) {
            out.push(s[..i].to_string());
            out.push(s[i..].to_string());
        }
    }
    out
}

fn check(path: &str) {
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", SRC.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    check.packages.get_mut(check.pkg).set_path(path);
    check.check_files(vec![file]);

    let mut funcs = 0;
    let mut in_package_hits = 0;
    assert!(check.errors.is_empty(), "{:?}", check.errors);
    let mut objs: Vec<_> = check.info.defs.values().filter_map(|o| *o).collect();
    objs.extend(check.info.uses.values().copied());
    for obj in objs {
        if !matches!(check.objects.get(obj), ObjectData::Func(_)) {
            continue;
        }
        funcs += 1;
        let plain = func_name(&check.objects, &check.packages, obj);
        let typed = type_func_name(&check.types, &check.objects, &check.packages, obj);
        // `func_name_in_package(.., p) == Some(n)` iff the rendered name is `p.n`.
        for p in ["example.com/p", "example.com", "example", "p", "com/p", "x"] {
            match func_name_in_package(&check.objects, &check.packages, obj, p) {
                Some(n) => {
                    in_package_hits += 1;
                    assert_eq!(plain, format!("{p}.{n}"), "in_package {p:?}");
                }
                None => assert!(
                    plain.strip_prefix(p).and_then(|r| r.strip_prefix('.'))
                        .is_none_or(|n| n != obj.name(&check.objects)),
                    "in_package {p:?} missed {plain:?}"
                ),
            }
        }
        for want in mutations(&plain).iter().chain(mutations(&typed).iter()) {
            assert_eq!(
                func_name_is(&check.objects, &check.packages, obj, want),
                plain == *want,
                "func_name {plain:?} vs {want:?}"
            );
            assert_eq!(
                type_func_name_is(&check.types, &check.objects, &check.packages, obj, want),
                typed == *want,
                "type_func_name {typed:?} vs {want:?}"
            );
        }
    }
    // F V P Gv Gp H M N use_ useErr declared, plus the instantiated methods and error.Error used.
    assert!(funcs >= 10, "only {funcs} func objects visited");
    // Every declared function of a pathed package is found under its path.
    assert_eq!(in_package_hits > 0, !path.is_empty(), "{in_package_hits} in_package hits");
}

#[test]
fn name_is_agrees_with_rendered_name_in_a_pathed_package() {
    check("example.com/p");
}

/// An empty package path renders the bare name; the comparison must too.
#[test]
fn name_is_agrees_with_rendered_name_without_a_path() {
    check("");
}

/// V9-14 rewrote `func_name` / `type_func_name` to fill one exact-capacity
/// buffer instead of `format!` over a separately rendered receiver. Every
/// analyzer keys rule tables by these strings, so they must stay byte-identical
/// to the old rendering: `"{path}.{name}"` and `"({type_string(recv)}).{name}"`
/// (`"interface"` for interface receivers).
fn old_renderings_agree(path: &str) {
    use guff_types::arena::TypeData;
    use guff_types::typestring::type_string;

    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", SRC.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    check.packages.get_mut(check.pkg).set_path(path);
    check.check_files(vec![file]);
    assert!(check.errors.is_empty(), "{:?}", check.errors);

    let mut objs: Vec<_> = check.info.defs.values().filter_map(|o| *o).collect();
    objs.extend(check.info.uses.values().copied());
    let (mut methods, mut funcs) = (0, 0);
    for obj in objs {
        if !matches!(check.objects.get(obj), ObjectData::Func(_)) {
            continue;
        }
        let name = obj.name(&check.objects);
        let old_plain = match obj.pkg(&check.objects) {
            Some(pkg) if !check.packages.get(pkg).path().is_empty() => {
                format!("{}.{name}", check.packages.get(pkg).path())
            }
            _ => name.to_string(),
        };
        assert_eq!(func_name(&check.objects, &check.packages, obj), old_plain);

        let recv = obj
            .typ(&check.objects)
            .and_then(|sig| guff_types::signature::signature_recv(&check.types, sig));
        let old_typed = match recv {
            None => {
                funcs += 1;
                old_plain
            }
            Some(recv) => {
                methods += 1;
                let rt = recv.typ(&check.objects).unwrap();
                let resolved = guff_types::alias::unalias_readonly(&check.types, rt);
                let recv_str = match check.types.get(resolved) {
                    TypeData::Interface(_) => "interface".to_string(),
                    _ => type_string(&check.types, &check.objects, &check.packages, rt, None),
                };
                format!("({recv_str}).{name}")
            }
        };
        assert_eq!(
            type_func_name(&check.types, &check.objects, &check.packages, obj),
            old_typed
        );
    }
    // Methods: V P Gv Gp M N Error (plus instances); functions: F H use_ useErr.
    assert!(methods >= 7 && funcs >= 4, "methods={methods} funcs={funcs}");
}

#[test]
fn rendering_matches_the_old_format_in_a_pathed_package() {
    old_renderings_agree("example.com/p");
}

#[test]
fn rendering_matches_the_old_format_without_a_path() {
    old_renderings_agree("");
}
