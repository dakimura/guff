//! go/types' `varType` / `validVarType` and `declaredType`'s generic check:
//!
//! - A constraint interface (`comparable`, `~int`, `int | string`, a named or
//!   aliased one, an instance of a generic one, or one embedding any of
//!   these) used as the type of a variable, field (embedded too), parameter,
//!   result, element, map key, pointer base, channel element, type argument,
//!   type assertion, type-switch case, `make`/`new` argument or `[...]T`
//!   element reports `cannot use type T outside a type constraint: …`, at the
//!   type expression, from a delayed action (`check.later`) — so after the
//!   immediate errors of the same declaration. A type parameter and a
//!   method-set interface are accepted.
//! - A generic type used without instantiation in any `typ` position (the
//!   above, plus type declarations and constraints) reports `cannot use
//!   generic type G[T any] without instantiation`.
//! - A conversion to a constraint interface reports `cannot use interface T
//!   in conversion (…)` at the call and keeps the argument's operand
//!   (`_ = C(nil)` goes on to report the untyped nil).
//! - `make` of a non-makeable type is an `invalid argument:` and names the
//!   argument expression (`(int)`), not its type.
//! - A type-switch case whose (only) type is invalid leaves the clause
//!   variable invalid, so its uses report nothing more.
//! - When the type probe of a callee or `new` argument fails and the operand
//!   is evaluated again as a value, the probe's delayed actions are dropped:
//!   each error is reported once.
//!
//! Not covered here: `validRecv` (`invalid receiver type C (pointer or
//! interface type)`) is tested in `valid_recv.rs`; `nonGeneric`'s `cannot use
//! generic type G without instantiation` for an operand (`(*G)(nil)`,
//! `new(G)`) is not ported.
//!
//! `types_var_type.errs` is every error go1.27.1's go/types reports for the
//! fixture (`Config.Error`), in report order.

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};

use guff_types::{Checker, Config};

fn errors(src: &str) -> Vec<String> {
    let fset = FileSet::new();
    let mut file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    file.go_version = "go1.27".to_string();
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    check
        .errors
        .iter()
        .flat_map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            let msg = format!("a.go:{}:{}: {}", p.line, p.column, e.msg);
            msg.lines().map(str::to_string).collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn var_type_and_generic_without_instantiation_match_go_types() {
    let got = errors(include_str!("testdata/types_var_type.go"));
    let want: Vec<String> = include_str!("testdata/types_var_type.errs")
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(got, want);
    assert_eq!(got.len(), 82);
}

/// Valid uses: type parameters (also behind a pointer, in `new`), method-set
/// interfaces, constraint interfaces in constraint position, instances.
#[test]
fn valid_var_types_report_nothing() {
    let src = "package p\n\
        type C interface{ ~int }\n\
        type M interface{ m() }\n\
        type G[T any] struct{ v T }\n\
        type K[T comparable] map[T]int\n\
        var _ M\n\
        var _ any\n\
        var _ error\n\
        var _ G[int]\n\
        var _ K[string]\n\
        var _ interface{ M; error }\n\
        func f[T C, P interface{ *T }, Q comparable](a T, b P, c ...Q) (T, *T) {\n\
        \tvar _ []T\n\
        \t_ = new(T)\n\
        \t_ = make(map[Q]T)\n\
        \tvar x any = a\n\
        \t_, _ = x.(T)\n\
        \t_ = M(nil)\n\
        \treturn a, nil\n\
        }\n\
        type S struct{ m M; g *G[M] }\n";
    let got = errors(src);
    assert!(got.is_empty(), "{got:?}");
}
