mod support;

use std::sync::Arc;

use guff_analysis::SettingsBag;
use guff_runner::RunnerOptions;
use guff_style::{
    arangolint, asasalint, asciicheck, bidichk, canonicalheader, clickhouselint, containedctx,
    copyloopvar, cyclop, decorder, dogsled, embeddedstructfieldcheck, exhaustive, exhaustruct, exhaustruct_v5,
    exptostd, forbidigo, funcorder, funlen, gocheckcompilerdirectives, gochecknoglobals,
    gochecknoinits, gochecksumtype, gocognit, goconst, gocritic, gocyclo, goheader, goprintffuncname,
    gosec, gosmopolitan, grouper, iface, inamedparam, interfacebloat, intrange, iotamixing, ireturn,
    lll, loggercheck, maintidx, mnd, modernize, musttag, nakedret, nestif, nlreturn, noinlineerr,
    nonamedreturns, nosprintfhostport, paralleltest, perfsprint, prealloc, predeclared, ginkgolinter,
    promlinter, protogetter, reassign, recvcheck, sloglint, spancheck, tagalign, tagliatelle, testableexamples,
    testifylint, testpackage, thelper, tparallel, unconvert, unparam, unqueryvet, usestdlibvars,
    usetesting, varnamelen, wastedassign, whitespace, wsl, wsl_v5, zerologlint,
};

#[test]
fn gosec_flags_weak_crypto_rand_unsafe_and_blocklist_imports() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec", "bad.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    for needle in [
        "G101:",
        "G102:",
        "G103:",
        "G104:",
        "G106:",
        "G107:",
        "G108:",
        "G109:",
        "G110:",
        "G111:",
        "G112:",
        "G114:",
        "G122:",
        "G124:",
        "G203:",
        "G204:",
        "G301:",
        "G302:",
        "G303:",
        "G306:",
        "G401:",
        "G402:",
        "G403:",
        "G404:",
        "G405:",
        "G406:",
        "G501:",
        "G502:",
        "G503:",
        "G504:",
        "G505:",
        "G506:",
        "G507:",
        "G703:",
    ] {
        assert!(
            messages.iter().any(|m| m.contains(needle)),
            "missing {needle} in {messages:?}"
        );
    }
}

/// G602 is the only SSA analyzer among guff's gosec rules and the only one
/// bad.go does not reach, so it gets its own fixture. The forms that go
/// through a re-slice (`s = s[:2]` then `s[4]`) are the ones the golden case
/// found missing: guff lowers `make` to a single MakeSlice where go/ssa emits
/// `Alloc` + `Slice`, and the bounds walk used to stop there.
#[test]
fn gosec_g602_tracks_bounds_through_reslices() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g602", "g602.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let bounds = messages
        .iter()
        .filter(|m| m.contains("G602: slice bounds out of range"))
        .count();
    let index = messages
        .iter()
        .filter(|m| m.contains("G602: slice index out of range"))
        .count();
    // The `make` cases at the end of the fixture pin where the capacity comes
    // from: `make([]byte, 2, 4)` is a finding at `s[5]` (past the **cap**),
    // while `make([]float64, 0, 8)` and `make([]float64, 0, n)` are not —
    // guff read the *length* off its `MakeSlice`, so every index into a
    // `make([]T, 0, cap)` slice was reported (photoprism
    // `pkg/vector/alg/json_importer.go`).
    assert_eq!((bounds, index), (1, 3), "{messages:?}");
}

/// A function that calls itself with `path[1:]` from eight places. Each finding
/// is reported once. When a visited `(slice, capacity)` pair handed its findings
/// on again, these four elements took 2.2 GB. The small shapes upstream can measure are in the golden case
/// `gosec-g602-recursive`.
#[test]
fn gosec_g602_visits_each_slice_and_capacity_once() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g602_unfold", "g602_unfold.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, String)> = support::run_analyzer_diagnostics(gosec(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("G602:"))
        .map(|d| (fset.position(guff::position::Pos(d.pos as i64)).line, d.message))
        .collect();
    got.sort();
    let mut want = vec![(8, "G602: slice index out of range".to_string())];
    want.extend((0..8).map(|i| (10 + 2 * i, "G602: slice bounds out of range".to_string())));
    assert_eq!(got, want);
}

/// G601 — implicit memory aliasing in a `range` loop — over the 32 shapes of
/// `g601.go`, each tagged FIRES or silent with what golangci-lint 2.12.2
/// (gosec v2.26.1) does in a `go 1.18` module. 21 fire.
///
/// Asserted as the **set of report positions**: every finding carries the same
/// message, so a count is true of any subset and `any(contains)` of any
/// non-empty one. The silent shapes are the half that pins upstream's state
/// machine — `return &v`, `&v.f` through a real pointer, a range key, `&(v)`,
/// `&v` after the loop that set it — and the fired half includes the ones that
/// state makes surprising: a named pointer and an alias of one, `&v` for an
/// `=`-assigned variable after an inner loop but inside an outer range.
///
/// The same fixture at 1.22 reports nothing: the gate is `GOSECGOVERSION`
/// (golangci's `run.go`), not the file.
#[test]
fn gosec_g601_follows_upstreams_alias_state_and_version_gate() {
    use guff_style::GosecOptions;

    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g601", "g601.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let run = |go: &str| {
        let mut bag = SettingsBag::new();
        bag.insert(
            "gosec",
            GosecOptions {
                includes: vec!["G601".to_string()],
                go: Some(go.to_string()),
                ..GosecOptions::default()
            },
        );
        let mut got: Vec<(i64, i64)> = support::run_analyzer_diagnostics_with_settings(
            gosec(),
            &pkg,
            &RunnerOptions {
                settings: Arc::new(bag),
                ..RunnerOptions::default()
            },
        )
        .into_iter()
        .map(|d| {
            assert_eq!(d.message, "G601: Implicit memory aliasing in for loop.");
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column)
        })
        .collect();
        got.sort();
        got
    };

    assert_eq!(
        run("1.18"),
        vec![
            (23, 50), // s01 plain &v
            (24, 48), // s02 &v.f, v a struct
            (28, 62), // s06 return f(&v)
            (30, 60), // s08 `for _, v = range`
            (32, 86), // s10 &a after an inner loop
            (33, 59), // s11 closure
            (34, 51), // s12 &p, p a pointer but no selector
            (37, 48), // s15 &v.g.h, v a struct
            (38, 48), // s16 named pointer type
            (40, 57), // s18 map
            (42, 55), // s20 generic element
            (43, 90), // s21 `=`-assigned inner value, &v inside the outer range
            (46, 49), // s24 string
            (47, 61), // s25 nested block
            (48, 56), // s26 defer
            (49, 53), // s27 go
            (50, 58), // s28 r = &v
            (51, 48), // s29 alias of a pointer
            (52, 67), // s30 pointer-constrained type parameter
            (53, 58), // s31 an unrelated unary before it
            (54, 86), // s32 a second loop
        ],
        "G601 report positions at go 1.18"
    );
    assert_eq!(run("1.21.13"), run("1.18"));
    assert!(run("1.22").is_empty());
    assert!(run("1.26.5").is_empty());
}

/// Where G602 gets a capacity from when guff's SSA does not spell the slice the
/// way upstream reads it.
///
/// Upstream only ever learns a bound from an `Alloc` of a fixed-size array.
/// guff builds no such array for a variadic call — it passes the tail through
/// individually — and none for `make([]T, constN)`, which it lowers to one
/// `MakeSlice`. So G602 never looked inside a variadic callee at all, and the
/// authelia diff that started this (`m[key] = pairs[i+1]` in a `FuncDict`
/// helper) was one of eight shapes out of twenty-four that upstream reported
/// and guff did not.
///
/// Asserted as the **set of report positions**: every finding here carries the
/// identical message, so `any(contains("G602"))` — or even a count — is true of
/// any subset. Measured against golangci-lint 2.12.2 (gosec v2.26.1).
#[test]
fn gosec_g602_learns_a_bound_from_variadic_calls_and_makeslice() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g602_variadic", "g602_variadic.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64)> = support::run_analyzer_diagnostics(gosec(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("G602:"))
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column)
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            // the two that already worked: the array is in this function
            (26, 15),
            (39, 15),
            // …and the two that reach a callee through a slice value
            (51, 15),
            (61, 15),
            // make([]any, 2) handed to a function: guff's MakeSlice stands
            // where go/ssa's Alloc+Slice stands, and the walk has to accept it
            (80, 15),
            // the variadic tail, whose capacity is now read off the call site
            (95, 15),
            (109, 15),
            // the guard *around* the access, which is what decides whether the
            // `ifs` map records `i < p` or `i+1 < p`
            (126, 16),
            (137, 15),
            (144, 60),
            (155, 15),
            // a method: the receiver is args[0] and params[0] alike
            (166, 65),
            // two call sites, and the shorter one is what makes it bad
            (171, 59),
            // the tail re-sliced before being indexed
            (180, 13),
        ],
        "G602 report positions"
    );
}

/// G124's report set is decided by whether upstream's SSA rule has an
/// allocation to *name*, not by whether the literal spells out its type.
///
/// gosec keys a cookie by the SSA value its field stores are rooted at and
/// skips any root whose `Pos()` is `token.NoPos`. An element that elides its
/// type gets an `Alloc (complit)` at the inner `{`. Through x/tools v0.44 a
/// slice / array element **of value type** was the exception — written in
/// place through an `IndexAddr` with no position — and v0.50 (golangci-lint
/// 2.14.0) removed it. guff once read `lit.ty` instead and was blind to every
/// elided element — kratos's `c.Jar.SetCookies(…, []*http.Cookie{{…}})` was
/// the finding that showed it.
///
/// Asserted as the **set of report positions**: all 22 findings carry the
/// identical message, so `any(contains("G124"))` — or a bare count — is true of
/// any subset. Measured against golangci-lint 2.14.0 (gosec v2.29.0) with
/// `max-same-issues: 0`, which the default of 3 otherwise hides.
#[test]
fn gosec_g124_sees_composite_literals_that_elide_their_element_type() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g124elided", "g124_elided.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64)> = support::run_analyzer_diagnostics(gosec(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("G124:"))
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column)
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            // the five that spell out the type, and always worked
            (25, 58),
            (27, 54),
            (29, 75),
            (31, 78),
            (33, 55),
            // elided element of pointer type: slice, array, map, named slice,
            // nested slices, a struct field, beside a nil, an array field, an
            // address-of, a map of slices, a call argument
            (37, 69),
            (39, 71),
            (42, 38),
            (45, 52),
            (47, 71),
            (49, 64),
            (51, 68),
            (54, 56),
            (57, 71),
            (60, 41),
            (64, 19),
            // elided element of value type under a map: materialised for
            // `MapUpdate` in every x/tools version
            (70, 37),
            (74, 54),
            // …and under a slice, an array and a named slice: v0.44 wrote these
            // in place through a position-less `IndexAddr`; v0.50 (golangci-lint
            // 2.14.0) builds each element in its own `Alloc`
            (77, 65),
            (79, 67),
            (81, 56),
            // …and the insecure SameSite, to prove an elided literal is still
            // read for its fields rather than reported on sight
            (94, 24),
        ],
        "G124 report positions"
    );
}

/// The other half: an elided literal is still read for its fields, so a
/// secure one stays quiet whether it elides its type or not. Without this, the
/// rule above could be written as "report every cookie literal" and all 22
/// positions would still line up.
#[test]
fn gosec_g124_stays_quiet_for_secure_cookie_literals() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g124elided", "g124_elided.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let lines: Vec<i64> = support::run_analyzer_diagnostics(gosec(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("G124:"))
        .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line)
        .collect();
    for (line, what) in [
        (86, "elided, all three attributes safe"),
        (90, "spelled out, all three attributes safe"),
    ] {
        assert!(
            !lines.contains(&line),
            "G124 fired on line {line} ({what}); upstream is silent there"
        );
    }
}

/// gosec v2.30.0 `cookieBoolValue` (PHASE10-LEDGER linters-b gosec #8): the
/// Secure / HttpOnly value is what go/ssa stores after lifting — a go/types
/// constant (`T`, `!F`), a `!` chain over one, or a local whose reaching
/// definition is one (`f := false; c.Secure = !f`). A `Phi` (a write on one
/// branch, a loop back edge), a parameter, a global, a conversion, and a
/// variable whose address escapes (`&t`, a closure) stay unknown, and an
/// unknown store keeps the previous verdict, while a known later store
/// overrides the literal either way. A branch that ends in `return` or the
/// builtin `panic` merges nothing, and `bool(t)` is `t`. A `*http.Cookie`
/// parameter is reported only once one of its fields is stored. Positions are
/// the 24 that golangci-lint 2.16.0 reports for the fixture (2.15.0 reports 41).
#[test]
fn gosec_g124_resolves_locals_like_lifted_ssa() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g124locals", "g124_locals.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64)> = support::run_analyzer_diagnostics(gosec(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("G124:"))
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column)
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (23, 19),   // !t, t := true
            (61, 19),   // global var
            (68, 19),   // !param
            (88, 19),   // write on one branch (Phi)
            (116, 21),  // &t
            (124, 21),  // captured by a closure
            (176, 21),  // bool(B(t)): ChangeType of the Const
            (185, 21),  // t && t: control flow
            (199, 21),  // written in the loop
            (209, 9),   // parameter with a field store
            (274, 20),  // loop write after the use
            (292, 21),  // captured by a deferred closure
            (346, 19),  // for-post write
            (360, 18),  // named result in a deferring function
            (373, 21),  // t, _ := ok()
            (399, 22),  // select comm receives into t
            (445, 21),  // write in a nested if of a preceding block
            (469, 19),  // written after the use inside the loop
            (477, 19),  // range key
            (500, 19),  // the write before panic never reaches: t is false
            (535, 21),  // the write leaves the branch by break
            (542, 15),  // bool(B(t)) beside an identity bool(t)
            (565, 21),  // a local func named panic does not end the block
            (570, 19),  // later store makes a secure literal insecure
        ],
        "G124 report positions"
    );
}

/// A later `c.F = v` joins a literal's verdict only when `c` is, at that
/// store, the literal's own SSA value (gosec v2.30.0 `cookieRoot`): a lifted
/// local whose single reaching definition is the `&http.Cookie{…}` or a copy
/// of it. Same-named variables in other scopes, a reassigned variable and a
/// merge do not. A literal with no fields is reported only once a store joins
/// it; `(*c).F`, `c.F++`, tuple and range stores join too. A `*http.Cookie`
/// parameter counts only the stores its own value reaches. Positions are the
/// 20 that golangci-lint 2.16.0 reports for the fixture.
#[test]
fn gosec_g124_folds_only_stores_on_the_literals_own_value() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g124roots", "g124_roots.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64)> = support::run_analyzer_diagnostics(gosec(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("G124:"))
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column)
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (26, 24),  // sibling scope: the second literal only
            (35, 18),  // reused variable: the second literal only
            (42, 19),  // straight-line store
            (56, 19),  // store on one branch, same allocation
            (65, 22),  // var declaration
            (72, 19),  // store through a copy
            (80, 19),  // store in a loop that does not write c
            (89, 19),  // copy taken before c is reassigned
            (101, 20), // inner-block shadow: the inner literal only
            (128, 19), // empty literal, one store
            (157, 19), // the branch literal never completed
            (172, 19), // (*c).Secure = false
            (179, 19), // empty literal joined by c.F++
            (188, 19), // empty literal joined by a tuple assignment
            (197, 19), // empty literal joined by a range clause
            (205, 19), // empty literal joined by op=
            (212, 18), // reassigned parameter: the literal only
            (218, 29), // parameter stored before its reassignment
            (220, 18), // ... and the literal after it
            (226, 26), // parameter merged with a literal (Phi)
        ],
        "G124 report positions"
    );
}

/// The cookies gosec v2.30.0 roots somewhere other than a `&http.Cookie{…}`
/// literal (`cookieRoot` keys a state by the SSA value a store goes through):
/// a `Phi`, a parameter, a call, a load of a variable kept in memory (one per
/// use), a field / element / receive / type assertion, and a value-typed
/// variable, parameter or global. A root with no position (nil, a tuple
/// element, a range value, a type switch variable, a receive in a `select`
/// that is not a lone case) is not reported. Positions are the 58 that
/// golangci-lint 2.16.0 reports for the fixture.
#[test]
fn gosec_g124_reports_non_literal_roots() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g124others", "g124_other_roots.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64)> = support::run_analyzer_diagnostics(gosec(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("G124:"))
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column)
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (31, 5),   // value global, stored in a8 (Global: declaration)
            (40, 6),   // Phi after if/else (declaration)
            (52, 19),  // literal
            (54, 19),  // literal
            (64, 2),   // Phi, partial stores
            (64, 19),  // literal
            (66, 19),  // literal
            (74, 9),   // c := mk() (Call: the `(`)
            (81, 4),   // mk().Secure
            (93, 2),   // pointer global (load at the store)
            (103, 2),  // value local (Alloc: declaration)
            (110, 6),  // var c http.Cookie, one store
            (128, 3),  // store inside a closure (FreeVar load)
            (137, 2),  // address-taken local (load at the store)
            (143, 3),  // (*pp) (load at the `*`)
            (148, 4),  // h.c (field load at the selector)
            (153, 4),  // h.cv (FieldAddr at the selector)
            (158, 4),  // cs[0] (at the `[`)
            (163, 3),  // m["a"] (Lookup at the `[`)
            (175, 4),  // x.(*http.Cookie) (TypeAssert at the `(`)
            (179, 10), // value parameter (spilled Alloc)
            (186, 2),  // loop Phi
            (186, 19), // literal
            (189, 19), // literal
            (196, 6),  // value local stored in a closure (FreeVar)
            (205, 2),  // Phi of a call and a literal
            (207, 19), // literal
            (216, 2),  // Phi, unsafe store
            (216, 19), // literal
            (218, 19), // literal
            (227, 19), // literal completed only in a closure
            (229, 3),  // closure store: one load per use
            (230, 3),  // ...
            (231, 3),  // ...
            (239, 2),  // pointer global: one load per use
            (240, 2),  // ...
            (241, 2),  // ...
            (246, 10), // new(http.Cookie) (at the `(`)
            (253, 6),  // c := &cv: the Alloc of cv
            (261, 8),  // named result assigned a call
            (289, 9),  // parameter stored through a copy
            (296, 6),  // value local split between function and closure
            (318, 9),  // identity conversion: the parameter
            (324, 3),  // (<-ch) (at the `<-`)
            (329, 5),  // arr[0] (IndexAddr at the `[`)
            (333, 10), // p := &c of a value parameter
            (341, 6),  // for-loop header Phi
            (376, 2),  // deferring function's named result (load per use)
            (377, 2),  // ...
            (384, 4),  // h.cv of a local struct
            (385, 4),  // h.c of a local struct
            (392, 12), // receive in a one-case select (at the `<-`)
            (420, 9),  // type switch variable reassigned to a call
            (431, 3),  // captured type switch variable: a load at the store
            (438, 9),  // if/else that both return: no merge
            (451, 9),  // for {}: no merge
            (461, 9),  // switch with default, every clause terminating: no merge
            (475, 2),  // switch without default: a real Phi
        ],
        "G124 report positions"
    );
}

/// G124 in the body of a range over a function: go/ssa builds it as a
/// synthesized yield function, so an enclosing function's variable used there
/// is a free variable (a load per store, also after the loop), and the body's
/// own variables and declared key are the yield function's locals; a `return`
/// with values in the body captures the named results. A type parameter
/// counts by its core type. Positions are the 39 that golangci-lint 2.16.0 reports for the
/// fixture.
#[test]
fn gosec_g124_range_over_func_body_is_its_own_function() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/rangefunc", "g124_range_func.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64)> = support::run_analyzer_diagnostics(gosec(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("G124:"))
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column)
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (32, 3),   // R1: captured local, load at the store (not the call)
            (40, 3),   // R2: one load per store in the body
            (41, 3),   // ...
            (42, 3),   // ...
            (44, 2),   // ... and after the loop
            (50, 19),  // R3: literal outside does not see the body's store
            (52, 3),   // ... which is a load of its own
            (59, 10),  // R4: body local bound to a call
            (67, 3),   // R6: enclosing parameter
            (74, 7),   // R7: Phi of a body local (declaration)
            (86, 6),   // R8: value-typed variable (declaration, once)
            (98, 4),   // R9: closure in the body
            (108, 4),  // R10: range-over-func in a closure
            (116, 20), // R11: literal in the body
            (128, 3),  // R12: key assigned to an enclosing variable
            (137, 3),  // R13: enclosing variable reassigned in the body
            (139, 2),  // ...
            (147, 4),  // R14: nested range-over-func
            (149, 3),  // ...
            (155, 6),  // R15: Phi of the declared key (declaration)
            (167, 20), // R16: bool from the enclosing function is not constant
            (176, 3),  // R17: range over a function literal
            (182, 9),  // R18: range over an int is an ordinary loop
            (195, 2),  // R19: a return in the body captures the named result
            (205, 2),  // R20: ...
            (211, 18), // R21: literal bound to a captured named result
            (215, 2),  // ... and one load per later store
            (216, 2),  // ...
            (217, 2),  // ...
            (223, 9),  // R22: unnamed results are not captured (Call)
            (235, 3),  // R23: type parameter with a func core type
            (237, 2),  // ...
            (242, 19), // R24: type parameter constrained by iter.Seq
            (244, 3),  // ...
            (251, 9),  // R25: slice core type is an ordinary loop
            (260, 8),  // R26: a bare return captures nothing (Call)
            (270, 8),  // R27: ... also from a nested body
            (290, 2),  // R28: a return with values from a nested body captures
            (296, 8),  // R29: a closure's return is its own
        ],
        "G124 report positions"
    );
}

/// G112 (gosec v2.30.0 `rules/slowloris.go`): a constant integer timeout
/// `<= 0` counts as none, and a literal bound to a variable or struct field
/// (by object, so a field is shared by every instance) is not reported when a
/// non-disabling `X.ReadHeaderTimeout`/`X.ReadTimeout` assignment to that
/// object comes after the literal in the same file. Positions are the 31 that
/// golangci-lint 2.16.0 reports for the fixture.
#[test]
fn gosec_g112_disabled_and_later_timeouts() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g112forms", "g112_forms.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64)> = support::run_analyzer_diagnostics(gosec(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("G112:"))
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column)
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (14, 45),  // ReadHeaderTimeout: 0
            (15, 45),  // -1
            (16, 45),  // named negative Duration constant
            (17, 45),  // named zero constant
            (18, 45),  // time.Duration(0)
            (19, 45),  // 0 * time.Second
            (20, 45),  // (0)
            (23, 45),  // untyped 0.0 converted to Duration
            (25, 45),  // both fields disabled
            (29, 44),  // WriteTimeout only
            (44, 38),  // dot-imported Server (an alias type is not reported)
            (45, 38),  // value literal
            (97, 9),   // the assignment comes before the literal
            (102, 10), // later assignment of a zero constant
            (108, 10), // later assignment of -1 * time.Second
            (120, 10), // tuple assignment of 0
            (143, 10), // ReadTimeout += 0
            (161, 10), // (*srv).ReadTimeout is not an object
            (167, 10), // the assignment is to another variable
            (180, 10), // WriteTimeout assigned later
            (186, 11), // a, b := …: only b is assigned
            (192, 28), // var a, b = …: only a is assigned
            (197, 43), // returned, assigned through a tuple in the caller
            (206, 7),  // _ = &http.Server{}
            (212, 10), // same name in another function
            (223, 10), // outer srv; the inner block declares another one
            (263, 15), // a.srvs[0] has no object
            (273, 21), // keyed field in a composite literal is not a binding
            (284, 16), // global2 is assigned 0 here, a timeout only in another file
            (291, 10), // assigned later only in another file
            (315, 20), // bound to a *alias variable: not net/http.Server by type string
        ],
        "G112 report positions"
    );
}

/// G115 is the other SSA analyzer (gosec `conversion_overflow.go` +
/// `range_analyzer.go`). The fixture marks every conversion `// FINDING` or
/// `// silent`, and those marks are gated against golangci-lint 2.14.0 by
/// `compat/golden/cases/gosec`; this test pins the same finding set — as a
/// multiset of messages, since a rule that stopped bounding values would keep
/// the count of *some* pairs and change others.
#[test]
fn gosec_g115_reports_only_unbounded_conversions() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g115", "g115.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let count = |needle: &str| messages.iter().filter(|m| m.as_str() == needle).count();

    assert_eq!(
        (
            count("G115: integer overflow conversion int -> int32"),
            count("G115: integer overflow conversion int64 -> int32"),
            count("G115: integer overflow conversion int -> uint8"),
            count("G115: integer overflow conversion int -> uint32"),
            count("G115: integer overflow conversion uint64 -> int"),
            // The channel-range arm: two unguarded reads, one through a
            // closure, one after the loop — and the two guarded ones silent.
            count("G115: integer overflow conversion uint64 -> int64"),
        ),
        (4, 2, 5, 2, 1, 4),
        "{messages:?}"
    );
    // Nothing else: every other conversion in the fixture is bounded, and the
    // fixture's `// silent` marks say which.
    assert_eq!(
        messages.iter().filter(|m| m.starts_with("G115:")).count(),
        18,
        "{messages:?}"
    );
}

/// `(line, message)` for every G115 in a single-file gosec fixture, sorted.
fn g115_findings(pkg_id: &str, file: &str) -> Vec<(i64, String)> {
    let pkg = support::typecheck_fixture("gosec", pkg_id, file);
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut out: Vec<(i64, String)> = support::run_analyzer_diagnostics(gosec(), &pkg)
        .into_iter()
        .filter(|d| d.message.starts_with("G115:"))
        .map(|d| (fset.position(guff::position::Pos(d.pos as i64)).line, d.message))
        .collect();
    out.sort();
    out
}

/// `x op= c` and `x++` have a constant operand, so the range follows them —
/// around a loop too, where the phi is unrolled to `MaxDepth`: `x >>= 8`
/// narrows to 0 and `n++` from 0 stays small. The same lines as the golden
/// case `gosec-g115-ops` (golangci-lint 2.16.0).
#[test]
fn gosec_g115_follows_compound_assignments() {
    for (name, want) in [
        ("loops", vec![28, 35, 42, 81, 88, 96, 136, 144]),
        ("ops", vec![4, 6, 23, 31, 47, 53, 57, 71, 81, 86, 92, 102, 106, 117, 121, 131, 133, 135, 169, 170]),
    ] {
        let got: Vec<i64> = g115_findings(
            &format!("example.com/gosec/g115{name}"),
            &format!("g115-ops/{name}.go"),
        )
        .into_iter()
        .map(|(l, _)| l)
        .collect();
        assert_eq!(got, want, "{name}.go");
    }
}

/// A range check whose body calls a function of the package that cannot return
/// guards the conversion after it. Part of the golden case `gosec-noreturn`
/// (golangci-lint 2.16.0).
#[test]
fn gosec_g115_ends_a_block_at_a_call_that_cannot_return() {
    let got: Vec<i64> = g115_findings("example.com/gosec/noreturn", "noreturn/local.go")
        .into_iter()
        .map(|(l, _)| l)
        .collect();
    assert_eq!(got, vec![28, 35]);
}

/// A string range's value is go/ssa's `tRune` — int32 under the name "rune" —
/// and gosec names every later conversion of the same kind pair after the
/// first one it reached, so the `int32` parameter on line 28 reads "rune"
/// too. Pinned by position: the messages repeat, so a count would hold for
/// the wrong lines. `runeLit` (line 75) is the one silent conversion.
#[test]
fn gosec_g115_names_a_string_range_rune_and_caches_it_per_package() {
    let rune_byte = "G115: integer overflow conversion rune -> byte";
    let mut want: Vec<(i64, String)> = [23, 28, 33, 41, 49, 54, 59, 67]
        .into_iter()
        .map(|l| (l, rune_byte.to_string()))
        .collect();
    want.push((80, "G115: integer overflow conversion uint8 -> int8".to_string()));
    assert_eq!(
        g115_findings("example.com/gosec/g115names", "g115_names.go"),
        want
    );
}

/// The same cache from the other side: the first conversion of each pair
/// spells the plain name, and the later ones — a string range, a `byte`
/// parameter, a `uint8(…)` destination — inherit it. "First" is source order
/// with each function's literals right after it; the fixture's function names
/// run against the alphabet so a name-sorted order would disagree.
#[test]
fn gosec_g115_takes_each_message_from_the_first_conversion_in_source_order() {
    let msg = |pair: &str| format!("G115: integer overflow conversion {pair}");
    assert_eq!(
        g115_findings("example.com/gosec/g115cache", "g115_cache.go"),
        vec![
            (13, msg("int32 -> byte")),
            (17, msg("int32 -> byte")),
            (22, msg("int32 -> byte")),
            (25, msg("uint8 -> int8")),
            (28, msg("uint8 -> int8")),
            (30, msg("uint8 -> int8")),
            (33, msg("int64 -> byte")),
            (36, msg("int64 -> byte")),
            (43, msg("uint16 -> int8")),
            (46, msg("uint16 -> int8")),
        ]
    );
}

/// G118 is the third SSA analyzer. It is one id over three checks; the fixture
/// marks every `context.With…` call and every `go` statement `// FINDING` or
/// `// silent`, and `compat/golden/cases/gosec` gates those marks against
/// golangci-lint 2.14.0.
#[test]
fn gosec_g118_reports_only_uncalled_cancels_and_detached_goroutines() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g118", "g118.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let count = |needle: &str| messages.iter().filter(|m| m.as_str() == needle).count();

    assert_eq!(
        (
            count(
                "G118: context cancellation function returned by \
                 WithCancel/WithTimeout/WithDeadline is not called"
            ),
            count(
                "G118: Goroutine uses context.Background/TODO while request-scoped \
                 context is available"
            ),
            count("G118: Long-running loop performs calls without a ctx.Done() cancellation guard"),
        ),
        (5, 2, 1),
        "{messages:?}"
    );
    // Nothing else: every other case in the fixture is one of the escapes the
    // walk has to recognise, and the `// silent` marks say which.
    assert_eq!(
        messages.iter().filter(|m| m.starts_with("G118:")).count(),
        8,
        "{messages:?}"
    );
}

/// G119: a `*http.Request` parameter plus a `[]*http.Request` parameter makes a
/// function a redirect policy, whatever it is called.
///
/// Two messages with different confidences, so the counts are pinned
/// separately: five header *copies* (a literal assigned to `CheckRedirect`, a
/// named function, a method, the parameters swapped, and extra parameters
/// around them) and five *re-adds* (the three sensitive names case-insensitively
/// plus one through a local). The silent half is what the rule has to leave
/// alone: a name that is not sensitive, a name that is not a constant, `Del`,
/// a function with no `via`, one with no request, a store into a non-header
/// field, and a header that does not come from `req`.
///
/// Gated against golangci-lint 2.12.2 by `compat/golden/cases/gosec`, which
/// also pins the severity (`high` for both).
#[test]
fn gosec_g119_reports_redirect_policies_that_carry_headers() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g119", "g119.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let count = |needle: &str| messages.iter().filter(|m| m.as_str() == needle).count();
    assert_eq!(
        (
            count(
                "G119: Unsafe redirect policy may propagate sensitive headers across origins"
            ),
            count("G119: Sensitive headers should not be re-added in redirect policy callbacks"),
        ),
        (6, 5),
        "{messages:?}"
    );
    assert_eq!(
        messages.iter().filter(|m| m.starts_with("G119:")).count(),
        11,
        "{messages:?}"
    );
}

/// G123 is the fourth SSA analyzer: an inventory of `tls.Config` field stores
/// rather than a dataflow. The fixture marks every config `// FINDING` or
/// `// silent`, gated by `compat/golden/cases/gosec`.
#[test]
fn gosec_g123_reports_verifypeer_without_a_resumption_guard() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g123", "g123.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    assert_eq!(
        messages.iter().filter(|m| m.starts_with("G123:")).count(),
        5,
        "{messages:?}"
    );
}

/// G102 over a fixture that is about *where the address comes from*.
///
/// `GetIdentStringValues` follows an identifier to its declaration and reads
/// the string literals there — one hop, literals only, and the parser's
/// file-scoped resolution. syncthing `cmd/infra/strelaypoolsrv` declares
/// `listen = ":80"` and hands the variable to two listeners; a rule that only
/// reads a literal at the call sees neither.
#[test]
fn gosec_g102_resolves_the_address_through_its_declaration() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g102", "g102.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let g102 = messages.iter().filter(|m| m.starts_with("G102: ")).count();
    // Counted: twelve calls, five findings. Four of the silent ones are
    // addresses that do not match, and three are declarations the resolution
    // does not read (no initializer, a call, a parameter).
    assert_eq!(g102, 5, "{messages:?}");
}

/// G402's cipher-suite half, and its "first finding wins" rule.
#[test]
fn gosec_g402_names_the_first_cipher_off_the_list() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g402", "g402.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let mut g402: Vec<&str> = messages
        .iter()
        .filter(|m| m.starts_with("G402: "))
        .map(|m| m.as_str())
        .collect();
    g402.sort_unstable();
    // Counted and spelled out: eight `tls.Config` literals, three findings,
    // plus `AssignCipher`'s assignment through a `*tls.Config` (gosec v2.30.0
    // takes the pointer's elem). `BothBad` and `BothBadReversed` set two bad
    // fields each and report one apiece — whichever comes first — because
    // `Match` returns on the first.
    assert_eq!(
        g402,
        vec![
            "G402: TLS Bad Cipher Suite: TLS_ECDHE_RSA_WITH_AES_128_CBC_SHA",
            "G402: TLS Bad Cipher Suite: TLS_RSA_WITH_AES_128_CBC_SHA",
            "G402: TLS Bad Cipher Suite: TLS_RSA_WITH_AES_128_CBC_SHA",
            "G402: TLS InsecureSkipVerify set to true.",
        ],
        "{messages:?}"
    );
}

/// gosec reads a literal with `strconv.Unquote`, so the value decides and not
/// the spelling: `\"` ends a URL, `\x41` spells an `A`, and G101 measures the
/// value's bytes. The same lines as the golden case `gosec-string-values`
/// (golangci-lint 2.16.0), which also has the second file of `query`.
#[test]
fn gosec_reads_the_value_of_a_string_literal() {
    for (name, want) in [
        ("creds/creds", vec![14, 15, 16, 18, 21, 25, 26, 27, 28, 32, 33, 35, 41, 42, 43, 44, 47, 49, 57, 62, 63, 72, 73, 74, 75, 76, 77, 86, 89, 90, 91, 93, 94, 101, 102, 103, 107, 113, 114, 115]),
        ("creds/crlf", vec![9]),
        ("query/query", vec![22, 23, 24, 25, 34, 38, 46, 60, 62, 66, 68, 72, 74, 76, 80, 89, 91, 95, 101]),
        ("addr/addr", vec![12, 14, 16, 24, 25]),
    ] {
        let pkg = support::typecheck_fixture(
            "gosec",
            &format!("example.com/gosec/{name}"),
            &format!("string-values/{name}.go"),
        );
        let fset = pkg.fset.clone().expect("fixture has a FileSet");
        let mut got: Vec<i64> = support::run_analyzer_diagnostics(gosec(), &pkg)
            .into_iter()
            .filter(|d| {
                ["G101:", "G102:", "G201:", "G202:", "G303:"]
                    .iter()
                    .any(|rule| d.message.starts_with(rule))
            })
            .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line)
            .collect();
        got.sort();
        assert_eq!(got, want, "{name}.go");
    }
}

/// G201, whose fixture is one function per shape: nine reported, nine silent.
///
/// The rule never looks at the query expression it was handed — it demands a
/// plain identifier, finds the `:=` that declared it in the same file, and
/// judges *that* right-hand side. So the count is really a count of
/// declarations, and the nine silent ones fail at nine different points:
/// `Match`'s node set (a `return` is neither `AssignStmt` nor `ExprStmt`), the
/// identifier requirement, `token.DEFINE`, the file-local search, the
/// all-arguments-safe exemption (twice: constants, and `pq.QuoteIdentifier`),
/// `sqlRegexp`, and `sqlFormatRegexp` (twice: `%d`, and no verb at all).
///
/// One of the nine findings comes from a function holding *two* risky database
/// calls: both arms of `Match` `return` on the first SQL call they recognise,
/// so an assignment yields at most one finding.
#[test]
fn gosec_g201_judges_the_declaration_not_the_query_argument() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g201", "g201.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let g201: Vec<&str> = messages
        .iter()
        .filter(|m| m.starts_with("G201"))
        .map(|m| m.as_str())
        .collect();
    // Counted: eighteen shapes, nine findings — and every message is the
    // same string, so the count *is* the assertion. Which lines they land on
    // is gated by `compat/golden/cases/gosec`.
    assert_eq!(g201.len(), 9, "{messages:?}");
    assert!(
        g201.iter().all(|m| *m == "G201: SQL string formatting"),
        "{g201:?}"
    );
}

/// G202's identifier branch: the query is built up in a variable before the
/// call.
///
/// Every message is the same string, so the count is the assertion; which
/// lines they land on is gated by `compat/golden/cases/gosec`. Ten shapes,
/// seven findings — the three silent ones are a declaration whose operands all
/// resolve to constants, a declaration with no SQL pattern (so the later
/// mutation is never looked at), and a mutation that is itself constant.
#[test]
fn gosec_g202_follows_a_query_built_in_a_variable() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g202", "g202.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let g202: Vec<&str> = messages
        .iter()
        .filter(|m| m.starts_with("G202"))
        .map(|m| m.as_str())
        .collect();
    assert_eq!(g202.len(), 7, "{messages:?}");
    assert!(
        g202.iter().all(|m| *m == "G202: SQL string concatenation"),
        "{g202:?}"
    );
}

/// G305 — `filepath.Join`/`path.Join` on something that came off a
/// `*archive/zip.File` or a `*archive/tar.Header`.
///
/// Ten shapes, six findings. The silent four are a *value* `tar.Header` (the
/// type string carries the pointer), an unrelated struct with a `Name` field,
/// a local declared from a call rather than a selector, and a call that is not
/// a `Join`.
#[test]
fn gosec_g305_follows_the_archive_header_through_a_local() {
    let dir = support::testdata("gosec");
    let tar_stub = dir.join("stub/archive/tar/tar.go");
    let zip_stub = dir.join("stub/archive/zip/zip.go");
    let path_stub = dir.join("stub/path/path.go");
    let filepath_stub = dir.join("stub/path/filepath/filepath.go");
    let os_stub = dir.join("stub/os/os.go");
    let pkg = support::typecheck_with_deps(
        "example.com/gosec/g305",
        &dir.join("g305.go"),
        &[
            ("archive/tar", &tar_stub),
            ("archive/zip", &zip_stub),
            ("path", &path_stub),
            ("path/filepath", &filepath_stub),
            ("os", &os_stub),
        ],
    );
    let messages = support::run_analyzer(gosec(), &pkg);
    let g305: Vec<&str> = messages
        .iter()
        .filter(|m| m.starts_with("G305"))
        .map(|m| m.as_str())
        .collect();
    assert_eq!(g305.len(), 6, "{messages:?}");
    assert!(
        g305.iter()
            .all(|m| *m == "G305: File traversal when extracting zip/tar archive"),
        "{g305:?}"
    );
}

/// G122 over a fixture that is about *which callbacks are found*.
///
/// The callback argument is resolved as an SSA value upstream, so a function
/// named at the call site and a local holding one are the same thing, while a
/// call result, a struct field and the caller's own parameter resolve to
/// nothing. Findings are deduped by the sink's position, so the same callback
/// reached from three walks is one finding. authelia passes `fixCoveragePath`
/// to `filepath.Walk` by name, and a `FuncLit`-only rule sees none of it.
#[test]
fn gosec_g122_resolves_named_callbacks_and_dedupes_by_sink() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g122", "g122.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let g122 = messages.iter().filter(|m| m.starts_with("G122: ")).count();
    // Counted: thirteen walks, five findings. Three inline literals (one through
    // `append(b, path...)`), one named callback (reached three times, deduped to
    // one) and one reached only through a local. The other six callbacks are
    // silent, and each is silent for its own reason — see the fixture.
    assert_eq!(g122, 5, "{messages:?}");
}

/// G122's callback and path are SSA values: a literal held by a local, a phi or
/// a type change is found and one in a cell, a field or a global is not; the
/// path is followed through calls and a cell's stores, but not through a
/// variadic tail. The same lines as the golden case `gosec-g122-ssa`
/// (golangci-lint 2.16.0).
#[test]
fn gosec_g122_resolves_callback_and_path_as_ssa_values() {
    for (name, want) in [
        (
            "callbacks",
            vec![
                18, 25, 32, 40, 47, 55, 63, 70, 76, 86, 94, 98, 111, 119, 171, 180, 186, 189, 197,
                206, 212,
            ],
        ),
        (
            "paths",
            vec![
                26, 27, 28, 30, 31, 32, 34, 37, 39, 56, 74, 75, 81, 97, 106, 117, 118, 119, 132,
                141, 157, 158, 159, 160, 161, 162, 163, 164, 165, 166, 167, 168, 169, 170, 171,
                172, 173, 174, 181, 182, 184, 193, 194, 195, 211, 226, 228, 229, 231,
            ],
        ),
    ] {
        let pkg = support::typecheck_fixture(
            "gosec",
            &format!("example.com/gosec/{name}"),
            &format!("g122-ssa/{name}.go"),
        );
        let fset = pkg.fset.clone().expect("fixture has a FileSet");
        let mut got: Vec<i64> = support::run_analyzer_diagnostics(gosec(), &pkg)
            .into_iter()
            .filter(|d| d.message.starts_with("G122:"))
            .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line)
            .collect();
        got.sort();
        assert_eq!(got, want, "{name}.go");
    }
}

/// G304 over one fixture whose every function is one file-reading call.
///
/// "The argument is a variable" is one of five branches. The other four are the
/// reason for the count: a `Clean`ed path is trusted inline or through a
/// variable, a `Join` is judged by its own arguments, a literal base plus a
/// cleaned name is a trusted pair, and the two side maps are filled in AST
/// visit order so a call before its assignment is still reported.
#[test]
fn gosec_g304_trusts_cleaned_and_constant_paths() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g304", "g304.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let g304 = messages.iter().filter(|m| m.starts_with("G304: ")).count();
    // Counted: 28 functions, one call each, and 10 of them are findings.
    // `any(contains(…))` passes with all 28 reported.
    assert_eq!(g304, 10, "{messages:?}");
}

/// gosec matches a call by its **receiver**, not by the callee's declaring
/// package — and G304 is the rule where the difference has a name.
///
/// `CallList.ContainsPkgCallExpr` asks `GetCallInfo` (helpers.go) for a
/// `(selector, ident)` pair: an identifier bound to a package resolves through
/// the file's imports, and anything else — a variable, a field, a nested
/// selector — contributes the receiver's *type string*, which contains a `.`
/// and is looked up verbatim. `(*os.Root).Open` is therefore never `os.Open`,
/// however plainly it is package `os`'s `Open`.
///
/// The six shapes at the end of the fixture are the root-scoped API gosec's own
/// G122 message recommends ("consider root-scoped APIs (e.g. os.Root)"), so
/// resolving the callee's package turned the fix into the finding. grafana
/// `pkg/storage/unified/search/disk_cleanup.go:456` is one of them and was the
/// corpus's last open divergence. Measured against golangci-lint 2.12.2
/// (gosec v2.27.1): upstream reports none of the six.
#[test]
fn gosec_g304_matches_the_receiver_not_the_callee_package() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g304", "g304.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64)> = support::run_analyzer_diagnostics(gosec(), &pkg)
        .into_iter()
        .filter(|d| d.message.starts_with("G304: "))
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column)
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (22, 49),  // VarPath
            (34, 58),  // Joined
            (46, 9),   // JoinedVar
            (57, 53),  // Concat
            (63, 50),  // Create
            (65, 52),  // OpenFile
            (86, 52),  // IoutilRead
            (89, 60),  // PathJoin
            (109, 12), // UseBeforeClean
            (124, 9),  // JoinLiteralVar
        ],
        "G304 report positions; the six *os.Root calls from line 140 on \
         (RootOpen / RootCreate / RootOpenFile / RootReadFile and the two \
         field-receiver spellings) are methods declared in package os, not \
         os.Open"
    );
}

/// The same property from the other side: a **dot-imported** call names no
/// package at all.
///
/// `GetCallInfo`'s `*ast.Ident` arm answers with `ctx.Pkg.Name()` — the package
/// being analysed — and `GetImportPath` finds no import by that name, so
/// `ContainsPkgCallExpr` matches nothing. Every list converted with G304's is
/// exercised here: G304 and G303's argument list (`dotimport_os.go`), G102
/// (`dotimport_net.go`), G109 and G110 (`dotimport_io.go`). Each fixture pairs
/// every dot-imported call with the package-qualified spelling, so a port that
/// stops matching altogether fails too.
///
/// Measured against golangci-lint 2.12.2 (gosec v2.27.1): upstream reports the
/// qualified halves and nothing else.
#[test]
fn gosec_dot_imported_calls_match_no_package_rule() {
    let positions = |pkg_id: &str, file: &str, prefix: &str| -> Vec<(i64, i64)> {
        let pkg = support::typecheck_fixture("gosec", pkg_id, file);
        let fset = pkg.fset.clone().expect("fixture has a FileSet");
        let mut got: Vec<(i64, i64)> = support::run_analyzer_diagnostics(gosec(), &pkg)
            .into_iter()
            .filter(|d| d.message.starts_with(prefix))
            .map(|d| {
                let p = fset.position(guff::position::Pos(d.pos as i64));
                (p.line, p.column)
            })
            .collect();
        got.sort();
        got
    };

    let os_g304 = positions("example.com/gosec/dotimportos", "dotimport_os.go", "G304: ");
    assert_eq!(
        os_g304,
        vec![
            (31, 57), // QualifiedOpen
            (33, 59), // QualifiedCreate
            (35, 61), // QualifiedOpenFile
            (37, 59), // QualifiedReadFile
            (43, 60), // DotTempDirArg — os.Create is qualified; only its argument is not
            (47, 9),  // QualifiedTempDirArg
        ],
        "G304: the four dot-imported reads are silent"
    );
    let os_g303 = positions("example.com/gosec/dotimportos", "dotimport_os.go", "G303: ");
    assert_eq!(
        os_g303,
        vec![(47, 9)],
        "G303: `os.Create(TempDir() + …)` is silent — findTempDirArgs has to \
         recognise the *argument* call as os.TempDir, and a dot-imported one \
         is not that call"
    );

    let net_g102 = positions("example.com/gosec/dotimportnet", "dotimport_net.go", "G102: ");
    assert_eq!(
        net_g102,
        vec![(17, 55)],
        "G102: only the package-qualified net.Listen binds to all interfaces"
    );

    let io_g109 = positions("example.com/gosec/dotimportio", "dotimport_io.go", "G109: ");
    assert_eq!(
        io_g109,
        vec![(33, 9)],
        "G109: the dot-imported Atoi never enters the tracked set"
    );
    let io_g110 = positions("example.com/gosec/dotimportio", "dotimport_io.go", "G110: ");
    assert_eq!(
        io_g110,
        vec![(46, 9)],
        "G110: the dot-imported Copy is not on the copy list"
    );
}

/// G117 over one fixture whose every function is one marshal call, marked
/// `// fires` or `// silent`.
///
/// The rule is a call rule with four separate ways to stay silent (a custom
/// marshaler around the call, a marshaler method on the type, a field that is
/// not serialized or not string-ish, and a literal that passes a call result),
/// so a port that implements only the field-name match reports every silent
/// shape here.
#[test]
fn gosec_g117_reports_only_fields_that_are_actually_serialized() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g117", "g117.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let mut g117: Vec<&str> = messages
        .iter()
        .filter(|m| m.starts_with("G117: "))
        .map(|m| m.as_str())
        .collect();
    g117.sort_unstable();
    // Counted and spelled out: the fixture has 24 marshal calls and exactly 14
    // of them are findings. `any(contains(…))` passes with all 24 reported.
    assert_eq!(
        g117,
        vec![
            "G117: Marshaled struct field \"Password\" (JSON key \"Password\") matches secret pattern",
            "G117: Marshaled struct field \"Password\" (JSON key \"Password\") matches secret pattern",
            "G117: Marshaled struct field \"Password\" (JSON key \"pass\") matches secret pattern",
            "G117: Marshaled struct field \"Password\" (JSON key \"password\") matches secret pattern",
            "G117: Marshaled struct field \"Password\" (JSON key \"password\") matches secret pattern",
            "G117: Marshaled struct field \"Password\" (JSON key \"password\") matches secret pattern",
            "G117: Marshaled struct field \"Password\" (JSON key \"password\") matches secret pattern",
            "G117: Marshaled struct field \"Password\" (JSON key \"password\") matches secret pattern",
            "G117: Marshaled struct field \"Password\" (JSON key \"password\") matches secret pattern",
            "G117: Marshaled struct field \"Password\" (JSON key \"password\") matches secret pattern",
            "G117: Marshaled struct field \"Password\" (TOML key \"Password\") matches secret pattern",
            "G117: Marshaled struct field \"Password\" (XML key \"Password\") matches secret pattern",
            "G117: Marshaled struct field \"Password\" (YAML key \"Password\") matches secret pattern",
            "G117: Marshaled struct field \"Secret\" (JSON key \"harmless\") matches secret pattern",
        ],
        "{messages:?}"
    );
}

/// The taint engine — G702 / G703 / G704 / G705 / G706 / G710 — over one fixture whose
/// every function is marked `// fires` or `// silent`.
///
/// The counts alone would pass on a rule that reports everything, so the
/// fixture is built the other way round: each firing shape is paired with the
/// nearest silent one (a sanitizer on the same source, a constant in the
/// argument the sink actually checks, a second assignment that kills the
/// taint), and `compat/golden/cases/gosec` pins every line and column of both
/// halves against the pinned golangci-lint.
#[test]
fn gosec_taint_rules_report_only_reachable_sources() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g7xx", "g7xx.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let count = |id: &str| {
        messages
            .iter()
            .filter(|m| m.starts_with(&format!("{id}: ")))
            .count()
    };
    assert_eq!(
        (
            count("G702"),
            count("G703"),
            count("G704"),
            count("G705"),
            count("G706"),
            count("G710")
        ),
        // G702 is 6, not 7, since golangci-lint 2.14.0: `g702FieldTaint`
        // went silent when x/tools v0.50 stopped writing the literal into `h`.
        // G703 is 6 since gosec v2.29.0 stopped treating `filepath.Clean`
        // as a sanitizer.
        (6, 6, 20, 8, 5, 3),
        "{messages:?}"
    );
}

/// G704's two shapes that no other taint rule in the engine has.
///
/// **A sink on a pointer receiver.** `(*http.Client).Do` and its three
/// siblings are the first sinks declared on `*T`; every other rule's method
/// sink is either a package-level function or, in G705's case, an interface
/// method (an SSA *invoke*, matched by a different branch entirely). The
/// receiver occupies argument 0, so the request is at index 1 — read the
/// indices as written for a package function and `c.Do(req)` checks the client
/// instead of the request, and nothing fires.
///
/// **No sanitizers at all.** Every other rule has a table of them, and
/// `url.QueryEscape` is in two of those tables. It is not in this one: escaping
/// a string does not change which host it names. Sharing G705's sanitizer list
/// would delete the finding in `G704QueryEscapeIsNotASanitizer`.
///
/// karmada's `pkg/registry/cluster/storage/aggregate.go:255` is the shape
/// `G704URLStructThenDo` reproduces, and it was the last finding separating
/// that target from golangci-lint.
#[test]
fn gosec_g704_checks_the_request_a_client_method_sends() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g7xx", "g7xx.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let g704: Vec<&String> = messages.iter().filter(|m| m.starts_with("G704: ")).collect();
    // Twenty findings over fourteen functions; the two silent ones carry the
    // weight. `g704ConstantURL` writes a tainted *method* with a constant URL,
    // which fires only if `NewRequest`'s CheckArgs are ignored, and
    // `g704URLStructOnly` stores a request field into a `*url.URL` and renders
    // it — a shape upstream does **not** report, because `net/url.URL` is a
    // source type for G703 and not for this rule. Reaching for G703's source
    // table here turns both silent shapes into findings.
    assert_eq!(g704.len(), 20, "{messages:?}");
}

/// G120 is the engine's smallest configuration: one source, one sink, no
/// sanitizers, and `CheckArgs: [0]` names the receiver rather than an argument.
///
/// The three silent shapes are the rule: `ParseForm`, `FormValue` and
/// `PostFormValue` are *not* sinks, because the standard library already caps
/// the body for them. A port that treats "parses a form" as the sink reports
/// all four.
#[test]
fn gosec_g120_reports_only_parse_multipart_form_on_an_outside_request() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g7xx", "g7xx.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let g120 = messages.iter().filter(|m| m.starts_with("G120: ")).count();
    // Counted: seven calls, three findings. The four silent ones are the other
    // three form accessors plus a request built locally, which is not a source.
    assert_eq!(g120, 3, "{messages:?}");
}

/// CHA resolves a call through a func-typed value to every address-taken bare
/// function with an **identical signature**, and `CallCommon.Signature()` is
/// the *core* type of the called value. Keyed by the named func type instead,
/// the dispatch has no callees at all: every handler reached only through such
/// a variable then looks like an entry point, and a source-typed parameter of
/// an entry point is auto-tainted. authelia dispatches nine OAuth2 consent
/// handlers through one `handlerAuthorizationConsent` variable and three of
/// them reported a G710 upstream does not make.
#[test]
fn gosec_g710_resolves_a_dispatch_through_a_named_func_type() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g7xx", "g7xx.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let g710: Vec<&String> = messages.iter().filter(|m| m.starts_with("G710: ")).collect();
    // Counted over the whole fixture: the six functions reached through a
    // dispatch with a clean argument are silent, and only the one whose call
    // site passes a request value is reported. Three G710 in total — the two
    // that predate the dispatch shapes, plus `g710ViaNamedTainted`.
    //
    // Two of the six are reached through a `MakeClosure` rather than by name:
    // `g710Box.redirect` (a method value, which compiles to a bound thunk) and
    // the capturing literal `g710MakeRedirector` returns. A reachability walk
    // that does not follow the closure's function operand leaves both out of
    // the call graph, and an absent node is an entry point whose source-typed
    // parameters are auto-tainted — this count goes to 5.
    assert_eq!(g710.len(), 3, "{messages:?}");
}

/// G705's two shapes that no other taint rule has, stated as the thing that
/// breaks if either is dropped.
///
/// A `Receiver` sink on an interface is an SSA **invoke**: there is no static
/// callee, so a matcher that only asks `static_callee` finds nothing and
/// `w.Write(tainted)` — the most direct XSS there is — reports nothing.
/// `ArgTypeGuards` are the opposite failure: without them `fmt.Fprintf` is a
/// sink wherever it is called, and every `Fprintf(os.Stderr, …)` of a request
/// value in a web server becomes a finding.
#[test]
fn gosec_g705_needs_the_invoke_sink_and_the_writer_guard() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g7xx", "g7xx.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let g705: Vec<&String> = messages.iter().filter(|m| m.starts_with("G705: ")).collect();
    // Eight firing shapes; the ten silent ones are what the count is really
    // pinning — four are guarded `fmt` / `io` calls a missing guard would turn
    // into findings, and two are sources that belong to the *other* taint rules
    // and would fire here if the five tables were collapsed into one.
    assert_eq!(g705.len(), 8, "{messages:?}");
}

/// The half of the taint engine that is easiest to lose: a `string` parameter
/// is not a source of anything, and only the call graph can say it carries a
/// request. gosec's graph is `cha.CallGraph`, whose node set is
/// `ssautil.AllFunctions` — package-level functions, methods of *exported*
/// types, and methods of types that reach `RuntimeTypes` by being converted to
/// an interface. The fixture holds the same three lines twice, on an unexported
/// type that is boxed and one that is not.
#[test]
fn gosec_taint_crosses_a_call_only_when_the_caller_is_in_the_call_graph() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/g7xx", "g7xx.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let g706: Vec<&String> = messages.iter().filter(|m| m.starts_with("G706: ")).collect();
    // Five, not six: `plainRec.plainLog` is the twin of `boxedRec.boxedLog` and
    // its caller is not a node, so its `id` never learns where it came from.
    assert_eq!(g706.len(), 5, "{messages:?}");
}

/// The one place gosec's taint engine drops a flow it can otherwise see: the
/// arguments go/ssa packs into a variadic array.
///
/// The callee summary (`doTaintedArgsFlowToReturn` → `valueReachableFromParams`)
/// asks whether a tainted parameter reaches a `return`. Its `*ssa.Alloc` arm
/// follows direct stores and `FieldAddr` stores and nothing else — not
/// `IndexAddr`, which is the only way into the `new [N]T (varargs)` go/ssa
/// builds for a non-spread variadic call. (`isTainted`, the main walk, *does*
/// follow it; only the summary does not.) guff never builds that array — it
/// records the spread in `CallCommon::ellipsis` and passes the tail through as
/// ordinary arguments — so it saw a flow upstream had lost, and reported
/// kratos's `x/redir/secure_redirect.go:177` where golangci-lint is silent.
///
/// Asserted as the **set of report positions**: all three findings carry the
/// identical message. The two `// fires` shapes are what stops the fix from
/// being "never look at a variadic call's arguments" — `variadicFixed` puts the
/// taint in the *fixed* parameter of a variadic function, and upstream reports
/// it. Measured against golangci-lint 2.12.2 (gosec v2.27.1).
#[test]
fn gosec_taint_loses_a_flow_through_a_packed_variadic_tail() {
    let pkg = support::typecheck_fixture(
        "gosec",
        "example.com/gosec/g710variadic",
        "g710_variadic.go",
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64)> = support::run_analyzer_diagnostics(gosec(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("G710:"))
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column)
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            // S1: the tainted string is an ordinary argument of a plain call
            (95, 64),
            // S3: variadic callee, but the taint is in the fixed parameter
            (97, 64),
            // S7: no helper at all — the request reaches the sink directly
            (103, 64),
        ],
        "G710 report positions; silent are S2 (variadic tail), S4 (spread), \
         S5 (variadic method), S6 (variadic through an interface invoke)"
    );
}

/// CHA's edge from an interface call goes to the method in every type that
/// implements the interface, not to every method of that name; and a variadic
/// tail is one operand, so argument *i* is parameter *i*. The same lines as the
/// golden case `gosec-taint-cha` (golangci-lint 2.16.0).
#[test]
fn gosec_taint_call_edges_and_operands_match_cha() {
    for (name, want) in [
        ("invoke", vec![23, 29, 37, 64, 68]),
        ("shapes", vec![26, 34, 47, 51, 55, 68, 79, 88, 100, 104]),
        ("variadic", vec![50, 52, 53, 54, 55, 66, 67, 68, 71, 72, 76, 88]),
        ("packed", vec![32, 33, 51, 58, 69, 85, 100, 101, 103, 105, 106, 108, 109, 113, 117, 131, 135, 137, 141, 145, 151, 157]),
    ] {
        let pkg = support::typecheck_fixture(
            "gosec",
            &format!("example.com/gosec/{name}"),
            &format!("taint-cha/{name}.go"),
        );
        let fset = pkg.fset.clone().expect("fixture has a FileSet");
        let mut got: Vec<i64> = support::run_analyzer_diagnostics(gosec(), &pkg)
            .into_iter()
            .filter(|d| d.message.starts_with("G702:"))
            .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line)
            .collect();
        got.sort();
        assert_eq!(got, want, "{name}.go");
    }
}

/// A rule is first run without a call graph and again with one if a parameter
/// came up. `graph.go` mixes sinks of both kinds, so a first pass whose answers
/// leaked would lose or repeat a line. The same lines as the golden case
/// `gosec-taint-precheck` (golangci-lint 2.16.0).
#[test]
fn gosec_taint_builds_the_call_graph_only_when_asked() {
    for (name, want) in [
        ("graph", vec![14, 18, 29, 33, 47, 53]),
        ("local", vec![12, 21]),
        ("nosink", vec![]),
    ] {
        let pkg = support::typecheck_fixture(
            "gosec",
            &format!("example.com/gosec/{name}"),
            &format!("taint-precheck/{name}.go"),
        );
        let fset = pkg.fset.clone().expect("fixture has a FileSet");
        let mut got: Vec<i64> = support::run_analyzer_diagnostics(gosec(), &pkg)
            .into_iter()
            .filter(|d| ["G702:", "G705:", "G706:"].iter().any(|id| d.message.starts_with(id)))
            .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line)
            .collect();
        got.sort();
        assert_eq!(got, want, "{name}.go");
    }
}

#[test]
fn gosec_allows_strong_crypto() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/ok", "ok.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    // Three G304, one G404 and one G402, and they are correct: golangci-lint
    // 2.16.0 reports the same five, and the golden records them (the G404 is
    // `rand.Perm`, on gosec's list since v2.29.0 — `rand.Shuffle` left it in
    // v2.30.0 — and the G402 is `cfg.InsecureSkipVerify = skip` through a
    // `*tls.Config`, matched since v2.30.0). `ok.go` is silent for the rules its shapes
    // are *about*, and three of those shapes need a non-constant path to exist
    // at all — a `filepath.Walk` callback's `path` (G122), a config file name
    // reaching a helper (G703), a `filepath.Join(dir, …)` fed to a callback
    // (G703). Making them constants would delete what they test.
    let (g304, other): (Vec<&String>, Vec<&String>) =
        messages.iter().partition(|m| m.starts_with("G304: "));
    let (g404, other): (Vec<&String>, Vec<&String>) =
        other.into_iter().partition(|m| m.starts_with("G404: "));
    let (g402, other): (Vec<&String>, Vec<&String>) =
        other.into_iter().partition(|m| m.starts_with("G402: "));
    assert!(other.is_empty(), "{other:?}");
    assert_eq!((g304.len(), g404.len(), g402.len()), (3, 1, 1), "{messages:?}");
}

/// G404 matches by syntax, not by the callee's declaring package.
///
/// gosec's `GetCallInfo` names the receiver: `rand.Int()` gives `("rand",
/// "Int")` and resolves through the file's imports, while `s.r.Int()` gives
/// the receiver's type string `"*math/rand.Rand"`, which matches no rule.
/// coredns wraps `math/rand` in exactly that shape, and resolving the callee's
/// package instead made every method on the wrapper a finding. Package-level
/// `rand.Perm` is on the list since gosec v2.29.0 (`rand.Shuffle` was from
/// v2.29.0 until v2.30.0), so ok.go's one G404 is exactly that and no wrapper
/// method.
#[test]
fn gosec_g404_matches_only_package_qualified_calls() {
    let ok = support::typecheck_fixture("gosec", "example.com/gosec/ok", "ok.go");
    let messages = support::run_analyzer(gosec(), &ok);
    assert_eq!(
        messages.iter().filter(|m| m.starts_with("G404:")).count(),
        1,
        "only rand.Perm; methods on *rand.Rand are not G404: {messages:?}"
    );

    let bad = support::typecheck_fixture("gosec", "example.com/gosec/bad", "bad.go");
    let bad_messages = support::run_analyzer(gosec(), &bad);
    assert!(
        bad_messages.iter().any(|m| m.starts_with("G404:")),
        "package-qualified rand.Intn is still a finding: {bad_messages:?}"
    );
}

#[test]
fn gosec_severity_and_confidence_filter_findings() {
    use guff_style::GosecOptions;

    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/scores", "scores.go");

    let run = |opts: GosecOptions| {
        let mut bag = SettingsBag::new();
        bag.insert("gosec", opts);
        support::run_analyzer_with_settings(
            gosec(),
            &pkg,
            &RunnerOptions {
                settings: Arc::new(bag),
                ..RunnerOptions::default()
            },
        )
    };

    let unfiltered = run(GosecOptions::default());
    assert!(
        unfiltered.iter().any(|m| m.contains("G101:")),
        "default (no threshold) should report G101: {unfiltered:?}"
    );
    assert!(
        unfiltered.iter().any(|m| m.contains("G401:")),
        "default should report G401: {unfiltered:?}"
    );

    // G101 is Low confidence, G401 is High — `confidence: medium` keeps only G401.
    let medium = run(GosecOptions {
        confidence: "medium".into(),
        ..Default::default()
    });
    assert!(
        !medium.iter().any(|m| m.contains("G101:")),
        "confidence=medium should drop Low-confidence G101: {medium:?}"
    );
    assert!(
        medium.iter().any(|m| m.contains("G401:")),
        "confidence=medium should keep High-confidence G401: {medium:?}"
    );

    // G401 is Medium severity, G101 is High — `severity: high` keeps only G101.
    let high_sev = run(GosecOptions {
        severity: "high".into(),
        ..Default::default()
    });
    assert!(
        high_sev.iter().any(|m| m.contains("G101:")),
        "severity=high should keep High-severity G101: {high_sev:?}"
    );
    assert!(
        !high_sev.iter().any(|m| m.contains("G401:")),
        "severity=high should drop Medium-severity G401: {high_sev:?}"
    );

    // An unrecognized threshold disables filtering (upstream `convertToScore` → -1).
    let bogus = run(GosecOptions {
        confidence: "bogus".into(),
        ..Default::default()
    });
    assert!(
        bogus.iter().any(|m| m.contains("G101:")),
        "unknown confidence must not filter: {bogus:?}"
    );
}

#[test]
fn gosec_g101_pattern_override_replaces_default_names() {
    use guff_style::{G101Options, GosecOptions};

    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/scores2", "scores.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "gosec",
        GosecOptions {
            g101: G101Options {
                pattern: "(?i)example".into(),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        gosec(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    let g101: Vec<&String> = messages.iter().filter(|m| m.contains("G101:")).collect();
    // Only `exampleValue` matches `(?i)example`; the `...Password...` const no
    // longer does, because `pattern` replaces the default name list.
    assert_eq!(g101.len(), 1, "expected exactly one G101: {messages:?}");
}

/// G101's gate is zxcvbn's dictionary-based entropy estimate, not the length
/// or the character mix: a credential spelled out of English words scores low
/// however long it is, and one that isn't scores high at half the length.
#[test]
fn gosec_g101_entropy_follows_zxcvbn() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/entropy", "entropy.go");
    let messages = support::run_analyzer(gosec(), &pkg);
    let g101: Vec<&String> = messages.iter().filter(|m| m.contains("G101:")).collect();
    assert_eq!(
        g101.len(),
        4,
        "the four non-word credentials, and only those: {messages:?}"
    );
}

/// Every `#nosec` shape, and the report position of all four AST nodes G101
/// fires on. Both halves had no fixture at all, and both were wrong.
///
/// The expected set is what golangci-lint 2.12.2 (gosec v2.26.1) prints for
/// this file, measured 2026-09-01. It is asserted as a **set of positions**,
/// not with `any(contains("G101"))`: the two defects this file exists for are
/// a finding that should not be there (line 71) and two findings at the wrong
/// column (79/86 at the `&creds{` type, 128 at the `password` operand), and a
/// message-substring assertion is true of all of them.
#[test]
fn gosec_nosec_directive_scope_and_report_positions() {
    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/nosec", "nosec.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64)> = support::run_analyzer_diagnostics(gosec(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("G101:"))
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column)
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            // ValueSpec: `const secretConst`, `var secretVar`, and the two
            // whose directive names G102 rather than G101.
            (27, 7),
            (31, 5),
            (36, 7),
            (44, 5),
            // AssignStmt.
            (49, 2),
            // CompositeLit: `CompositeLit.Pos()` is the type expression, so
            // the column is the `c` of `creds`, not the `{` five over.
            (79, 10),
            (86, 10),
            (113, 10),
            // BinaryExpr: `X.Pos()`, not the `==`.
            (128, 9),
        ],
        "G101 report positions"
    );
}

#[test]
fn gosec_respects_includes_excludes() {
    use guff_style::GosecOptions;

    let pkg = support::typecheck_fixture("gosec", "example.com/gosec/settings", "settings.go");
    let all = support::run_analyzer(gosec(), &pkg);
    assert!(
        all.iter().any(|m| m.contains("G501:")),
        "default should flag import: {all:?}"
    );
    assert!(
        all.iter().any(|m| m.contains("G401:")),
        "default should flag md5.New: {all:?}"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "gosec",
        GosecOptions {
            includes: vec!["G501".into()],
            ..Default::default()
        },
    );
    let only_import = support::run_analyzer_with_settings(
        gosec(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        only_import.iter().any(|m| m.contains("G501:")),
        "{only_import:?}"
    );
    assert!(
        !only_import.iter().any(|m| m.contains("G401:")),
        "includes=[G501] should skip call rules: {only_import:?}"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "gosec",
        GosecOptions {
            excludes: vec!["G501".into()],
            ..Default::default()
        },
    );
    let no_import = support::run_analyzer_with_settings(
        gosec(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        !no_import.iter().any(|m| m.contains("G501:")),
        "{no_import:?}"
    );
    assert!(
        no_import.iter().any(|m| m.contains("G401:")),
        "{no_import:?}"
    );
}

#[test]
fn grouper_flags_ungrouped_and_multiple_decls() {
    use guff_style::GrouperOptions;

    let pkg = support::typecheck_fixture("grouper", "example.com/grouper", "bad.go");
    let mut bag = SettingsBag::new();
    bag.insert("grouper", GrouperOptions::enabled());
    let messages = support::run_analyzer_with_settings(
        grouper(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("should only use a single 'import' declaration")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("should only use grouped 'import' declarations")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("should only use a single global 'const' declaration")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("should only use grouped global 'const' declarations")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("should only use a single global 'var' declaration")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("should only use a single global 'type' declaration")),
        "{messages:?}"
    );
}

#[test]
fn grouper_allows_single_grouped_decls() {
    use guff_style::GrouperOptions;

    let pkg = support::typecheck_fixture("grouper", "example.com/grouper/ok", "ok.go");
    let mut bag = SettingsBag::new();
    bag.insert("grouper", GrouperOptions::enabled());
    let messages = support::run_analyzer_with_settings(
        grouper(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn grouper_default_is_noop() {
    let pkg = support::typecheck_fixture("grouper", "example.com/grouper/settings", "settings.go");
    let messages = support::run_analyzer(grouper(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn grouper_respects_partial_settings() {
    use guff_style::GrouperOptions;

    let pkg = support::typecheck_fixture("grouper", "example.com/grouper/settings", "settings.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "grouper",
        GrouperOptions {
            import_require_grouping: true,
            const_require_grouping: true,
            ..GrouperOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        grouper(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("should only use grouped 'import' declarations")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("should only use grouped global 'const' declarations")),
        "{messages:?}"
    );
}

#[test]
fn ireturn_flags_named_interfaces() {
    let pkg = support::typecheck_fixture("ireturn", "example.com/ireturn", "bad.go");
    let messages = support::run_analyzer(ireturn(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("NewDoer returns interface") && m.contains("Doer")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("NewFooer returns interface") && m.contains("Fooer")),
        "{messages:?}"
    );
}

#[test]
fn ireturn_allows_defaults() {
    let pkg = support::typecheck_fixture("ireturn", "example.com/ireturn/ok", "ok.go");
    let messages = support::run_analyzer(ireturn(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn ireturn_respects_reject_empty() {
    use guff_style::IreturnOptions;

    let pkg =
        support::typecheck_fixture("ireturn", "example.com/ireturn/settings", "settings.go");

    // Defaults allow empty → no diagnostic for interface{}.
    let defaults = support::run_analyzer(ireturn(), &pkg);
    assert!(
        defaults.iter().any(|m| m.contains("ReturnsLocal returns interface")),
        "{defaults:?}"
    );
    assert!(
        !defaults.iter().any(|m| m.contains("ReturnsEmpty")),
        "{defaults:?}"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "ireturn",
        IreturnOptions {
            allow: vec![],
            reject: vec!["empty".to_string()],
        },
    );
    let messages = support::run_analyzer_with_settings(
        ireturn(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("ReturnsEmpty returns interface (interface{})")),
        "{messages:?}"
    );
    assert!(
        !messages.iter().any(|m| m.contains("ReturnsLocal")),
        "{messages:?}"
    );
}

#[test]
fn iotamixing_flags_mixed_const_block() {
    let pkg = support::typecheck_fixture("iotamixing", "example.com/iotamixing", "bad.go");
    let messages = support::run_analyzer(iotamixing(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("iota mixing. keep iotas in separate blocks to consts with r-val")),
        "{messages:?}"
    );
}

#[test]
fn iotamixing_allows_separated_blocks() {
    let pkg = support::typecheck_fixture("iotamixing", "example.com/iotamixing/ok", "ok.go");
    let messages = support::run_analyzer(iotamixing(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn iotamixing_report_individual() {
    use guff_style::IotamixingOptions;

    let pkg =
        support::typecheck_fixture("iotamixing", "example.com/iotamixing/settings", "settings.go");

    let block = support::run_analyzer(iotamixing(), &pkg);
    assert_eq!(block.len(), 1, "{block:?}");
    assert!(
        block[0].contains("iota mixing. keep iotas in separate blocks to consts with r-val"),
        "{block:?}"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "iotamixing",
        IotamixingOptions {
            report_individual: true,
        },
    );
    let individual = support::run_analyzer_with_settings(
        iotamixing(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        individual
            .iter()
            .any(|m| m.contains("Above is a const with r-val")),
        "{individual:?}"
    );
    assert!(
        individual
            .iter()
            .any(|m| m.contains("Between is a const with r-val")),
        "{individual:?}"
    );
    assert!(
        individual
            .iter()
            .any(|m| m.contains("Below is a const with r-val")),
        "{individual:?}"
    );
    assert_eq!(individual.len(), 3, "{individual:?}");
}

#[test]
fn decorder_flags_multiple_decls_order_and_late_init() {
    let pkg = support::typecheck_fixture("decorder", "example.com/decorder", "bad.go");
    let messages = support::run_analyzer(decorder(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("multiple \"type\" declarations are not allowed")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("multiple \"const\" declarations are not allowed")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("multiple \"var\" declarations are not allowed")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("init func must be the first function in file")),
        "{messages:?}"
    );
}

#[test]
fn decorder_allows_grouped_decls_with_init_first() {
    let pkg = support::typecheck_fixture("decorder", "example.com/decorder/ok", "ok.go");
    let messages = support::run_analyzer(decorder(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn decorder_respects_disable_flags() {
    use guff_style::DecorderOptions;

    let pkg =
        support::typecheck_fixture("decorder", "example.com/decorder/settings", "settings.go");

    // Enabled (upstream defaults via run_analyzer): order violations.
    let flagged = support::run_analyzer(decorder(), &pkg);
    assert!(
        flagged
            .iter()
            .any(|m| m.contains("type must not be placed after func")),
        "{flagged:?}"
    );

    // Golangci defaults: all checks off → silent.
    let mut bag = SettingsBag::new();
    bag.insert("decorder", DecorderOptions::default());
    let silent = support::run_analyzer_with_settings(
        decorder(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(silent.is_empty(), "unexpected diagnostics: {silent:?}");
}

#[test]
fn tagliatelle_flags_non_camel_json_yaml() {
    let pkg = support::typecheck_fixture("tagliatelle", "example.com/tagliatelle", "bad.go");
    let messages = support::run_analyzer(tagliatelle(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("json(camel): got 'ID' want 'id'")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("json(camel): got 'UserID' want 'userId'")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("json(camel): got 'CommonServiceItem' want 'commonServiceItem'")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("yaml(camel): got 'Value' want 'value'")),
        "{messages:?}"
    );
    // A digit belongs to the word it follows and never opens one. Splitting at
    // the digit produced `Name-2` / `foo_2_bar` / `h_2_c` — fiber's
    // `header:"Name2"` and `header:"Class2"` are the first of those. `header`
    // carries no rule in this fixture: golangci-lint's wrapper defaults it.
    for want in [
        "json(camel): got 'Name2' want 'name2'",
        "json(camel): got 'Foo2Bar' want 'foo2Bar'",
        "json(camel): got 'H2C' want 'h2C'",
        "json(camel): got 'A1B2' want 'a1B2'",
        "json(camel): got 'HTTP2Server' want 'http2Server'",
        "header(header): got 'Foo2Bar' want 'Foo2-Bar'",
        "header(header): got 'H2C' want 'H2-C'",
    ] {
        assert!(
            messages.iter().any(|m| m.contains(want)),
            "missing `{want}`: {messages:?}"
        );
    }
    // `Name2` is already the header convention, so it is not a finding at all.
    assert!(
        messages.iter().all(|m| !m.contains("header(header): got 'Name2'")),
        "`Name2` is already correct for the header case: {messages:?}"
    );
}

#[test]
fn tagliatelle_allows_camel_tags() {
    let pkg =
        support::typecheck_fixture("tagliatelle", "example.com/tagliatelle/ok", "ok.go");
    let messages = support::run_analyzer(tagliatelle(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn tagliatelle_respects_rules_and_ignored_fields() {
    use guff_style::TagliatelleOptions;
    use std::collections::HashMap;

    let pkg = support::typecheck_fixture(
        "tagliatelle",
        "example.com/tagliatelle/settings",
        "settings.go",
    );

    // Defaults (camel): UserID and Name and SkipMe are wrong.
    let flagged = support::run_analyzer(tagliatelle(), &pkg);
    assert!(
        flagged.iter().any(|m| m.contains("UserID")),
        "{flagged:?}"
    );
    assert!(flagged.iter().any(|m| m.contains("Name")), "{flagged:?}");
    assert!(
        flagged.iter().any(|m| m.contains("SkipMe")),
        "{flagged:?}"
    );

    // snake + use-field-name + ignore SkipMe.
    let mut bag = SettingsBag::new();
    bag.insert(
        "tagliatelle",
        TagliatelleOptions {
            rules: HashMap::from([("json".into(), "snake".into())]),
            extended_rules: HashMap::new(),
            use_field_name: true,
            ignored_fields: vec!["SkipMe".into()],
            ignore: false,
        },
    );
    let with_settings = support::run_analyzer_with_settings(
        tagliatelle(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        with_settings
            .iter()
            .any(|m| m.contains("json(snake): got 'UserID' want 'user_id'")),
        "{with_settings:?}"
    );
    assert!(
        with_settings
            .iter()
            .any(|m| m.contains("json(snake): got 'Name' want 'name'")),
        "{with_settings:?}"
    );
    assert!(
        !with_settings.iter().any(|m| m.contains("SkipMe")),
        "SkipMe should be ignored: {with_settings:?}"
    );
}

#[test]
fn recvcheck_flags_mixed_receivers() {
    let pkg = support::typecheck_fixture("recvcheck", "example.com/recvcheck", "bad.go");
    let messages = support::run_analyzer(recvcheck(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("the methods of \"RPC\"")
                && m.contains("pointer receiver and non-pointer receiver")),
        "{messages:?}"
    );
    // Not `Period`: its pointer `UnmarshalJSON` is on the exclusion list since
    // recvcheck v0.3.x (golangci-lint 2.14.0), so it does not count.
    assert_eq!(messages.len(), 1, "{messages:?}");
}

/// The exclusion list is the *decoding* half since recvcheck v0.3.x: a value
/// `MarshalJSON` beside a pointer method is a mix again (it was excluded under
/// golangci-lint 2.12.2), and nothing else in ok.go is.
#[test]
fn recvcheck_allows_consistent_and_builtin_marshal() {
    let pkg = support::typecheck_fixture("recvcheck", "example.com/recvcheck/ok", "ok.go");
    let messages = support::run_analyzer(recvcheck(), &pkg);
    assert_eq!(
        messages,
        vec!["the methods of \"ValueType\" use pointer receiver and non-pointer receiver.".to_string()],
    );
}

/// recvcheck v0.3.2 (golangci-lint 2.16.0) excludes `*.UnmarshalJSONFrom`
/// but not `MarshalJSONTo`; `disable-builtin` reports it again. Same sets as
/// the `recvcheck-jsonfrom{,-disable}` golden cases.
#[test]
fn recvcheck_excludes_unmarshal_json_from() {
    use guff_style::RecvcheckOptions;

    let pkg = support::typecheck_fixture(
        "recvcheck",
        "example.com/recvcheck/jsonfrom",
        "jsonfrom/jsonfrom.go",
    );
    let mut messages = support::run_analyzer(recvcheck(), &pkg);
    messages.sort();
    let mix = |t: &str| format!("the methods of \"{t}\" use pointer receiver and non-pointer receiver.");
    assert_eq!(messages, vec![mix("Mixed"), mix("PtrTo")]);

    let mut bag = SettingsBag::new();
    bag.insert(
        "recvcheck",
        RecvcheckOptions {
            disable_builtin: true,
            exclusions: Vec::new(),
        },
    );
    let mut messages = support::run_analyzer_with_settings(
        recvcheck(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    messages.sort();
    assert_eq!(
        messages,
        vec![mix("Mixed"), mix("PtrTo"), mix("V2"), mix("ValFrom")]
    );
}

#[test]
fn recvcheck_respects_disable_builtin_and_exclusions() {
    use guff_style::RecvcheckOptions;

    let pkg =
        support::typecheck_fixture("recvcheck", "example.com/recvcheck/settings", "settings.go");

    // Default: UnmarshalJSON excluded → only SQL mixed receivers.
    let flagged = support::run_analyzer(recvcheck(), &pkg);
    assert!(
        flagged.iter().any(|m| m.contains("the methods of \"SQL\"")),
        "{flagged:?}"
    );
    assert!(
        !flagged.iter().any(|m| m.contains("JSON")),
        "UnmarshalJSON should be built-in excluded: {flagged:?}"
    );

    // disable-builtin: JSON also flagged.
    let mut bag = SettingsBag::new();
    bag.insert(
        "recvcheck",
        RecvcheckOptions {
            disable_builtin: true,
            exclusions: Vec::new(),
        },
    );
    let with_disabled = support::run_analyzer_with_settings(
        recvcheck(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        with_disabled
            .iter()
            .any(|m| m.contains("the methods of \"JSON\"")),
        "{with_disabled:?}"
    );
    assert!(
        with_disabled
            .iter()
            .any(|m| m.contains("the methods of \"SQL\"")),
        "{with_disabled:?}"
    );

    // exclusions: SQL.Value → SQL clean; JSON still excluded by builtin.
    let mut bag = SettingsBag::new();
    bag.insert(
        "recvcheck",
        RecvcheckOptions {
            disable_builtin: false,
            exclusions: vec!["SQL.Value".into()],
        },
    );
    let with_excl = support::run_analyzer_with_settings(
        recvcheck(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        with_excl.is_empty(),
        "SQL.Value exclusion + builtin Unmarshal should clear all: {with_excl:?}"
    );
}

#[test]
fn iface_flags_identical_interfaces_by_default() {
    let pkg = support::typecheck_fixture("iface", "example.com/iface", "bad.go");
    let messages = support::run_analyzer(iface(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("interface 'Pinger'") && m.contains("Healthcheck")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("interface 'Healthcheck'") && m.contains("Pinger")),
        "{messages:?}"
    );
    // Default enable is identical only — Granter unused must not be reported.
    assert!(
        !messages.iter().any(|m| m.contains("Granter")),
        "unused should be off by default: {messages:?}"
    );
    assert_eq!(messages.len(), 2, "{messages:?}");
}

#[test]
fn iface_allows_distinct_and_used_interfaces() {
    let pkg = support::typecheck_fixture("iface", "example.com/iface/ok", "ok.go");
    let messages = support::run_analyzer(iface(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn iface_respects_enable_unused_settings() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::IfaceOptions;

    let pkg = support::typecheck_fixture("iface", "example.com/iface/settings", "settings.go");

    // Default: identical only (Alpha/Beta).
    let flagged = support::run_analyzer(iface(), &pkg);
    assert!(
        flagged.iter().any(|m| m.contains("interface 'Alpha'")),
        "{flagged:?}"
    );
    assert!(
        !flagged.iter().any(|m| m.contains("Orphan")),
        "{flagged:?}"
    );

    // enable unused only: Orphan, not Alpha/Beta identical.
    let mut bag = SettingsBag::new();
    bag.insert(
        "iface",
        IfaceOptions {
            enable: vec!["unused".into()],
            unused_exclude: String::new(),
            unusedmethod_exclude: String::new(),
        },
    );
    let messages = support::run_analyzer_with_settings(
        iface(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("interface 'Orphan'") && m.contains("not used")),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("interface 'Alpha'")),
        "identical-only interfaces are also unused: {messages:?}"
    );
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("identical methods") || m.contains("redundancy")),
        "{messages:?}"
    );
}

#[test]
fn thelper_flags_begin_first_name() {
    let pkg = support::typecheck_fixture("thelper", "example.com/thelper", "bad.go");
    let messages = support::run_analyzer(thelper(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("test helper function should start from t.Helper()")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("parameter *testing.T should be the first")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("parameter *testing.T should have name t")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("test helper function should start from b.Helper()")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("parameter *testing.B should have name b")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("test helper function should start from tb.Helper()")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("parameter testing.TB should have name tb")),
        "{messages:?}"
    );
    // anotherCheck is also called from check → not filtered.
    assert!(
        messages
            .iter()
            .any(|m| m.contains("test helper function should start from t.Helper()")),
        "{messages:?}"
    );
    // Anonymous subtest / Test* entry points should not appear alone as false positives.
    assert!(
        !messages.iter().any(|m| m.contains("TestSomething")),
        "{messages:?}"
    );
}

#[test]
fn thelper_allows_valid_helpers_and_filtered_subtests() {
    let pkg = support::typecheck_fixture("thelper", "example.com/thelper/ok", "ok.go");
    let messages = support::run_analyzer(thelper(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn thelper_respects_kind_settings() {
    use guff_style::{ThelperKindOptions, ThelperOptions};

    let pkg = support::typecheck_fixture("thelper", "example.com/thelper/settings", "settings.go");

    // Default: begin reports helperWithoutHelper.
    let flagged = support::run_analyzer(thelper(), &pkg);
    assert!(
        flagged
            .iter()
            .any(|m| m.contains("test helper function should start from t.Helper()")),
        "{flagged:?}"
    );

    // begin off, name on: only wrong name.
    let mut bag = SettingsBag::new();
    bag.insert(
        "thelper",
        ThelperOptions {
            test: ThelperKindOptions {
                first: false,
                name: true,
                begin: false,
            },
            ..ThelperOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        thelper(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("parameter *testing.T should have name t")),
        "{messages:?}"
    );
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("test helper function should start from t.Helper()")),
        "{messages:?}"
    );
}

#[test]
fn copyloopvar_flags_redundant_copies() {
    let pkg = support::typecheck_fixture("copyloopvar", "example.com/copyloopvar", "bad.go");
    let messages = support::run_analyzer(copyloopvar(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("for") && m.contains("\"i\"")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("for") && m.contains("\"v\"")),
        "{messages:?}"
    );
}

#[test]
fn asasalint_flags_only_the_interface_spelling() {
    // The pinned asasalint is two unchecked type assertions —
    // `typ.(*types.Slice)` and `Elem().(*types.Interface)` — and neither
    // unaliases. Under `gotypesalias=1`, the default since Go 1.23, `any` is an
    // `*types.Alias`, so only code spelling `interface{}` on both sides is
    // reported. guff unaliased both and reported the `any` spellings too; k6
    // `internal/js/modules/k6/browser/common/element_handle.go:516` is one.
    let pkg = support::typecheck_fixture("asasalint", "example.com/asasalint", "bad.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<i64> = support::run_analyzer_diagnostics(asasalint(), &pkg)
        .into_iter()
        .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line)
        .collect();
    got.sort_unstable();
    assert_eq!(got, vec![14, 23, 27, 28], "{got:?}");
}

#[test]
fn asasalint_allows_spread_and_the_any_spelling() {
    // Eleven silent shapes: a `...` spread, plain elements, a builtin
    // exclusion, `[]any` into `...any`, either mixture of the two spellings, an
    // alias for the slice type, an alias for the element, and a *named* slice
    // type — the last one silent in both tools, because a `Named` is not a
    // `*types.Slice` either.
    let pkg = support::typecheck_fixture("asasalint", "example.com/asasalint/ok", "ok.go");
    let messages = support::run_analyzer(asasalint(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn asasalint_respects_exclude_settings() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::AsasalintOptions;

    let pkg = support::typecheck_fixture(
        "asasalint",
        "example.com/asasalint/settings",
        "settings.go",
    );

    // Default: Append is reported.
    let flagged = support::run_analyzer(asasalint(), &pkg);
    assert!(
        flagged
            .iter()
            .any(|m| m.contains("pass []any as any to func Append")),
        "{flagged:?}"
    );

    // With exclude: Append is silenced.
    let mut bag = SettingsBag::new();
    bag.insert(
        "asasalint",
        AsasalintOptions {
            exclude: vec!["Append".into()],
            use_builtin_exclusions: false,
        },
    );
    let messages = support::run_analyzer_with_settings(
        asasalint(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn reassign_flags_other_package_err_and_eof() {
    let pkg = support::typecheck_fixture("reassign", "example.com/reassign", "bad.go");
    let messages = support::run_analyzer(reassign(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("reassigning variable ErrB in other package b")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("reassigning variable EOF in other package io")),
        "{messages:?}"
    );
    assert!(
        !messages.iter().any(|m| m.contains("NotErr")),
        "NotErr should not match default pattern: {messages:?}"
    );
    assert!(
        !messages.iter().any(|m| m.contains("ErrSt")),
        "struct field should not be reported: {messages:?}"
    );
    assert_eq!(messages.len(), 2, "{messages:?}");
}

#[test]
fn reassign_allows_local_and_non_matching() {
    let pkg = support::typecheck_fixture("reassign", "example.com/reassign/ok", "ok.go");
    let messages = support::run_analyzer(reassign(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn reassign_respects_patterns_settings() {
    use guff_style::ReassignOptions;

    let pkg = support::typecheck_fixture("reassign", "example.com/reassign/settings", "settings.go");

    // Default: only ErrB.
    let flagged = support::run_analyzer(reassign(), &pkg);
    assert!(
        flagged
            .iter()
            .any(|m| m.contains("reassigning variable ErrB")),
        "{flagged:?}"
    );
    assert!(
        !flagged.iter().any(|m| m.contains("NotErr")),
        "{flagged:?}"
    );

    // patterns: [".*"] → both.
    let mut bag = SettingsBag::new();
    bag.insert(
        "reassign",
        ReassignOptions {
            patterns: vec![".*".into()],
        },
    );
    let messages = support::run_analyzer_with_settings(
        reassign(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("reassigning variable ErrB")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("reassigning variable NotErr")),
        "{messages:?}"
    );
    assert_eq!(messages.len(), 2, "{messages:?}");
}

#[test]
fn interfacebloat_flags_large_interface() {
    let pkg =
        support::typecheck_fixture("interfacebloat", "example.com/interfacebloat", "bad.go");
    let messages = support::run_analyzer(interfacebloat(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(
        messages[0].contains("the interface has more than 10 methods: 11"),
        "{messages:?}"
    );
}

#[test]
fn interfacebloat_allows_interfaces_within_limit() {
    let pkg =
        support::typecheck_fixture("interfacebloat", "example.com/interfacebloat/ok", "ok.go");
    let messages = support::run_analyzer(interfacebloat(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn interfacebloat_respects_custom_max() {
    use guff_style::InterfacebloatOptions;

    let pkg = support::typecheck_fixture(
        "interfacebloat",
        "example.com/interfacebloat/settings",
        "settings.go",
    );

    // Default max (10): three-method interface is fine.
    assert!(support::run_analyzer(interfacebloat(), &pkg).is_empty());

    // max = 2: the three-method interface is now flagged.
    let mut bag = SettingsBag::new();
    bag.insert("interfacebloat", InterfacebloatOptions { max: 2 });
    let flagged = support::run_analyzer_with_settings(
        interfacebloat(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    assert!(
        flagged[0].contains("the interface has more than 2 methods: 3"),
        "{flagged:?}"
    );
}

#[test]
fn embeddedstructfieldcheck_flags_order_and_spacing() {
    let pkg = support::typecheck_fixture(
        "embeddedstructfieldcheck",
        "example.com/embeddedstructfieldcheck",
        "bad.go",
    );
    let messages = support::run_analyzer(embeddedstructfieldcheck(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("there must be an empty line separating embedded fields")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("embedded fields should be listed before regular fields")),
        "{messages:?}"
    );
    assert!(
        messages.len() >= 4,
        "expected order + spacing reports: {messages:?}"
    );
}

#[test]
fn embeddedstructfieldcheck_allows_sorted_with_blank_line() {
    let pkg = support::typecheck_fixture(
        "embeddedstructfieldcheck",
        "example.com/embeddedstructfieldcheck/ok",
        "ok.go",
    );
    let messages = support::run_analyzer(embeddedstructfieldcheck(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn embeddedstructfieldcheck_empty_line_respects_field_doc() {
    // Upstream comments-empty-line: Field.Doc must be used so a blank line
    // between embedded and a documented regular field is accepted.
    let pkg = support::typecheck_fixture(
        "embeddedstructfieldcheck",
        "example.com/embeddedstructfieldcheck/comments",
        "comments.go",
    );
    let messages = support::run_analyzer(embeddedstructfieldcheck(), &pkg);
    assert!(
        !messages.iter().any(|m| m.contains("ValidStructWithSingleLineComments")
            || (m.contains("there must be an empty line") && m.contains("time.Time") && !m.contains("version"))),
        "valid blank+doc case must not flag: {messages:?}"
    );
    let spacing: Vec<_> = messages
        .iter()
        .filter(|m| m.contains("there must be an empty line separating embedded fields"))
        .collect();
    assert_eq!(
        spacing.len(),
        2,
        "expected two missing-blank reports (single + multi-line doc): {messages:?}"
    );
}

#[test]
fn embeddedstructfieldcheck_respects_settings() {
    use guff_style::EmbeddedstructfieldcheckOptions;

    let pkg = support::typecheck_fixture(
        "embeddedstructfieldcheck",
        "example.com/embeddedstructfieldcheck/settings",
        "settings.go",
    );

    // Defaults: empty-line on → missing blank line flagged; forbid-mutex off → mutex OK.
    let default_msgs = support::run_analyzer(embeddedstructfieldcheck(), &pkg);
    assert!(
        default_msgs
            .iter()
            .any(|m| m.contains("there must be an empty line separating embedded fields")),
        "{default_msgs:?}"
    );
    assert!(
        !default_msgs.iter().any(|m| m.contains("should not be embedded")),
        "mutex should be allowed by default: {default_msgs:?}"
    );

    // empty-line off + forbid-mutex on.
    let mut bag = SettingsBag::new();
    bag.insert(
        "embeddedstructfieldcheck",
        EmbeddedstructfieldcheckOptions {
            empty_line: false,
            forbid_mutex: true,
        },
    );
    let flagged = support::run_analyzer_with_settings(
        embeddedstructfieldcheck(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        !flagged
            .iter()
            .any(|m| m.contains("there must be an empty line")),
        "empty-line:false should skip spacing: {flagged:?}"
    );
    assert!(
        flagged
            .iter()
            .any(|m| m.contains("sync.Mutex should not be embedded")),
        "{flagged:?}"
    );
    assert!(
        flagged
            .iter()
            .any(|m| m.contains("sync.RWMutex should not be embedded")),
        "{flagged:?}"
    );
    assert_eq!(flagged.len(), 3, "{flagged:?}"); // Mutex, *Mutex, RWMutex
}

#[test]
fn gochecksumtype_flags_incomplete_and_bad_decl() {
    let pkg = support::typecheck_fixture("gochecksumtype", "example.com/gochecksumtype", "bad.go");
    let messages = support::run_analyzer(gochecksumtype(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("type 'One' is not an interface")),
        "{messages:?}"
    );
    let missing: Vec<_> = messages
        .iter()
        .filter(|m| m.contains("exhaustiveness check failed") && m.contains("missing cases for Two"))
        .collect();
    assert!(
        missing.len() >= 2,
        "expected ≥2 incomplete switches (no default + panic default): {messages:?}"
    );
}

#[test]
fn gochecksumtype_allows_exhaustive() {
    let pkg =
        support::typecheck_fixture("gochecksumtype", "example.com/gochecksumtype/ok", "ok.go");
    let messages = support::run_analyzer(gochecksumtype(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn gochecksumtype_respects_settings() {
    use guff_style::GochecksumtypeOptions;

    let pkg = support::typecheck_fixture(
        "gochecksumtype",
        "example.com/gochecksumtype/settings",
        "settings.go",
    );

    // Default: non-panic default satisfies exhaustiveness.
    let default_msgs = support::run_analyzer(gochecksumtype(), &pkg);
    assert!(
        default_msgs.is_empty(),
        "default should allow non-panic default: {default_msgs:?}"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "gochecksumtype",
        GochecksumtypeOptions {
            default_signifies_exhaustive: false,
            include_shared_interfaces: false,
        },
    );
    let flagged = support::run_analyzer_with_settings(
        gochecksumtype(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        flagged
            .iter()
            .any(|m| m.contains("exhaustiveness check failed") && m.contains("missing cases for Two")),
        "{flagged:?}"
    );
}

#[test]
fn inamedparam_flags_unnamed_interface_params() {
    let pkg = support::typecheck_fixture("inamedparam", "example.com/inamedparam", "bad.go");
    let messages = support::run_analyzer(inamedparam(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("interface method SingleParam must have named param for type context.Context")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("interface method WithoutName must have named param for type context.Context")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("interface method WithoutName must have named param for type int")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("interface method WithoutName must have named param for type bool")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("interface method WithoutName must have all named params")),
        "{messages:?}"
    );
    assert_eq!(messages.len(), 5, "{messages:?}");
}

#[test]
fn inamedparam_allows_named_params() {
    let pkg =
        support::typecheck_fixture("inamedparam", "example.com/inamedparam/ok", "ok.go");
    let messages = support::run_analyzer(inamedparam(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn inamedparam_respects_skip_single_param() {
    use guff_style::InamedparamOptions;

    let pkg = support::typecheck_fixture(
        "inamedparam",
        "example.com/inamedparam/settings",
        "settings.go",
    );

    // Default: single unnamed param is flagged.
    let flagged = support::run_analyzer(inamedparam(), &pkg);
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    assert!(
        flagged[0].contains("interface method Run must have named param for type context.Context"),
        "{flagged:?}"
    );

    // skip-single-param: true → no report.
    let mut bag = SettingsBag::new();
    bag.insert(
        "inamedparam",
        InamedparamOptions {
            skip_single_param: true,
        },
    );
    let skipped = support::run_analyzer_with_settings(
        inamedparam(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(skipped.is_empty(), "unexpected diagnostics: {skipped:?}");
}

#[test]
fn arangolint_flags_missing_allow_implicit_and_query_concatenation() {
    let pkg = support::typecheck_fixture("arangolint", "example.com/arangolint", "bad.go");
    let messages = support::run_analyzer(arangolint(), &pkg);
    let missing = messages
        .iter()
        .filter(|m| m.contains("missing AllowImplicit option"))
        .count();
    assert_eq!(missing, 2, "{messages:?}");
    let concat = messages
        .iter()
        .filter(|m| m.contains("query string uses concatenation instead of bind variables"))
        .count();
    assert_eq!(concat, 3, "{messages:?}");
}

#[test]
fn arangolint_allows_explicit_options_and_static_queries() {
    let pkg = support::typecheck_fixture("arangolint", "example.com/arangolint/ok", "ok.go");
    let messages = support::run_analyzer(arangolint(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn clickhouselint_flags_missing_err_and_batch_close() {
    let pkg = support::typecheck_fixture("clickhouselint", "example.com/clickhouselint", "bad.go");
    let messages = support::run_analyzer(clickhouselint(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Err() must be checked after")),
        "missing rows.Err diagnostic: {messages:?}"
    );
    let batch = messages
        .iter()
        .filter(|m| m.contains("must be closed defensively"))
        .count();
    assert!(batch >= 2, "expected ≥2 missing Close diagnostics: {messages:?}");
    assert!(
        messages
            .iter()
            .any(|m| m.contains("assigned to blank identifier")),
        "missing blank Batch diagnostic: {messages:?}"
    );
}

#[test]
fn clickhouselint_allows_err_defer_close_and_return() {
    let pkg =
        support::typecheck_fixture("clickhouselint", "example.com/clickhouselint/ok", "ok.go");
    let messages = support::run_analyzer(clickhouselint(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn wsl_v5_flags_cuddle_and_err_whitespace() {
    let pkg = support::typecheck_fixture("wsl_v5", "example.com/wsl_v5", "bad.go");
    let messages = support::run_analyzer(wsl_v5(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("too many statements above if")),
        "expected too-many-statements if: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("no shared variables above if")),
        "expected no-shared if: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("never cuddle decl")),
        "expected never cuddle decl: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("unnecessary whitespace (err)")),
        "expected err whitespace: {messages:?}"
    );
}

#[test]
fn wsl_v5_allows_proper_spacing() {
    let pkg = support::typecheck_fixture("wsl_v5", "example.com/wsl_v5/ok", "ok.go");
    let messages = support::run_analyzer(wsl_v5(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn wsl_v5_respects_cuddle_max_statements() {
    use guff_style::WslV5Options;

    let pkg = support::typecheck_fixture("wsl_v5", "example.com/wsl_v5/settings", "settings.go");
    assert!(
        !support::run_analyzer(wsl_v5(), &pkg).is_empty(),
        "default cuddle-max=1 should flag settings.go"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "wsl_v5",
        WslV5Options {
            cuddle_max_statements: 2,
            ..WslV5Options::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        wsl_v5(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "cuddle-max-statements=2 should allow two shared assigns: {messages:?}"
    );
}

#[test]
fn containedctx_flags_context_fields() {
    let pkg = support::typecheck_fixture("containedctx", "example.com/containedctx", "bad.go");
    let messages = support::run_analyzer(containedctx(), &pkg);
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(
        messages
            .iter()
            .all(|m| m.contains("found a struct that contains a context.Context field")),
        "{messages:?}"
    );
}

#[test]
fn canonicalheader_flags_non_canonical_keys() {
    let pkg =
        support::typecheck_fixture("canonicalheader", "example.com/canonicalheader", "bad.go");
    let messages = support::run_analyzer(canonicalheader(), &pkg);
    // The golangci/canonicalheader fork (golangci-lint 2.14.0): one message,
    // `use <canonical> instead of <given>`, for literals and constants alike.
    let has = |m: &str| messages.iter().any(|x| x == m);
    assert!(has("use \"Test-Header\" instead of \"Test-HEader\""), "{messages:?}");
    assert!(
        has("use \"Raw-String-Literal\" instead of \"Raw-STRING-Literal\""),
        "{messages:?}"
    );
    assert!(has("use \"Testheadervalue\" instead of \"testHeaderValue\""), "{messages:?}");
    // `etag` **is** reported, with the table's spelling. lasiar's version
    // (golangci-lint 2.12.2) returned on `isWellKnown` and stayed silent; the
    // fork makes the table the canonical spelling instead.
    assert!(has("use \"ETag\" instead of \"etag\""), "{messages:?}");
    assert!(messages.len() >= 7, "{messages:?}");
}

/// Until golangci-lint 2.15.0, canonicalheader picked one `net/http` object
/// named `Header` from `TypesInfo.Uses` (whichever the map handed it first) and
/// required every receiver to be identical to its type, so a package whose only
/// candidate was the method `ResponseWriter.Header` — type `func() Header` —
/// was always silent. 2.15.0's fork checks the receiver itself
/// (`isHTTPHeader`), and the method-only package reports like any other.
#[test]
fn canonicalheader_reports_when_only_the_responsewriter_method_is_used() {
    let pkg = support::typecheck_fixture(
        "canonicalheader",
        "example.com/canonicalheader/methodonly",
        "methodonly.go",
    );
    let messages = support::run_analyzer(canonicalheader(), &pkg);
    assert_eq!(messages.len(), 5, "{messages:?}");
}

/// The field-only package, reported before and after 2.15.0.
#[test]
fn canonicalheader_checks_when_the_request_field_is_used() {
    let pkg = support::typecheck_fixture(
        "canonicalheader",
        "example.com/canonicalheader/fieldonly",
        "fieldonly.go",
    );
    let mut messages = support::run_analyzer(canonicalheader(), &pkg);
    messages.sort();
    assert_eq!(
        messages,
        vec![
            "use \"Content-Type\" instead of \"content-type\"",
            "use \"If-None-Match\" instead of \"if-none-match\"",
        ],
        "{messages:?}"
    );
}

#[test]
fn canonicalheader_allows_canonical_keys() {
    let pkg =
        support::typecheck_fixture("canonicalheader", "example.com/canonicalheader/ok", "ok.go");
    let messages = support::run_analyzer(canonicalheader(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn containedctx_allows_non_context_fields() {
    let pkg =
        support::typecheck_fixture("containedctx", "example.com/containedctx/ok", "ok.go");
    let messages = support::run_analyzer(containedctx(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn spancheck_flags_unassigned_and_missing_end() {
    let pkg = support::typecheck_fixture("spancheck", "example.com/spancheck", "bad.go");
    let messages = spancheck_with_harness_starter(&pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("span is unassigned, probable memory leak")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains(".End is not called on all paths")),
        "{messages:?}"
    );
}

#[test]
fn spancheck_allows_end_calls() {
    let pkg = support::typecheck_fixture("spancheck", "example.com/spancheck/ok", "ok.go");
    let messages = spancheck_with_harness_starter(&pkg);
    assert!(messages.is_empty(), "{messages:?}");
}

/// This harness type-checks a stub dependency under its package *name*, so
/// the stub's `Start` renders as `(trace.Tracer).Start` rather than
/// `(go.opentelemetry.io/otel/trace.Tracer).Start`, and upstream's default
/// start signature (matched verbatim, as upstream does) never fires. Add the
/// harness's rendering as an extra signature; the real import paths are pinned
/// by the golden cases `spancheck*`.
fn spancheck_with_harness_starter(pkg: &Arc<guff_packages::Package>) -> Vec<String> {
    let mut bag = SettingsBag::new();
    bag.insert(
        "spancheck",
        guff_style::SpancheckOptions {
            extra_start_span_signatures: vec![r"\(trace.Tracer\).Start:opentelemetry".into()],
            ..Default::default()
        },
    );
    support::run_analyzer_with_settings(
        spancheck(),
        pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    )
}

#[test]
fn nonamedreturns_flags_named_returns() {
    let pkg = support::typecheck_fixture("nonamedreturns", "example.com/nonamedreturns", "bad.go");
    let messages = support::run_analyzer(nonamedreturns(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("named return \"i\" with type \"int\" found")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("named return \"err\" with type \"error\" found")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("named return \"a\" with type \"int\" found")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("named return \"b\" with type \"string\" found")),
        "{messages:?}"
    );
    assert_eq!(messages.len(), 5, "{messages:?}");
}

#[test]
fn nonamedreturns_allows_unnamed_and_error_in_defer() {
    let pkg =
        support::typecheck_fixture("nonamedreturns", "example.com/nonamedreturns/ok", "ok.go");
    let messages = support::run_analyzer(nonamedreturns(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn nonamedreturns_report_error_in_defer() {
    use guff_style::NonamedreturnsOptions;

    let pkg = support::typecheck_fixture(
        "nonamedreturns",
        "example.com/nonamedreturns/report",
        "report_error.go",
    );

    // Default: error-in-defer exemption applies → only named int flagged.
    let flagged = support::run_analyzer(nonamedreturns(), &pkg);
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    assert!(
        flagged[0].contains("named return \"i\" with type \"int\" found"),
        "{flagged:?}"
    );

    // report-error-in-defer: true → both flagged.
    let mut bag = SettingsBag::new();
    bag.insert(
        "nonamedreturns",
        NonamedreturnsOptions {
            report_error_in_defer: true,
            allow_unused_named_returns: false,
        },
    );
    let reported = support::run_analyzer_with_settings(
        nonamedreturns(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert_eq!(reported.len(), 2, "{reported:?}");
    assert!(
        reported
            .iter()
            .any(|m| m.contains("named return \"err\" with type \"error\" found")),
        "{reported:?}"
    );
}

#[test]
fn nonamedreturns_allow_unused_named_returns() {
    use guff_style::NonamedreturnsOptions;

    let pkg = support::typecheck_fixture(
        "nonamedreturns",
        "example.com/nonamedreturns/allow",
        "allow_unused.go",
    );

    // Default: all named returns (except underscore) are flagged.
    let flagged = support::run_analyzer(nonamedreturns(), &pkg);
    assert!(
        flagged
            .iter()
            .any(|m| m.contains("named return \"sum\" with type \"int\" found")),
        "{flagged:?}"
    );

    // allow-unused: only referenced / naked-return cases.
    let mut bag = SettingsBag::new();
    bag.insert(
        "nonamedreturns",
        NonamedreturnsOptions {
            report_error_in_defer: false,
            allow_unused_named_returns: true,
        },
    );
    let messages = support::run_analyzer_with_settings(
        nonamedreturns(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(
        messages.iter().any(|m| m.contains(
            "named return \"sum\" with type \"int\" must not be referenced or used by a naked return"
        )),
        "{messages:?}"
    );
}

#[test]
fn testpackage_flags_same_package_tests() {
    let pkg = support::typecheck_fixture(
        "testpackage",
        "example.com/testpackage",
        "bad_test.go",
    );
    let messages = support::run_analyzer(testpackage(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(
        messages[0].contains("package should be `testpackage_test` instead of `testpackage`"),
        "{messages:?}"
    );
}

#[test]
fn testpackage_allows_external_test_package() {
    let pkg = support::typecheck_fixture(
        "testpackage",
        "example.com/testpackage_test",
        "ok_test.go",
    );
    let messages = support::run_analyzer(testpackage(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn testpackage_skips_internal_test_by_default() {
    let pkg = support::typecheck_fixture(
        "testpackage",
        "example.com/testpackage/internal",
        "internal_test.go",
    );
    let messages = support::run_analyzer(testpackage(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn testpackage_allows_main_by_default() {
    let pkg = support::typecheck_fixture(
        "testpackage",
        "example.com/testpackage/main",
        "main_test.go",
    );
    let messages = support::run_analyzer(testpackage(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn testpackage_respects_allow_packages_settings() {
    use guff_style::TestpackageOptions;

    let pkg = support::typecheck_fixture(
        "testpackage",
        "example.com/testpackage/settings",
        "settings_test.go",
    );

    // Default allow-packages is only `main` → flagged.
    let flagged = support::run_analyzer(testpackage(), &pkg);
    assert_eq!(flagged.len(), 1, "{flagged:?}");
    assert!(
        flagged[0].contains("package should be `allowed_test` instead of `allowed`"),
        "{flagged:?}"
    );

    // Custom allow-packages includes `allowed` → clean.
    let mut bag = SettingsBag::new();
    bag.insert(
        "testpackage",
        TestpackageOptions {
            skip_regexp: r"(export|internal)_test\.go".into(),
            allow_packages: vec!["allowed".into()],
        },
    );
    let allowed = support::run_analyzer_with_settings(
        testpackage(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(allowed.is_empty(), "unexpected diagnostics: {allowed:?}");
}

#[test]
fn paralleltest_flags_missing_parallel() {
    let pkg = support::typecheck_fixture(
        "paralleltest",
        "example.com/paralleltest",
        "bad_test.go",
    );
    let messages = support::run_analyzer(paralleltest(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Function TestMissingParallel missing the call to method parallel")),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains(
            "Range statement for test TestRangeMissingParallel missing the call to method parallel in test Run"
        )),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains(
            "Function TestSubtestsMissingParallel missing the call to method parallel in the test run"
        )),
        "{messages:?}"
    );
}

#[test]
fn paralleltest_allows_valid_parallel_usage() {
    let pkg = support::typecheck_fixture(
        "paralleltest",
        "example.com/paralleltest/ok",
        "ok_test.go",
    );
    // golangci-lint always passes settings, with `ignoreloopVar` on from
    // run.go 1.22 — the version this fixture's per-iteration `tt` relies on.
    let mut bag = SettingsBag::new();
    bag.insert(
        "paralleltest",
        guff_style::ParalleltestOptions {
            ignore_loop_var: true,
            ..Default::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        paralleltest(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");

    // The bare analyzer (upstream's flag default) still checks the capture.
    let messages = support::run_analyzer(paralleltest(), &pkg);
    assert_eq!(
        messages,
        vec!["Range statement for test TestRangeWithParallel does not reinitialise the variable tt\n".to_string()]
    );
}

#[test]
fn paralleltest_respects_settings() {
    use guff_style::ParalleltestOptions;

    let pkg = support::typecheck_fixture(
        "paralleltest",
        "example.com/paralleltest/settings",
        "settings_test.go",
    );

    // Default: missing parallel is flagged; cleanup not checked.
    let flagged = support::run_analyzer(paralleltest(), &pkg);
    assert!(
        flagged
            .iter()
            .any(|m| m.contains("Function TestMissingButIgnored missing the call to method parallel")),
        "{flagged:?}"
    );
    assert!(
        !flagged.iter().any(|m| m.contains("uses defer with t.Parallel")),
        "{flagged:?}"
    );

    // ignore-missing + check-cleanup.
    let mut bag = SettingsBag::new();
    bag.insert(
        "paralleltest",
        ParalleltestOptions {
            ignore_missing: true,
            ignore_missing_subtests: false,
            check_cleanup: true,
            ignore_loop_var: false,
        },
    );
    let messages = support::run_analyzer_with_settings(
        paralleltest(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("Function TestMissingButIgnored missing the call to method parallel")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Function TestCleanupDefer uses defer with t.Parallel")),
        "{messages:?}"
    );
}

#[test]
fn tparallel_flags_mismatched_parallel_and_defer() {
    let pkg = support::typecheck_fixture("tparallel", "example.com/tparallel", "bad_test.go");
    let messages = support::run_analyzer(tparallel(), &pkg);
    assert!(
        messages.iter().any(|m| m.contains(
            "Test_Func1 should call t.Parallel on the top level as well as its subtests"
        )),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Test_Func2's subtests should call t.Parallel")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Test_Cleanup1 should use t.Cleanup instead of defer")),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains(
            "Test_Table1 should call t.Parallel on the top level as well as its subtests"
        )),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Test_Table1 should use t.Cleanup instead of defer")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Test_Table2's subtests should call t.Parallel")),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains(
            "Test_NamedSub should call t.Parallel on the top level as well as its subtests"
        )),
        "{messages:?}"
    );
}

#[test]
fn tparallel_allows_consistent_parallel_usage() {
    let pkg =
        support::typecheck_fixture("tparallel", "example.com/tparallel/ok", "ok_test.go");
    let messages = support::run_analyzer(tparallel(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn intrange_flags_classic_for_and_range_len() {
    let pkg = support::typecheck_fixture("intrange", "example.com/intrange", "bad.go");
    let messages = support::run_analyzer(intrange(), &pkg);
    assert!(
        messages
            .iter()
            .filter(|m| m.contains("for loop can be changed to use an integer range"))
            .count()
            >= 8,
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("for loop can be changed to `i := range s`")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("for loop can be changed to `range s`")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("returned by a function or method")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("not part of the loop's scope")),
        "{messages:?}"
    );
}

#[test]
fn intrange_allows_already_modern_or_unsafe_loops() {
    let pkg = support::typecheck_fixture("intrange", "example.com/intrange/ok", "ok.go");
    let messages = support::run_analyzer(intrange(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn gochecknoinits_flags_init_functions() {
    let pkg = support::typecheck_fixture("gochecknoinits", "example.com/gochecknoinits", "bad.go");
    let messages = support::run_analyzer(gochecknoinits(), &pkg);
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(
        messages.iter().all(|m| m.contains("`init` function")),
        "{messages:?}"
    );
}

#[test]
fn gochecknoinits_allows_methods_and_other_names() {
    let pkg =
        support::typecheck_fixture("gochecknoinits", "example.com/gochecknoinits/ok", "ok.go");
    assert!(support::run_analyzer(gochecknoinits(), &pkg).is_empty());
}

#[test]
fn gochecknoglobals_flags_package_level_vars() {
    let pkg =
        support::typecheck_fixture("gochecknoglobals", "example.com/gochecknoglobals", "bad.go");
    let messages = support::run_analyzer(gochecknoglobals(), &pkg);
    for name in ["myVar", "myVar1", "myVar2", "Version", "version22", "theVar"] {
        assert!(
            messages
                .iter()
                .any(|m| m.contains(&format!("{name} is a global variable"))),
            "missing {name}: {messages:?}"
        );
    }
    assert_eq!(messages.len(), 6, "{messages:?}");
}

#[test]
fn gochecknoglobals_allows_exceptions() {
    let pkg = support::typecheck_fixture(
        "gochecknoglobals",
        "example.com/gochecknoglobals/ok",
        "ok.go",
    );
    let messages = support::run_analyzer(gochecknoglobals(), &pkg);
    assert!(
        messages.is_empty(),
        "unexpected diagnostics: {messages:?}"
    );
}

#[test]
fn gocheckcompilerdirectives_flags_space_and_unknown() {
    let pkg = support::typecheck_fixture(
        "gocheckcompilerdirectives",
        "example.com/gocheckcompilerdirectives",
        "bad.go",
    );
    let messages = support::run_analyzer(gocheckcompilerdirectives(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("compiler directive contains space: // go:embed")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("compiler directive contains space: //    go:embed")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("compiler directive unrecognized: //go:genrate")),
        "{messages:?}"
    );
    assert_eq!(messages.len(), 3, "{messages:?}");
}

#[test]
fn gocheckcompilerdirectives_allows_valid_directives() {
    let pkg = support::typecheck_fixture(
        "gocheckcompilerdirectives",
        "example.com/gocheckcompilerdirectives/ok",
        "ok.go",
    );
    let messages = support::run_analyzer(gocheckcompilerdirectives(), &pkg);
    assert!(
        messages.is_empty(),
        "unexpected diagnostics: {messages:?}"
    );
}

#[test]
fn forbidigo_flags_default_print_patterns() {
    let pkg = support::typecheck_fixture("forbidigo", "example.com/forbidigo", "bad.go");
    let messages = support::run_analyzer(forbidigo(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("use of `fmt.Println` forbidden")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("use of `fmt.Printf` forbidden")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("use of `print` forbidden")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("use of `println` forbidden")),
        "{messages:?}"
    );
    assert_eq!(messages.len(), 4, "{messages:?}");
}

#[test]
fn forbidigo_allows_sprintf() {
    let pkg = support::typecheck_fixture("forbidigo", "example.com/forbidigo/ok", "ok.go");
    let messages = support::run_analyzer(forbidigo(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

/// `analyze-types`: a pattern is matched against the *resolved* text
/// (`expandMatchText`), not the source text.
///
/// The pattern below reads `^user\.` and the fixture never writes `user.` in
/// its source — every call goes through an alias (`osu`, `user2`) or a
/// variable. A port that matches the source text scores zero here. The last
/// shape is the opposite trap: a local type named `user` whose *source* text
/// matches and whose resolved text (`forbidigotypes.user.Lookup`) does not.
///
/// `(line, message)`, not a count: five of the six differ only in a name.
#[test]
fn forbidigo_analyze_types_resolves_aliases_and_receivers() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::{ForbidigoOptions, ForbidigoPattern};

    let pkg = support::typecheck_fixture(
        "forbidigotypes",
        "example.com/forbidigotypes",
        "analyzetypes.go",
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut bag = SettingsBag::new();
    bag.insert(
        "forbidigo",
        ForbidigoOptions {
            forbid: vec![
                ForbidigoPattern {
                    pattern: r"^user\.(Lookup|LookupId|Current|User\.GroupIds)$".into(),
                    pkg: "^os/user$".into(),
                    msg: "unsafe".into(),
                },
                ForbidigoPattern {
                    pattern: r"^fmt\.Println$".into(),
                    pkg: String::new(),
                    msg: "no Println".into(),
                },
            ],
            exclude_godoc_examples: true,
            analyze_types: true,
        },
    );
    let mut got: Vec<(i64, String)> = support::run_analyzer_diagnostics_with_settings(
        forbidigo(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    )
    .into_iter()
    .map(|d| {
        (
            fset.position(guff::position::Pos(d.pos as i64)).line,
            d.message,
        )
    })
    .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (16, r#"use of `osu.Lookup` forbidden because "unsafe""#.to_string()),
            (
                20,
                r#"use of `user2.LookupId` forbidden because "unsafe""#.to_string()
            ),
            (24, r#"use of `u.GroupIds` forbidden because "unsafe""#.to_string()),
            (28, r#"use of `osu.Current` forbidden because "unsafe""#.to_string()),
            (32, r#"use of `u.GroupIds` forbidden because "unsafe""#.to_string()),
            (
                36,
                r#"use of `fmt.Println` forbidden because "no Println""#.to_string()
            ),
        ],
        "{got:?}"
    );
}

/// A pattern's `pkg:` is tested against the resolved package path, and that
/// path is "" whenever nothing was resolved — always without
/// `analyze-types`, and for a builtin with it. So without type analysis only
/// a `pkg` regex that matches "" can fire (nerdctl's
/// `pkg: …/nerdctl/v2/pkg` rules are dormant upstream; guff reported them
/// 7 times), and with it `pkg: ^$` fires on `println` (guff skipped it).
/// One call per pattern in `pkgfilter.go`; measured against golangci-lint
/// 2.12.2 (forbidigo v2.3.1) with both settings.
#[test]
fn forbidigo_pkg_is_matched_against_the_resolved_path_or_empty() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::{ForbidigoOptions, ForbidigoPattern};

    let pkg = support::typecheck_fixture(
        "forbidigotypes",
        "example.com/forbidigopkg",
        "pkgfilter.go",
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let pat = |pattern: &str, pkg: &str| ForbidigoPattern {
        pattern: pattern.into(),
        pkg: pkg.into(),
        msg: String::new(),
    };
    let lines = |analyze_types: bool| {
        let mut bag = SettingsBag::new();
        bag.insert(
            "forbidigo",
            ForbidigoOptions {
                forbid: vec![
                    pat(r"^fmt\.Println$", "^fmt$"),
                    pat(r"^strings\.ToUpper$", ".*"),
                    pat(r"^println$", "^$"),
                    pat(r"^print$", ".+"),
                    pat(r"^user\.Current$", "^os/user$"),
                    pat(r"^user\.Lookup$", ""),
                ],
                exclude_godoc_examples: true,
                analyze_types,
            },
        );
        let mut got: Vec<i64> = support::run_analyzer_diagnostics_with_settings(
            forbidigo(),
            &pkg,
            &RunnerOptions {
                settings: Arc::new(bag),
                ..RunnerOptions::default()
            },
        )
        .into_iter()
        .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line)
        .collect();
        got.sort();
        got
    };
    // strings.ToUpper (`.*`), println (`^$`), user.Lookup (no pkg).
    assert_eq!(lines(false), vec![15, 16, 19]);
    // Everything but print (`.+` against a builtin's empty path).
    assert_eq!(lines(true), vec![14, 15, 16, 18, 19]);
}

#[test]
fn forbidigo_respects_custom_forbid_settings() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::{ForbidigoOptions, ForbidigoPattern};

    let pkg = support::typecheck_fixture("forbidigo", "example.com/forbidigo/custom", "bad.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "forbidigo",
        ForbidigoOptions {
            forbid: vec![ForbidigoPattern {
                pattern: r"^fmt\.Print.*$".into(),
                pkg: String::new(),
                msg: "Do not commit print statements.".into(),
            }],
            exclude_godoc_examples: true,
            analyze_types: false,
        },
    );
    let messages = support::run_analyzer_with_settings(
        forbidigo(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    // Exact text, not `contains`: upstream renders the configured message with
    // `%q` — `fmt.Sprintf(" because %q", a.customMsg)` in forbidigo's
    // `UsedIssue.Details` — so it is double-quoted, not backticked. guff used
    // backticks, which the 2026-08-17 field report caught as a cosmetic but
    // real output difference (issue F). A `contains` assertion cannot see it.
    assert!(
        messages.iter().any(|m| m
            == r#"use of `fmt.Println` forbidden because "Do not commit print statements.""#),
        "{messages:?}"
    );
    assert!(
        !messages.iter().any(|m| m.contains("`print`")),
        "builtin print should not match custom fmt-only pattern: {messages:?}"
    );
}

/// The other half of `UsedIssue.Details`: with no custom message upstream falls
/// back to ``" by pattern `%s`"`` — backticks there, and only there. Pinned so
/// the `%q` fix above cannot be over-applied to this branch.
#[test]
fn forbidigo_pattern_explanation_keeps_backticks() {
    let pkg = support::typecheck_fixture("forbidigo", "example.com/forbidigo", "bad.go");
    let messages = support::run_analyzer(forbidigo(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m == "use of `fmt.Println` forbidden by pattern `^(fmt\\.Print(|f|ln)|print|println)$`"),
        "{messages:?}"
    );
}

#[test]
fn bidichk_flags_dangerous_unicode_in_source() {
    let pkg = support::typecheck_fixture("bidichk", "example.com/bidichk", "bad.go");
    let messages = support::run_analyzer(bidichk(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("RIGHT-TO-LEFT-OVERRIDE")),
        "{messages:?}"
    );
    assert!(!messages.is_empty(), "{messages:?}");
}

#[test]
fn bidichk_allows_clean_source() {
    let pkg = support::typecheck_fixture("bidichk/ok", "example.com/bidichk/ok", "ok.go");
    assert!(support::run_analyzer(bidichk(), &pkg).is_empty());
}

#[test]
fn bidichk_respects_disallowed_runes_settings() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::BidichkOptions;

    let pkg = support::typecheck_fixture("bidichk/settings", "example.com/bidichk/settings", "bad.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "bidichk",
        BidichkOptions {
            disallowed_runes: vec!["LEFT-TO-RIGHT-OVERRIDE".into()],
        },
    );
    let messages = support::run_analyzer_with_settings(
        bidichk(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("LEFT-TO-RIGHT-OVERRIDE")),
        "{messages:?}"
    );
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("RIGHT-TO-LEFT-OVERRIDE")),
        "RLO should be skipped when only LRO is enabled: {messages:?}"
    );
}

#[test]
fn copyloopvar_allows_alias_copies() {
    let pkg = support::typecheck_fixture("copyloopvar", "example.com/copyloopvar/ok", "ok.go");
    assert!(support::run_analyzer(copyloopvar(), &pkg).is_empty());
}

#[test]
fn usetesting_flags_os_mkdirtemp_and_createtemp() {
    let pkg = support::typecheck_fixture("usetesting", "example.com/usetesting", "bad.go");
    let messages = support::run_analyzer(usetesting(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("os.MkdirTemp") && m.contains("t.TempDir")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("os.CreateTemp") && m.contains("t.TempDir")),
        "{messages:?}"
    );
}

#[test]
fn usetesting_allows_testing_helpers() {
    let pkg = support::typecheck_fixture("usetesting", "example.com/usetesting/ok", "ok.go");
    assert!(support::run_analyzer(usetesting(), &pkg).is_empty());
}

#[test]
fn usestdlibvars_flags_http_literals() {
    let pkg = support::typecheck_fixture("usestdlibvars", "example.com/usestdlibvars", "bad.go");
    let messages = support::run_analyzer(usestdlibvars(), &pkg);
    assert!(
        messages.iter().any(|m| m.contains("http.MethodGet")),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("http.StatusNotFound")),
        "{messages:?}"
    );
}

#[test]
fn usestdlibvars_allows_stdlib_constants() {
    let pkg = support::typecheck_fixture("usestdlibvars", "example.com/usestdlibvars/ok", "ok.go");
    assert!(support::run_analyzer(usestdlibvars(), &pkg).is_empty());
}

#[test]
fn copyloopvar_check_alias_flags_renames() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::CopyloopvarOptions;

    let pkg = support::typecheck_fixture("copyloopvar", "example.com/copyloopvar/ok", "ok.go");
    assert!(
        support::run_analyzer(copyloopvar(), &pkg).is_empty(),
        "default check-alias=false should allow alias copies"
    );

    let mut bag = SettingsBag::new();
    bag.insert("copyloopvar", CopyloopvarOptions { check_alias: true });
    let messages = support::run_analyzer_with_settings(
        copyloopvar(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("for") && m.contains("\"i\"")),
        "check-alias=true should flag alias copies: {messages:?}"
    );
}

#[test]
fn usetesting_respects_os_setenv_and_temp_dir() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::UsetestingOptions;

    let pkg = support::typecheck_fixture(
        "usetesting",
        "example.com/usetesting/settings",
        "settings_extra.go",
    );
    // golangci-lint's defaults, not ldez/usetesting's: `os-setenv` is on and
    // `os-temp-dir` is off.
    let defaults = support::run_analyzer(usetesting(), &pkg);
    assert!(
        defaults.iter().any(|m| m.contains("os.Setenv()")),
        "os-setenv defaults to on: {defaults:?}"
    );
    assert!(
        !defaults.iter().any(|m| m.contains("os.TempDir()")),
        "os-temp-dir defaults to off: {defaults:?}"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "usetesting",
        UsetestingOptions {
            os_setenv: true,
            os_temp_dir: true,
            ..UsetestingOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        usetesting(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("os.Setenv") && m.contains("t.Setenv")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("os.TempDir") && m.contains("t.TempDir")),
        "{messages:?}"
    );
}

#[test]
fn usetesting_respects_os_mkdir_temp_off() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::UsetestingOptions;

    let pkg = support::typecheck_fixture("usetesting", "example.com/usetesting", "bad.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "usetesting",
        UsetestingOptions {
            os_mkdir_temp: false,
            os_create_temp: false,
            ..UsetestingOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        usetesting(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "os-mkdir-temp/os-create-temp=false should suppress bad.go: {messages:?}"
    );
}

#[test]
fn usestdlibvars_respects_http_toggles_off() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::UsestdlibvarsOptions;

    let pkg = support::typecheck_fixture("usestdlibvars", "example.com/usestdlibvars", "bad.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "usestdlibvars",
        UsestdlibvarsOptions {
            http_method: false,
            http_status_code: false,
            ..UsestdlibvarsOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        usestdlibvars(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "http toggles off should suppress bad.go: {messages:?}"
    );
}

#[test]
fn usestdlibvars_optional_tables_default_off() {
    let pkg = support::typecheck_fixture(
        "usestdlibvars",
        "example.com/usestdlibvars/optional",
        "optional_bad.go",
    );
    let messages = support::run_analyzer(usestdlibvars(), &pkg);
    assert!(
        messages.is_empty(),
        "optional tables default off: {messages:?}"
    );
}

#[test]
fn usestdlibvars_optional_tables_when_enabled() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::UsestdlibvarsOptions;

    let pkg = support::typecheck_fixture(
        "usestdlibvars",
        "example.com/usestdlibvars/optional",
        "optional_bad.go",
    );
    let mut bag = SettingsBag::new();
    bag.insert(
        "usestdlibvars",
        UsestdlibvarsOptions {
            http_method: false,
            http_status_code: false,
            time_weekday: true,
            time_month: true,
            time_layout: true,
            crypto_hash: true,
            default_rpc_path: true,
            sql_isolation_level: true,
            tls_signature_scheme: true,
            constant_kind: true,
            time_date_month: true,
        },
    );
    let messages = support::run_analyzer_with_settings(
        usestdlibvars(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    for needle in [
        "\"Monday\" can be replaced by time.Monday.String()",
        "\"January\" can be replaced by time.January.String()",
        "\"2006-01-02\" can be replaced by time.DateOnly",
        "\"SHA-256\" can be replaced by crypto.SHA256.String()",
        "\"/_goRPC_\" can be replaced by rpc.DefaultRPCPath",
        "\"Read Committed\" can be replaced by sql.LevelReadCommitted.String()",
        "\"PSSWithSHA256\" can be replaced by tls.PSSWithSHA256.String()",
        "\"Bool\" can be replaced by constant.Bool.String()",
        "\"1\" can be replaced by time.January",
    ] {
        assert!(
            messages.iter().any(|m| m.contains(needle)),
            "missing {needle} in {messages:?}"
        );
    }
}

#[test]
fn usestdlibvars_optional_ok_clean() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::UsestdlibvarsOptions;

    let pkg = support::typecheck_fixture(
        "usestdlibvars",
        "example.com/usestdlibvars/optional_ok",
        "optional_ok.go",
    );
    let mut bag = SettingsBag::new();
    bag.insert(
        "usestdlibvars",
        UsestdlibvarsOptions {
            http_method: false,
            http_status_code: false,
            time_weekday: true,
            time_month: true,
            time_layout: true,
            crypto_hash: true,
            default_rpc_path: true,
            sql_isolation_level: true,
            tls_signature_scheme: true,
            constant_kind: true,
            time_date_month: true,
        },
    );
    let messages = support::run_analyzer_with_settings(
        usestdlibvars(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "stdlib constants should be clean: {messages:?}"
    );
}

#[test]
fn perfsprint_flags_fmt_shortcuts() {
    let pkg = support::typecheck_fixture("perfsprint", "example.com/perfsprint", "bad.go");
    let messages = support::run_analyzer(perfsprint(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("string-format") && m.contains("fmt.Sprintf")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("error-format") && m.contains("errors.New")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("bool-format") && m.contains("FormatBool")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("integer-format") && m.contains("Itoa")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("hex-format") && m.contains("EncodeToString")),
        "{messages:?}"
    );
}

#[test]
fn perfsprint_sprintf1_governs_the_one_argument_form() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::PerfsprintOptions;

    // Upstream carries the flag on the *arm* that recognizes a one-argument
    // `fmt.Sprintf` — `case calledObj == fmtSprintfObj && len(call.Args) == 1 &&
    // n.strFormat.sprintf1` — so with it off no arm matches and the call is
    // passed over. guff gated it at the report instead, and with an *or*
    // (`string_format || sprintf1`), so leaving `string-format` at its default
    // kept the finding alive however `sprintf1` was set. velero writes
    // `sprintf1: false` and got it anyway.
    let pkg = support::typecheck_fixture("perfsprint", "example.com/perfsprint/sprintf1", "bad.go");

    let one_arg = |messages: &[String]| -> usize {
        messages
            .iter()
            .filter(|m| m.contains("string-format") && m.contains("just using the string"))
            .count()
    };

    let on = support::run_analyzer(perfsprint(), &pkg);
    assert_eq!(one_arg(&on), 4, "{on:?}");

    let mut bag = SettingsBag::new();
    bag.insert(
        "perfsprint",
        PerfsprintOptions {
            sprintf1: false,
            ..PerfsprintOptions::default()
        },
    );
    let off = support::run_analyzer_with_settings(
        perfsprint(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    // The two-argument forms (`fmt.Sprintf("%s", s)` and friends) keep their
    // findings — a different arm — and only `fmt.Sprintf("hello")` falls
    // silent.
    assert_eq!(one_arg(&off), 3, "{off:?}");
}

/// `hex-format` is two upstream cases, not one, and the fix differs between
/// them.
///
/// catenacyber/perfsprint has `case isArray && …` — which refuses anything but
/// an identifier ("Doesn't support array literals") and appends `[:]` — and
/// `case isSlice && …`, which takes any expression and appends nothing. guff
/// had a single "is this a byte sequence" predicate whose bool was read as "is
/// it an array", so a `[]byte` inherited the array rules in both directions:
/// `fmt.Sprintf("%x", hasher.Sum(nil))` went unreported (a call is not an
/// identifier), and a `[]byte` that *was* an identifier was rewritten to
/// `hex.EncodeToString(b[:])`. A non-byte element fell through the same
/// predicate as an array, so `%x` on a `[]int` was reported.
///
/// The `[:]` half is invisible to every finding-set comparison — the golden
/// key carries the message, not the replacement — so the edits are asserted
/// here. Measured against golangci-lint 2.12.2.
#[test]
fn perfsprint_hex_format_separates_the_slice_case_from_the_array_case() {
    let pkg = support::typecheck_fixture("perfsprint", "example.com/perfsprint/hex", "hex.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, bool)> = support::run_analyzer_diagnostics(perfsprint(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("hex.EncodeToString"))
        .map(|d| {
            let line = fset.position(guff::position::Pos(d.pos as i64)).line;
            let slices = d.suggested_fixes[0]
                .text_edits
                .iter()
                .any(|e| e.new_text == "[:]");
            (line, slices)
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            // a call, a field and a composite literal are all fine for a slice…
            (37, false),
            (39, false),
            (41, false),
            (43, false),
            // …and only the array case appends `[:]`
            (45, true),
        ],
        "(line, fix appends `[:]`)"
    );
}

#[test]
fn perfsprint_allows_complex_fmt() {
    let pkg = support::typecheck_fixture("perfsprint", "example.com/perfsprint/ok", "ok.go");
    assert!(support::run_analyzer(perfsprint(), &pkg).is_empty());
}

#[test]
fn perfsprint_flags_concat_loop() {
    let pkg = support::typecheck_fixture(
        "perfsprint",
        "example.com/perfsprint/concat",
        "concat_loop_bad.go",
    );
    let messages = support::run_analyzer(perfsprint(), &pkg);
    let concat: Vec<_> = messages
        .iter()
        .filter(|m| m.contains("concat-loop"))
        .collect();
    // Counted, not "several": eight loops report, and `>= 8` is a bar that
    // three different defects could clear while getting the set wrong. The
    // eighth is the nested-loop pair, which is two loops and two findings —
    // upstream reaches the inner one because `runConcatLoop` visits every
    // `ForStmt` / `RangeStmt` in the file, not by walking out of the outer
    // body. Which lines they land on is gated by `compat/golden/cases/perfsprint`.
    assert_eq!(concat.len(), 9, "{messages:?}");
    assert!(
        concat
            .iter()
            .all(|m| *m == "concat-loop: string concatenation in a loop"),
        "{concat:?}"
    );
}

/// Every loop is found once wherever it stands, and an outer loop is reported
/// before the ones nested in it (upstream's `inspect.Preorder`). The order is
/// asserted here because the golden tier compares sorted keys.
#[test]
fn perfsprint_concat_loop_visits_every_loop_in_preorder() {
    let pkg = support::typecheck_fixture(
        "perfsprint",
        "example.com/perfsprint/concat_nested",
        "concat_loop_nested.go",
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let lines: Vec<i64> = support::run_analyzer_diagnostics(perfsprint(), &pkg)
        .iter()
        .filter(|d| d.message.starts_with("concat-loop"))
        .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line as i64)
        .collect();
    assert_eq!(lines, [9, 18, 20, 22, 35, 38, 50, 64, 83]);
}

#[test]
fn perfsprint_concat_loop_allows_local_and_other_ops() {
    let pkg = support::typecheck_fixture(
        "perfsprint",
        "example.com/perfsprint/concat_ok",
        "concat_loop_ok.go",
    );
    let messages = support::run_analyzer(perfsprint(), &pkg);
    // Every shape in the file is silent, and each is silent for its own
    // reason: a local declaration (four spellings), a non-string variable, a
    // right-hand side that is not the variable itself, the `otherOps` bail
    // that `loop-other-ops=false` turns into silence — and six kinds of block
    // upstream's breadth-first walk never enters (`switch` twice, a type
    // switch, a `select`, a bare block, and an `else if`, whose `Else` is an
    // `*ast.IfStmt` rather than the `*ast.BlockStmt` the walk asks for).
    assert!(
        !messages.iter().any(|m| m.contains("concat-loop")),
        "default loop-other-ops=false should skip otherOps cases; locals should be ignored: {messages:?}"
    );
}

#[test]
fn perfsprint_concat_loop_respects_settings() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::PerfsprintOptions;

    let bad = support::typecheck_fixture(
        "perfsprint",
        "example.com/perfsprint/concat_settings",
        "concat_loop_bad.go",
    );
    let ok = support::typecheck_fixture(
        "perfsprint",
        "example.com/perfsprint/concat_ok_settings",
        "concat_loop_ok.go",
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "perfsprint",
        PerfsprintOptions {
            concat_loop: false,
            ..PerfsprintOptions::default()
        },
    );
    let disabled = support::run_analyzer_with_settings(
        perfsprint(),
        &bad,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        !disabled.iter().any(|m| m.contains("concat-loop")),
        "concat-loop=false should suppress: {disabled:?}"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "perfsprint",
        PerfsprintOptions {
            loop_other_ops: true,
            ..PerfsprintOptions::default()
        },
    );
    let with_other = support::run_analyzer_with_settings(
        perfsprint(),
        &ok,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        with_other.iter().any(|m| m.contains("concat-loop")),
        "loop-other-ops=true should report otherOps concat loops: {with_other:?}"
    );
}

#[test]
fn goconst_flags_repeated_strings() {
    let pkg = support::typecheck_fixture("goconst", "example.com/goconst", "bad.go");
    let messages = support::run_analyzer(goconst(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("needconst") && m.contains("3 occurrences")),
        "{messages:?}"
    );
}

#[test]
fn goconst_flags_strings_in_call_composite_lit() {
    // Nested CompositeLit args must still count when ignore-calls is on
    // (golangci default). Regression from cobra OSS hunt.
    let pkg = support::typecheck_fixture(
        "goconst/call_composite",
        "example.com/goconst/call_composite",
        "bad.go",
    );
    let messages = support::run_analyzer(goconst(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("nested") && m.contains("3 occurrences")),
        "{messages:?}"
    );
}

/// goconst measures and groups by the string `strconv.Unquote` produces.
///
/// Two shapes fall out of that, and a hand-rolled unquote gets both wrong:
/// `"\xc5"` is one rune (under the default `min-len` of 3) rather than four
/// characters, and `"\x61bc"` is the same string as `"abc"` rather than a
/// second one.
///
/// Measured against golangci-lint 2.12.2 (goconst v1.10.0) on all three
/// shapes; `compat/golden/cases/goconst` gates the same file.
#[test]
fn goconst_measures_the_unquoted_value() {
    let pkg = support::typecheck_fixture(
        "goconst/escapes",
        "example.com/goconst/escapes",
        "bad.go",
    );
    let mut messages = support::run_analyzer(goconst(), &pkg);
    messages.sort();
    assert_eq!(
        messages,
        vec![
            "string `a\tb` has 3 occurrences, make it a constant".to_string(),
            "string `abc` has 6 occurrences, make it a constant".to_string(),
        ],
        "`\\xc5` is one rune and stays silent; `\\x61bc` and `abc` are one string"
    );
}

#[test]
fn goconst_ignores_direct_call_string_args_by_default() {
    let pkg = support::typecheck_fixture(
        "goconst/call_direct",
        "example.com/goconst/call_direct",
        "ok.go",
    );
    assert!(
        support::run_analyzer(goconst(), &pkg).is_empty(),
        "direct call args should be ignored with ignore-calls default"
    );
}

#[test]
fn goconst_ignores_package_var_initializers() {
    // Upstream does not count `var x = "s"` toward occurrences.
    let pkg = support::typecheck_fixture(
        "goconst/var_init",
        "example.com/goconst/var_init",
        "ok.go",
    );
    let messages = support::run_analyzer(goconst(), &pkg);
    assert!(
        messages.is_empty(),
        "var initializer must not inflate count: {messages:?}"
    );
}

#[test]
fn goconst_filters_numeric_looking_strings_by_default_range() {
    // golangci defaults NumberMin=NumberMax=3; ProcessResults drops any
    // ParseInt-able string outside that range even when ParseNumbers is off.
    let pkg = support::typecheck_fixture(
        "goconst/numeric_str",
        "example.com/goconst/numeric_str",
        "ok.go",
    );
    let messages = support::run_analyzer(goconst(), &pkg);
    assert!(
        messages.is_empty(),
        "numeric-looking strings outside min/max must be filtered: {messages:?}"
    );
}

#[test]
fn goconst_allows_below_threshold() {
    let pkg = support::typecheck_fixture("goconst", "example.com/goconst/ok", "ok.go");
    assert!(support::run_analyzer(goconst(), &pkg).is_empty());
}

#[test]
fn goconst_flags_repeated_numbers() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::GoconstOptions;

    let pkg =
        support::typecheck_fixture("goconst", "example.com/goconst/numbers", "numbers_bad.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "goconst",
        GoconstOptions {
            numbers: true,
            number_min: 0,
            number_max: 0,
            ..GoconstOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        goconst(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("`100`") && m.contains("3 occurrences")),
        "{messages:?}"
    );
}

#[test]
fn goconst_numbers_respect_range_and_threshold() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::GoconstOptions;

    let pkg =
        support::typecheck_fixture("goconst", "example.com/goconst/numbers_ok", "numbers_ok.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "goconst",
        GoconstOptions {
            numbers: true,
            number_min: 0,
            number_max: 0,
            ..GoconstOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        goconst(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "numbers_ok.go should stay clean: {messages:?}"
    );
}

#[test]
fn goconst_match_constant_reports_existing_const() {
    let pkg = support::typecheck_fixture(
        "goconst",
        "example.com/goconst/match",
        "match_constant_bad.go",
    );
    let messages = support::run_analyzer(goconst(), &pkg);
    assert!(
        messages.iter().any(|m| {
            m.contains("repeated value")
                && m.contains("3 occurrences")
                && m.contains("ExistingConst")
        }),
        "{messages:?}"
    );
}

#[test]
fn goconst_match_constant_allows_below_threshold() {
    let pkg = support::typecheck_fixture(
        "goconst",
        "example.com/goconst/match_ok",
        "match_constant_ok.go",
    );
    assert!(support::run_analyzer(goconst(), &pkg).is_empty());
}

#[test]
fn goconst_find_duplicates_reports_duplicate_consts() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::GoconstOptions;

    let pkg = support::typecheck_fixture(
        "goconst",
        "example.com/goconst/find_dup",
        "find_duplicates_bad.go",
    );
    let mut bag = SettingsBag::new();
    bag.insert(
        "goconst",
        GoconstOptions {
            find_duplicates: true,
            match_constant: false,
            ..GoconstOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        goconst(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.iter().any(|m| {
            m.contains("This constant is a duplicate of `DuplicateConst1`")
                && m.contains("find_duplicates_bad.go")
        }),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| { m.contains("This constant is a duplicate of `GroupedDuplicateConst1`") }),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| { m.contains("This constant is a duplicate of `ScopedDuplicateConst1`") }),
        "{messages:?}"
    );
}

#[test]
fn goconst_find_duplicates_default_off() {
    let pkg = support::typecheck_fixture(
        "goconst",
        "example.com/goconst/find_dup_default",
        "find_duplicates_bad.go",
    );
    let messages = support::run_analyzer(goconst(), &pkg);
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("This constant is a duplicate")),
        "find-duplicates defaults to false: {messages:?}"
    );
}

#[test]
fn goconst_find_duplicates_allows_unique_consts() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::GoconstOptions;

    let pkg = support::typecheck_fixture(
        "goconst",
        "example.com/goconst/find_dup_ok",
        "find_duplicates_ok.go",
    );
    let mut bag = SettingsBag::new();
    bag.insert(
        "goconst",
        GoconstOptions {
            find_duplicates: true,
            match_constant: false,
            ..GoconstOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        goconst(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "find_duplicates_ok.go should stay clean: {messages:?}"
    );
}

#[test]
fn dogsled_flags_too_many_blanks() {
    let pkg = support::typecheck_fixture("dogsled", "example.com/dogsled", "bad.go");
    let messages = support::run_analyzer(dogsled(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("declaration has 3 blank identifiers")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("declaration has 4 blank identifiers")),
        "{messages:?}"
    );
}

#[test]
fn dogsled_allows_two_or_fewer_blanks() {
    let pkg = support::typecheck_fixture("dogsled", "example.com/dogsled/ok", "ok.go");
    assert!(support::run_analyzer(dogsled(), &pkg).is_empty());
}

#[test]
fn asciicheck_flags_non_ascii_idents() {
    let pkg = support::typecheck_fixture("asciicheck", "example.com/asciicheck", "bad.go");
    let messages = support::run_analyzer(asciicheck(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("TéstFunc") && m.contains("non-ASCII")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("téstConst") && m.contains("non-ASCII")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("téstParam") && m.contains("non-ASCII")),
        "{messages:?}"
    );
}

#[test]
fn asciicheck_allows_ascii_idents() {
    let pkg = support::typecheck_fixture("asciicheck", "example.com/asciicheck/ok", "ok.go");
    assert!(support::run_analyzer(asciicheck(), &pkg).is_empty());
}

#[test]
fn goprintffuncname_flags_missing_f_suffix() {
    let pkg =
        support::typecheck_fixture("goprintffuncname", "example.com/goprintffuncname", "bad.go");
    let messages = support::run_analyzer(goprintffuncname(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("prinfLikeFunc") && m.contains("prinfLikeFuncf")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("prinfLikeFuncAny") && m.contains("should be named")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("prinfLikeFuncWithExtraArgs")),
        "{messages:?}"
    );
}

#[test]
fn goprintffuncname_allows_correct_names() {
    let pkg = support::typecheck_fixture(
        "goprintffuncname",
        "example.com/goprintffuncname/ok",
        "ok.go",
    );
    assert!(support::run_analyzer(goprintffuncname(), &pkg).is_empty());
}

#[test]
fn funlen_flags_too_many_statements() {
    let pkg = support::typecheck_fixture("funlen", "example.com/funlen", "bad.go");
    let messages = support::run_analyzer(funlen(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("TooManyStatements") && m.contains("too many statements")),
        "{messages:?}"
    );
}

#[test]
fn funlen_allows_short_functions() {
    let pkg = support::typecheck_fixture("funlen", "example.com/funlen/ok", "ok.go");
    assert!(support::run_analyzer(funlen(), &pkg).is_empty());
}

#[test]
fn gocyclo_flags_high_complexity() {
    let pkg = support::typecheck_fixture("gocyclo", "example.com/gocyclo", "bad.go");
    let messages = support::run_analyzer(gocyclo(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("HighComplexity") && m.contains("cyclomatic complexity")),
        "{messages:?}"
    );
}

#[test]
fn maintidx_flags_low_maintainability() {
    let pkg = support::typecheck_fixture("maintidx", "example.com/maintidx", "bad.go");
    let messages = support::run_analyzer(maintidx(), &pkg);
    assert!(
        messages.iter().any(|m| {
            m.contains("Function name: under20")
                && m.contains("Maintainability Index:")
                && m.contains("Cyclomatic Complexity:")
        }),
        "{messages:?}"
    );
    let mi_msg = messages
        .iter()
        .find(|m| m.contains("under20"))
        .expect("under20 diagnostic");
    let mi: i32 = mi_msg
        .rsplit("Maintainability Index: ")
        .next()
        .and_then(|s| s.trim().parse().ok())
        .expect("parse MI");
    assert!(mi < 20, "expected MI < 20, got {mi} from {mi_msg}");
}

#[test]
fn maintidx_allows_simple_functions() {
    let pkg = support::typecheck_fixture("maintidx", "example.com/maintidx/ok", "ok.go");
    assert!(support::run_analyzer(maintidx(), &pkg).is_empty());
}

#[test]
fn maintidx_respects_under_setting() {
    use guff_style::MaintidxOptions;

    let pkg = support::typecheck_fixture("maintidx", "example.com/maintidx/settings", "settings.go");
    assert!(
        support::run_analyzer(maintidx(), &pkg).is_empty(),
        "default under=20 should allow medium()"
    );

    let mut bag = SettingsBag::new();
    bag.insert("maintidx", MaintidxOptions { under: 100 });
    let messages = support::run_analyzer_with_settings(
        maintidx(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Function name: medium") && m.contains("Maintainability Index:")),
        "{messages:?}"
    );
}

#[test]
fn gocyclo_allows_low_complexity() {
    let pkg = support::typecheck_fixture("gocyclo", "example.com/gocyclo/ok", "ok.go");
    assert!(support::run_analyzer(gocyclo(), &pkg).is_empty());
}

#[test]
fn lll_flags_long_lines() {
    let pkg = support::typecheck_fixture("lll", "example.com/lll", "bad.go");
    let messages = support::run_analyzer(lll(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("characters long") && m.contains("120")),
        "{messages:?}"
    );
}

#[test]
fn lll_allows_short_lines() {
    let pkg = support::typecheck_fixture("lll", "example.com/lll/ok", "ok.go");
    assert!(support::run_analyzer(lll(), &pkg).is_empty());
}

#[test]
fn gocognit_flags_high_cognitive_complexity() {
    let pkg = support::typecheck_fixture("gocognit", "example.com/gocognit", "bad.go");
    let messages = support::run_analyzer(gocognit(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("HighCognitive") && m.contains("cognitive complexity")),
        "{messages:?}"
    );
}

#[test]
fn gocognit_allows_low_cognitive_complexity() {
    let pkg = support::typecheck_fixture("gocognit", "example.com/gocognit/ok", "ok.go");
    assert!(support::run_analyzer(gocognit(), &pkg).is_empty());
}

#[test]
fn nestif_flags_deep_nesting() {
    let pkg = support::typecheck_fixture("nestif", "example.com/nestif", "bad.go");
    let messages = support::run_analyzer(nestif(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("complex nested blocks") && m.contains("if a")),
        "{messages:?}"
    );
}

#[test]
fn nestif_allows_shallow_nesting() {
    let pkg = support::typecheck_fixture("nestif", "example.com/nestif/ok", "ok.go");
    assert!(support::run_analyzer(nestif(), &pkg).is_empty());
}

#[test]
fn cyclop_flags_high_complexity() {
    let pkg = support::typecheck_fixture("cyclop", "example.com/cyclop", "bad.go");
    let messages = support::run_analyzer(cyclop(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("HighComplexity") && m.contains("cyclomatic complexity")),
        "{messages:?}"
    );
}

#[test]
fn cyclop_allows_low_complexity() {
    let pkg = support::typecheck_fixture("cyclop", "example.com/cyclop/ok", "ok.go");
    assert!(support::run_analyzer(cyclop(), &pkg).is_empty());
}

#[test]
fn nakedret_flags_long_naked_returns() {
    let pkg = support::typecheck_fixture("nakedret", "example.com/nakedret", "bad.go");
    let messages = support::run_analyzer(nakedret(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("naked return") && m.contains("LongNamed")),
        "{messages:?}"
    );
}

#[test]
fn nakedret_allows_short_or_explicit() {
    let pkg = support::typecheck_fixture("nakedret", "example.com/nakedret/ok", "ok.go");
    assert!(support::run_analyzer(nakedret(), &pkg).is_empty());
}

#[test]
fn nosprintfhostport_flags_host_port_sprintf() {
    let pkg = support::typecheck_fixture(
        "nosprintfhostport",
        "example.com/nosprintfhostport",
        "bad.go",
    );
    let messages = support::run_analyzer(nosprintfhostport(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("net.JoinHostPort") && m.contains("fmt.Sprintf")),
        "{messages:?}"
    );
    assert!(
        messages.len() >= 2,
        "expected both host:port and auth URL hits, got {messages:?}"
    );
}

#[test]
fn nosprintfhostport_allows_safe_sprintf() {
    let pkg = support::typecheck_fixture(
        "nosprintfhostport",
        "example.com/nosprintfhostport/ok",
        "ok.go",
    );
    assert!(support::run_analyzer(nosprintfhostport(), &pkg).is_empty());
}

#[test]
fn predeclared_flags_shadowed_identifiers() {
    let pkg = support::typecheck_fixture("predeclared", "example.com/predeclared", "bad.go");
    let messages = support::run_analyzer(predeclared(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m == "len: shadows predeclared identifier"),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m == "error: shadows predeclared identifier"),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m == "true: shadows predeclared identifier"),
        "{messages:?}"
    );
}

#[test]
fn predeclared_allows_non_shadowing_names() {
    let pkg = support::typecheck_fixture("predeclared", "example.com/predeclared/ok", "ok.go");
    assert!(support::run_analyzer(predeclared(), &pkg).is_empty());
}

#[test]
fn whitespace_flags_leading_and_trailing() {
    let pkg = support::typecheck_fixture("whitespace", "example.com/whitespace", "bad.go");
    let messages = support::run_analyzer(whitespace(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("unnecessary leading newline")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("unnecessary trailing newline")),
        "{messages:?}"
    );
}

#[test]
fn whitespace_fixes_carry_no_message_like_upstream() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::WhitespaceOptions;

    // Upstream's three `SuggestedFix` literals (leading, trailing, and the
    // multi-line `multi-if` insert) leave `Message` empty.
    let pkg = support::typecheck_fixture("whitespace", "example.com/whitespace", "bad.go");
    let mut diags = support::run_analyzer_diagnostics(whitespace(), &pkg);
    let pkg = support::typecheck_fixture(
        "whitespace",
        "example.com/whitespace/multiif",
        "multi_if_bad.go",
    );
    let mut bag = SettingsBag::new();
    bag.insert(
        "whitespace",
        WhitespaceOptions {
            multi_if: true,
            ..WhitespaceOptions::default()
        },
    );
    diags.extend(support::run_analyzer_diagnostics_with_settings(
        whitespace(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    ));
    for want in [
        "unnecessary leading newline",
        "unnecessary trailing newline",
        "multi-line statement should be followed by a newline",
    ] {
        assert!(
            diags.iter().any(|d| d.message == want),
            "missing {want:?}: {:?}",
            diags.iter().map(|d| &d.message).collect::<Vec<_>>()
        );
    }
    for d in &diags {
        assert_eq!(d.suggested_fixes.len(), 1, "{}", d.message);
        assert_eq!(d.suggested_fixes[0].message, "", "{}", d.message);
        assert_eq!(d.suggested_fixes[0].text_edits.len(), 1, "{}", d.message);
    }
}

#[test]
fn whitespace_allows_tight_blocks() {
    let pkg = support::typecheck_fixture("whitespace", "example.com/whitespace/ok", "ok.go");
    assert!(support::run_analyzer(whitespace(), &pkg).is_empty());
}

#[test]
fn whitespace_allows_leading_comment_without_blank() {
    let pkg = support::typecheck_fixture(
        "whitespace",
        "example.com/whitespace/commentok",
        "comment_ok.go",
    );
    let messages = support::run_analyzer(whitespace(), &pkg);
    assert!(
        messages.is_empty(),
        "comment after {{ is not a leading blank: {messages:?}"
    );
}

#[test]
fn whitespace_multi_if_requires_leading_newline_when_enabled() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::WhitespaceOptions;

    let pkg = support::typecheck_fixture(
        "whitespace",
        "example.com/whitespace/multiif",
        "multi_if_bad.go",
    );
    assert!(
        support::run_analyzer(whitespace(), &pkg).is_empty(),
        "multi-if off should not flag multi_if_bad.go"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "whitespace",
        WhitespaceOptions {
            multi_if: true,
            ..WhitespaceOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        whitespace(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("multi-line statement should be followed by a newline")),
        "multi-if=true should flag multi_if_bad.go: {messages:?}"
    );

    let ok_pkg = support::typecheck_fixture(
        "whitespace",
        "example.com/whitespace/multiif/ok",
        "multi_if_ok.go",
    );
    let mut ok_bag = SettingsBag::new();
    ok_bag.insert(
        "whitespace",
        WhitespaceOptions {
            multi_if: true,
            ..WhitespaceOptions::default()
        },
    );
    let ok_messages = support::run_analyzer_with_settings(
        whitespace(),
        &ok_pkg,
        &RunnerOptions {
            settings: Arc::new(ok_bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        ok_messages.is_empty(),
        "multi-if=true should allow multi_if_ok.go: {ok_messages:?}"
    );
}

#[test]
fn whitespace_multi_func_requires_leading_newline_when_enabled() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::WhitespaceOptions;

    let pkg = support::typecheck_fixture(
        "whitespace",
        "example.com/whitespace/multifunc",
        "multi_func_bad.go",
    );
    assert!(
        support::run_analyzer(whitespace(), &pkg).is_empty(),
        "multi-func off should not flag multi_func_bad.go"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "whitespace",
        WhitespaceOptions {
            multi_func: true,
            ..WhitespaceOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        whitespace(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("multi-line statement should be followed by a newline")),
        "multi-func=true should flag multi_func_bad.go: {messages:?}"
    );

    let ok_pkg = support::typecheck_fixture(
        "whitespace",
        "example.com/whitespace/multifunc/ok",
        "multi_func_ok.go",
    );
    let mut ok_bag = SettingsBag::new();
    ok_bag.insert(
        "whitespace",
        WhitespaceOptions {
            multi_func: true,
            ..WhitespaceOptions::default()
        },
    );
    let ok_messages = support::run_analyzer_with_settings(
        whitespace(),
        &ok_pkg,
        &RunnerOptions {
            settings: Arc::new(ok_bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        ok_messages.is_empty(),
        "multi-func=true should allow multi_func_ok.go: {ok_messages:?}"
    );
}

#[test]
fn nlreturn_flags_missing_blank_before_return() {
    let pkg = support::typecheck_fixture("nlreturn", "example.com/nlreturn", "bad.go");
    let messages = support::run_analyzer(nlreturn(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("return with no blank line before")),
        "{messages:?}"
    );
}

#[test]
fn nlreturn_allows_alone_or_blanked_returns() {
    let pkg = support::typecheck_fixture("nlreturn", "example.com/nlreturn/ok", "ok.go");
    assert!(support::run_analyzer(nlreturn(), &pkg).is_empty());
}

#[test]
fn mnd_flags_magic_numbers() {
    let pkg = support::typecheck_fixture("mnd", "example.com/mnd", "bad.go");
    let messages = support::run_analyzer(mnd(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Magic number") && m.contains("<condition>")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Magic number") && m.contains("<argument>")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Magic number") && m.contains("<return>")),
        "{messages:?}"
    );
}

#[test]
fn mnd_allows_ignored_literals() {
    let pkg = support::typecheck_fixture("mnd", "example.com/mnd/ok", "ok.go");
    assert!(support::run_analyzer(mnd(), &pkg).is_empty());
}

#[test]
fn prealloc_flags_range_append() {
    let pkg = support::typecheck_fixture("prealloc", "example.com/prealloc", "bad.go");
    let messages = support::run_analyzer(prealloc(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Consider preallocating dest with capacity len(source)")),
        "{messages:?}"
    );
}

#[test]
fn prealloc_allows_make_capacity() {
    let pkg = support::typecheck_fixture("prealloc", "example.com/prealloc/ok", "ok.go");
    assert!(support::run_analyzer(prealloc(), &pkg).is_empty());
}

#[test]
fn tagalign_flags_misaligned_tags() {
    let pkg = support::typecheck_fixture("tagalign", "example.com/tagalign", "bad.go");
    let messages = support::run_analyzer(tagalign(), &pkg);
    assert!(
        messages.iter().any(|m| m.contains("tag is not aligned")),
        "{messages:?}"
    );
}

/// `errors.go` against golangci-lint 2.16.0's JSON, row for row: the
/// malformed tags carry `structtag.Parse`'s own error (pair / key / value) and
/// a fix that replaces the tag literal by itself, with the diagnostic's text
/// as its Message; well-formed values are printed back with `%q`. Neither the
/// fix nor its Message is in any compat key, so this is where they are pinned.
#[test]
fn tagalign_malformed_tags_match_upstream() {
    let pkg = support::typecheck_fixture("tagalign", "example.com/tagalign", "errors.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, String, Vec<(String, Vec<String>)>)> =
        support::run_analyzer_diagnostics(tagalign(), &pkg)
            .into_iter()
            .map(|d| {
                (
                    fset.position(guff::position::Pos(d.pos as i64)).line,
                    d.message,
                    d.suggested_fixes
                        .into_iter()
                        .map(|f| {
                            (
                                f.message,
                                f.text_edits.into_iter().map(|e| e.new_text).collect(),
                            )
                        })
                        .collect(),
                )
            })
            .collect();
    got.sort();
    // (line, message, new text); the fix's Message is the message.
    let want: &[(i64, &str, &str)] = &[
        (6, "bad syntax for struct tag value", r#"`json:"a`"#),
        (8, "bad syntax for struct tag pair", r#"`json:`"#),
        (10, "bad syntax for struct tag key", r#"`:"c"`"#),
        (12, "bad syntax for struct tag pair", r#"`json "d"`"#),
        (14, "bad syntax for struct tag value", r#"`json:d`"#),
        (16, "bad syntax for struct tag value", r#"`json:"a\q"`"#),
        (19, "bad syntax for struct tag key", "`json:\"h\"\txml:\"h\"`"),
        (22, r#"tag is not aligned , should be: json:"A" yaml:"i""#, r#"`json:"A" yaml:"i"`"#),
        (24, r#"tag is not aligned , should be: json:"é" yaml:"j""#, r#"`json:"é" yaml:"j"`"#),
        (28, r#"tag is not aligned , should be: json:"A\xff""#, r#"`json:"A\xff"`"#),
        (33, r#"tag is not aligned, should be: json:"a"   yaml:"a""#, r#"`json:"a"   yaml:"a"`"#),
        (34, "bad syntax for struct tag value", r#"`json:"bb`"#),
        (36, r#"tag is not aligned, should be: json:"A"   xml:"e""#, r#"`json:"A"   xml:"e"`"#),
        (41, "bad syntax for struct tag value", r#"`json:x`"#),
        (47, "bad syntax for struct tag key", r#"`json:"x" "`"#),
        (48, "bad syntax for struct tag key", r#"`yaml:"y" :`"#),
        (49, "bad syntax for struct tag pair", r#"`json`"#),
        (54, r#"tag is not aligned, should be: json:"a" yaml:"a""#, r#"`json:"a" yaml:"a"`"#),
        (55, r#"tag is not aligned, should be: json:"b""#, r#"`json:"b"`"#),
        (56, r#"tag is not aligned, should be: json:"A" xml:"c""#, r#"`json:"A" xml:"c"`"#),
        // `\xff` decoded twice: U+FFFD, three bytes wide in the alignment.
        (62, "tag is not aligned , should be: json:\"\u{fffd}\"", "`json:\"\u{fffd}\"`"),
        (
            64,
            "tag is not aligned , should be: json:\"\u{fffd}x\" yaml:\"b\"",
            "`json:\"\u{fffd}x\" yaml:\"b\"`",
        ),
        (
            68,
            "tag is not aligned, should be: json:\"\u{fffd}a\"   yaml:\"a\"",
            "`json:\"\u{fffd}a\"   yaml:\"a\"`",
        ),
        (70, r#"tag is not aligned, should be: json:"c"    yaml:"c""#, r#"`json:"c"    yaml:"c"`"#),
    ];
    let want: Vec<(i64, String, Vec<(String, Vec<String>)>)> = want
        .iter()
        .map(|(l, m, t)| (*l, m.to_string(), vec![(m.to_string(), vec![t.to_string()])]))
        .collect();
    assert_eq!(got, want);
}

#[test]
fn tagalign_allows_aligned_sorted_tags() {
    let pkg = support::typecheck_fixture("tagalign", "example.com/tagalign/ok", "ok.go");
    assert!(support::run_analyzer(tagalign(), &pkg).is_empty());
}

#[test]
fn wsl_flags_cuddle_violations() {
    let pkg = support::typecheck_fixture("wsl", "example.com/wsl", "bad.go");
    let messages = support::run_analyzer(wsl(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("if statements should only be cuddled with assignments")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("used in the if statement itself")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("only one cuddle assignment allowed before if")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("declarations should never be cuddled")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("assignments should only be cuddled with other assignments")),
        "{messages:?}"
    );
}

#[test]
fn wsl_allows_proper_spacing() {
    let pkg = support::typecheck_fixture("wsl", "example.com/wsl/ok", "ok.go");
    let messages = support::run_analyzer(wsl(), &pkg);
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn gocyclo_respects_min_complexity_setting() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::GocycloOptions;

    let pkg = support::typecheck_fixture("gocyclo", "example.com/gocyclo", "bad.go");
    assert!(
        !support::run_analyzer(gocyclo(), &pkg).is_empty(),
        "default min-complexity=30 should flag bad.go"
    );

    let mut bag = SettingsBag::new();
    bag.insert("gocyclo", GocycloOptions { min_complexity: 50 });
    let messages = support::run_analyzer_with_settings(
        gocyclo(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "min-complexity=50 should suppress bad.go: {messages:?}"
    );
}

fn gocyclo_names_at_min_0(file: &str) -> Vec<String> {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::GocycloOptions;

    let pkg = support::typecheck_fixture("gocyclo", "example.com/gocyclo/shapes", file);
    let mut bag = SettingsBag::new();
    bag.insert("gocyclo", GocycloOptions { min_complexity: 0 });
    let mut names: Vec<String> = support::run_analyzer_with_settings(
        gocyclo(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    )
    .iter()
    .map(|m| {
        let m = format!("{m:?}");
        let start = m.find("of func `").expect("func name") + "of func `".len();
        let end = start + m[start..].find('`').expect("closing backquote");
        m[start..end].to_string()
    })
    .collect();
    names.sort();
    names
}

/// `//gocyclo:ignore` (fzipp/gocyclo v0.6.0 `directives.go`): FuncDecl doc and
/// GenDecl doc only, exact `ignore` after `TrimSpace`. Every placement in the
/// fixture is also a golden case (`gocyclo-upstream-min-0`).
#[test]
fn gocyclo_ignore_directive() {
    assert_eq!(
        gocyclo_names_at_min_0("upstream-v0.6.0/ignores.go"),
        ["notIgnoredNotADirective", "notIgnoredUnknownDirective"]
    );
    assert_eq!(
        gocyclo_names_at_min_0("shapes/shapes.go"),
        [
            "(*G).notIgnoredGenericMethod",
            "(*T).notIgnoredMethod",
            "notIgnoredBlockComment",
            "notIgnoredDetachedComment",
            "notIgnoredDirectiveInBody",
            "notIgnoredExtraWords",
            "notIgnoredGroupedPlain",
            "notIgnoredGroupedSpec",
            "notIgnoredTrailingComment",
            "notIgnoredUpperCase",
            "pairA",
            "pairA",
        ]
    );
}

#[test]
fn dogsled_respects_max_blank_identifiers_setting() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::DogsledOptions;

    let pkg = support::typecheck_fixture("dogsled", "example.com/dogsled", "bad.go");
    assert!(
        !support::run_analyzer(dogsled(), &pkg).is_empty(),
        "default max-blank-identifiers=2 should flag bad.go"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "dogsled",
        DogsledOptions {
            max_blank_identifiers: 4,
        },
    );
    let messages = support::run_analyzer_with_settings(
        dogsled(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "max-blank-identifiers=4 should suppress bad.go: {messages:?}"
    );
}

#[test]
fn funlen_ignore_comments_subtracts_comment_lines() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::FunlenOptions;

    // The production typecheck parses without comments, so this only passes
    // if funlen re-parses the file to see them.
    let pkg = support::typecheck_fixture("funlen", "example.com/funlen/comments", "comments.go");

    let run = |opts: FunlenOptions| {
        let mut bag = SettingsBag::new();
        bag.insert("funlen", opts);
        support::run_analyzer_with_settings(
            funlen(),
            &pkg,
            &RunnerOptions {
                settings: Arc::new(bag),
                ..RunnerOptions::default()
            },
        )
    };

    // 36 body lines, 12 of them comments → 24 with ignore-comments.
    let counted = run(FunlenOptions {
        lines: 30,
        statements: 200,
        ignore_comments: false,
    });
    assert!(
        counted.iter().any(|m| m.contains("(36 > 30)")),
        "without ignore-comments all 36 lines count: {counted:?}"
    );

    let ignored = run(FunlenOptions {
        lines: 30,
        statements: 200,
        ignore_comments: true,
    });
    assert!(
        ignored.is_empty(),
        "ignore-comments should drop the 12 comment lines to 24: {ignored:?}"
    );

    let ignored_tight = run(FunlenOptions {
        lines: 20,
        statements: 200,
        ignore_comments: true,
    });
    assert!(
        ignored_tight.iter().any(|m| m.contains("(24 > 20)")),
        "expected the comment-subtracted count: {ignored_tight:?}"
    );
}

#[test]
fn funlen_ignore_comments_works_in_a_file_that_has_a_package_doc() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::FunlenOptions;

    // The re-parse used to be guarded on `file.comments.is_empty()`, on the
    // theory that a non-empty list means the file was parsed with comments. It
    // does not: the production typecheck keeps the package doc comment and
    // drops the rest, so every file with a doc comment — which is most of
    // them — took the fast path and subtracted nothing.
    //
    // Measured on k6 `internal/log/cloud/cloud.go`: `file_comments=1`, no
    // re-parse, `Listen` reported at 105 lines where upstream counts 105 - 28.
    // The same file without a doc comment passed, which is why the existing
    // fixture never caught it.
    let pkg = support::typecheck_fixture("funlen", "example.com/funlen/docfile", "docfile.go");

    let run = |opts: FunlenOptions| {
        let mut bag = SettingsBag::new();
        bag.insert("funlen", opts);
        support::run_analyzer_with_settings(
            funlen(),
            &pkg,
            &RunnerOptions {
                settings: Arc::new(bag),
                ..RunnerOptions::default()
            },
        )
    };

    // 36 body lines, 12 of them comments → 24.
    let counted = run(FunlenOptions {
        lines: 30,
        statements: 200,
        ignore_comments: false,
    });
    assert!(
        counted.iter().any(|m| m.contains("(36 > 30)")),
        "without ignore-comments all 36 lines count: {counted:?}"
    );

    let ignored = run(FunlenOptions {
        lines: 30,
        statements: 200,
        ignore_comments: true,
    });
    assert!(
        ignored.is_empty(),
        "the doc comment must not stop the re-parse: {ignored:?}"
    );

    let ignored_tight = run(FunlenOptions {
        lines: 20,
        statements: 200,
        ignore_comments: true,
    });
    assert!(
        ignored_tight.iter().any(|m| m.contains("(24 > 20)")),
        "expected the comment-subtracted count: {ignored_tight:?}"
    );
}

#[test]
fn funlen_respects_statements_setting() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::FunlenOptions;

    let pkg = support::typecheck_fixture("funlen", "example.com/funlen", "bad.go");
    assert!(
        !support::run_analyzer(funlen(), &pkg).is_empty(),
        "default statements=40 should flag bad.go"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "funlen",
        FunlenOptions {
            statements: 50,
            ..FunlenOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        funlen(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "statements=50 should suppress bad.go: {messages:?}"
    );
}

#[test]
fn cyclop_respects_max_complexity_setting() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::CyclopOptions;

    let pkg = support::typecheck_fixture("cyclop", "example.com/cyclop", "bad.go");
    assert!(
        !support::run_analyzer(cyclop(), &pkg).is_empty(),
        "default max-complexity=10 should flag bad.go"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "cyclop",
        CyclopOptions {
            max_complexity: 20,
            ..CyclopOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        cyclop(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "max-complexity=20 should suppress bad.go: {messages:?}"
    );
}

#[test]
fn lll_respects_line_length_setting() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::LllOptions;

    let pkg = support::typecheck_fixture("lll", "example.com/lll", "bad.go");
    assert!(
        !support::run_analyzer(lll(), &pkg).is_empty(),
        "default line-length=120 should flag bad.go"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "lll",
        LllOptions {
            line_length: 200,
            ..LllOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        lll(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "line-length=200 should suppress bad.go: {messages:?}"
    );
}

#[test]
fn nakedret_respects_max_func_lines_setting() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::NakedretOptions;

    let pkg = support::typecheck_fixture("nakedret", "example.com/nakedret", "bad.go");
    assert!(
        !support::run_analyzer(nakedret(), &pkg).is_empty(),
        "default max-func-lines=30 should flag bad.go"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "nakedret",
        NakedretOptions {
            max_func_lines: 50,
            ..NakedretOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        nakedret(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "max-func-lines=50 should suppress bad.go: {messages:?}"
    );
}

#[test]
fn nlreturn_respects_block_size_setting() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::NlreturnOptions;

    let pkg = support::typecheck_fixture("nlreturn", "example.com/nlreturn", "bad.go");
    assert!(
        !support::run_analyzer(nlreturn(), &pkg).is_empty(),
        "default block-size=1 should flag bad.go"
    );

    let mut bag = SettingsBag::new();
    bag.insert("nlreturn", NlreturnOptions { block_size: 10 });
    let messages = support::run_analyzer_with_settings(
        nlreturn(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "block-size=10 should suppress bad.go: {messages:?}"
    );
}

#[test]
fn cyclop_respects_package_average_setting() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::CyclopOptions;

    let pkg = support::typecheck_fixture("cyclop", "example.com/cyclop/pkgavg", "pkgavg_bad.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "cyclop",
        CyclopOptions {
            max_complexity: 20,
            package_average: 5.0,
            ..CyclopOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        cyclop(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("average complexity for the package")),
        "package-average=5 should flag pkgavg_bad.go: {messages:?}"
    );
}

#[test]
fn nakedret_skips_test_files_when_configured() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::NakedretOptions;

    let pkg = support::typecheck_with_deps(
        "example.com/nakedret/test",
        &support::testdata("nakedret/bad_test.go"),
        &[],
    );
    let mut bag = SettingsBag::new();
    bag.insert(
        "nakedret",
        NakedretOptions {
            skip_test_files: true,
            ..NakedretOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        nakedret(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "skip-test-files should ignore bad_test.go: {messages:?}"
    );
}

#[test]
fn perfsprint_respects_disabled_integer_format() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::PerfsprintOptions;

    let pkg = support::typecheck_fixture("perfsprint", "example.com/perfsprint", "bad.go");
    assert!(
        support::run_analyzer(perfsprint(), &pkg)
            .iter()
            .any(|m| m.contains("integer-format")),
        "default should flag integer-format"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "perfsprint",
        PerfsprintOptions {
            integer_format: false,
            bool_format: false,
            hex_format: false,
            ..PerfsprintOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        perfsprint(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        !messages.iter().any(|m| m.contains("integer-format")),
        "integer-format=false should suppress integer diagnostics: {messages:?}"
    );
}

#[test]
fn perfsprint_err_error_off_by_default() {
    let pkg = support::typecheck_fixture(
        "perfsprint",
        "example.com/perfsprint/err_error",
        "err_error.go",
    );
    let messages = support::run_analyzer(perfsprint(), &pkg);
    assert!(
        !messages.iter().any(|m| m.contains(".Error()")),
        "err-error defaults to false: {messages:?}"
    );
}

#[test]
fn perfsprint_err_error_when_enabled() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::PerfsprintOptions;

    let pkg = support::typecheck_fixture(
        "perfsprint",
        "example.com/perfsprint/err_error_on",
        "err_error.go",
    );
    let mut bag = SettingsBag::new();
    bag.insert(
        "perfsprint",
        PerfsprintOptions {
            err_error: true,
            ..PerfsprintOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        perfsprint(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("error-format") && m.contains("err.Error()")),
        "err-error=true should suggest err.Error(): {messages:?}"
    );
    assert_eq!(
        messages.iter().filter(|m| m.contains(".Error()")).count(),
        3,
        "expected Sprint/Sprintf %s/%v: {messages:?}"
    );
}

#[test]
fn perfsprint_int_conversion_when_disabled() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::PerfsprintOptions;

    let pkg = support::typecheck_fixture(
        "perfsprint",
        "example.com/perfsprint/int_conv",
        "int_conversion.go",
    );

    // Default (int-conversion=true): cast-requiring and non-cast types.
    let default_msgs = support::run_analyzer(perfsprint(), &pkg);
    assert!(
        default_msgs.iter().any(|m| m.contains("Itoa")),
        "{default_msgs:?}"
    );
    assert!(
        default_msgs.iter().any(|m| m.contains("FormatUint")),
        "{default_msgs:?}"
    );
    assert_eq!(
        default_msgs
            .iter()
            .filter(|m| m.contains("integer-format"))
            .count(),
        5,
        "int/int8/int64/uint/uint64: {default_msgs:?}"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "perfsprint",
        PerfsprintOptions {
            int_conversion: false,
            ..PerfsprintOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        perfsprint(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    // int and int64/uint64 need no cast — still flagged.
    assert!(
        messages.iter().any(|m| m.contains("strconv.Itoa")),
        "plain int should still flag: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("FormatInt")),
        "int64 should still flag: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("FormatUint") && !m.contains("uint64(")),
        "uint64 should still flag without cast: {messages:?}"
    );
    // int8 / uint require casts — suppressed.
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.contains("integer-format"))
            .count(),
        3,
        "int-conversion=false should keep only int/int64/uint64: {messages:?}"
    );
}

#[test]
fn goconst_respects_min_occurrences_setting() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::GoconstOptions;

    let pkg = support::typecheck_fixture("goconst", "example.com/goconst", "bad.go");
    assert!(!support::run_analyzer(goconst(), &pkg).is_empty());

    let mut bag = SettingsBag::new();
    bag.insert(
        "goconst",
        GoconstOptions {
            min_occurrences: 10,
            ..GoconstOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        goconst(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "min-occurrences=10 should suppress bad.go: {messages:?}"
    );
}

#[test]
fn predeclared_respects_ignore_setting() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::PredeclaredOptions;

    let pkg = support::typecheck_fixture("predeclared", "example.com/predeclared", "bad.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "predeclared",
        PredeclaredOptions {
            ignore: vec!["len".into(), "error".into(), "true".into()],
            ..PredeclaredOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        predeclared(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "ignore list should suppress bad.go: {messages:?}"
    );
}

#[test]
fn mnd_respects_disabled_argument_check() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::MndOptions;

    let pkg = support::typecheck_fixture("mnd", "example.com/mnd", "bad.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "mnd",
        MndOptions {
            checks: vec!["case".into(), "condition".into()],
            ..MndOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        mnd(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        !messages.iter().any(|m| m.contains("<argument>")),
        "disabled argument check should suppress call args: {messages:?}"
    );
}

#[test]
fn prealloc_for_loops_computes_trip_counts() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::PreallocOptions;

    let pkg =
        support::typecheck_fixture("prealloc", "example.com/prealloc/forloops", "forloops.go");
    // `for-loops` is off by default, so nothing here is reported.
    assert!(
        support::run_analyzer(prealloc(), &pkg).is_empty(),
        "three-clause loops must be silent with for-loops off"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "prealloc",
        PreallocOptions {
            for_loops: true,
            ..PreallocOptions::default()
        },
    );
    let mut messages = support::run_analyzer_with_settings(
        prealloc(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    messages.sort();
    // Verbatim golangci-lint 2.12 output for this file with `for-loops: true`.
    let mut want = vec![
        "Consider preallocating out with capacity n",
        "Consider preallocating out with capacity n + 1",
        "Consider preallocating out with capacity n",
        "Consider preallocating out with capacity n/2 + 1",
        "Consider preallocating out with capacity n/k + 1",
        "Consider preallocating out with capacity min(a, b, c)",
        "Consider preallocating out with capacity max(n, m)",
        "Consider preallocating out with capacity n",
        "Consider preallocating out with capacity 3 * n",
        "Consider preallocating out",
    ];
    want.sort();
    assert_eq!(messages, want);
}

#[test]
fn prealloc_respects_range_loops_off() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::PreallocOptions;

    let pkg = support::typecheck_fixture("prealloc", "example.com/prealloc", "bad.go");
    assert!(!support::run_analyzer(prealloc(), &pkg).is_empty());

    let mut bag = SettingsBag::new();
    bag.insert(
        "prealloc",
        PreallocOptions {
            range_loops: false,
            ..PreallocOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        prealloc(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "range-loops=false should suppress bad.go: {messages:?}"
    );
}

#[test]
fn tagalign_respects_align_off() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::TagalignOptions;

    let pkg = support::typecheck_fixture("tagalign", "example.com/tagalign", "bad.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "tagalign",
        TagalignOptions {
            align: false,
            sort: false,
            ..TagalignOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        tagalign(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "align=false sort=false should suppress bad.go: {messages:?}"
    );
}

#[test]
fn wsl_respects_allow_assign_and_anything() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::WslOptions;

    let pkg = support::typecheck_fixture("wsl", "example.com/wsl", "bad.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "wsl",
        WslOptions {
            allow_assign_and_anything: true,
            ..WslOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        wsl(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("assignments should only be cuddled")),
        "allow-assign-and-anything should suppress assign cuddling: {messages:?}"
    );
}

#[test]
fn unconvert_flags_identity_conversions() {
    let pkg = support::typecheck_fixture("unconvert", "example.com/unconvert", "bad.go");
    let messages = support::run_analyzer(unconvert(), &pkg);
    assert!(
        messages
            .iter()
            .filter(|m| m.contains("unnecessary conversion"))
            .count()
            >= 2,
        "expected identity conversions on int and ID: {messages:?}"
    );
}

#[test]
fn unconvert_allows_real_conversions() {
    let pkg = support::typecheck_fixture("unconvert", "example.com/unconvert/ok", "ok.go");
    assert!(support::run_analyzer(unconvert(), &pkg).is_empty());
}

#[test]
fn unconvert_skips_float_by_default() {
    let pkg = support::typecheck_fixture("unconvert", "example.com/unconvert/fast", "fast_math.go");
    assert!(
        support::run_analyzer(unconvert(), &pkg).is_empty(),
        "float/complex identity conversions must stay when fast-math is off"
    );
}

#[test]
fn unconvert_fast_math_flags_float() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::UnconvertOptions;

    let pkg = support::typecheck_fixture("unconvert", "example.com/unconvert/fast", "fast_math.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "unconvert",
        UnconvertOptions {
            fast_math: true,
            ..UnconvertOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        unconvert(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .filter(|m| m.contains("unnecessary conversion"))
            .count()
            >= 2,
        "fast-math should flag float/complex identity conversions: {messages:?}"
    );
}

#[test]
fn exhaustruct_flags_missing_fields() {
    let pkg = support::typecheck_fixture("exhaustruct", "example.com/exhaustruct", "bad.go");
    let messages = support::run_analyzer(exhaustruct(), &pkg);
    assert!(
        messages.iter().any(|m| m.contains("missing field Y")),
        "expected missing Y: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("missing fields") && m.contains("X") && m.contains("Y")),
        "expected missing X, Y on empty lit: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("<anonymous>") && m.contains("missing field B")),
        "expected anonymous missing B: {messages:?}"
    );
}

/// go-exhaustruct v5 reads optionality from comment directives and reports the
/// v4 tag instead of honouring it. The golden cases `exhaustruct-v5-*` carry
/// upstream's own testdata; this is the in-process smoke test of the reparse
/// that finds the directives at all.
#[test]
fn exhaustruct_v5_reads_comment_directives() {
    let pkg = support::typecheck_fixture("exhaustruct/v5", "example.com/v5", "directives.go");
    let mut messages = support::run_analyzer(exhaustruct_v5(), &pkg);
    messages.sort();
    assert_eq!(
        messages,
        vec![
            "struct tag \"exhaustruct\" is not supported anymore, use comment directives".to_string(),
            "v5.T is missing field A".to_string(),
            "v5.Tagged is missing field A".to_string(),
        ],
    );
}

#[test]
fn exhaustruct_allows_complete_and_optional() {
    let pkg = support::typecheck_fixture("exhaustruct", "example.com/exhaustruct/ok", "ok.go");
    let messages = support::run_analyzer(exhaustruct(), &pkg);
    assert!(
        messages.is_empty(),
        "expected no diagnostics (optional Z + error return): {messages:?}"
    );
}

#[test]
fn exhaustruct_include_filters_types() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::ExhaustructOptions;

    let pkg = support::typecheck_fixture(
        "exhaustruct",
        "example.com/exhaustruct/include",
        "include.go",
    );
    let mut bag = SettingsBag::new();
    bag.insert(
        "exhaustruct",
        ExhaustructOptions {
            include: vec![r".*\.Included$".into()],
            ..ExhaustructOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        exhaustruct(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Included") && m.contains("missing")),
        "include should flag Included: {messages:?}"
    );
    assert!(
        !messages.iter().any(|m| m.contains("Other")),
        "Other must be skipped by include filter: {messages:?}"
    );
}

#[test]
fn exhaustruct_allow_empty_declarations() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::ExhaustructOptions;

    let pkg = support::typecheck_fixture(
        "exhaustruct",
        "example.com/exhaustruct/emptydecl",
        "empty_decl.go",
    );
    assert!(
        !support::run_analyzer(exhaustruct(), &pkg).is_empty(),
        "empty decls must be flagged by default"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "exhaustruct",
        ExhaustructOptions {
            allow_empty_declarations: true,
            ..ExhaustructOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        exhaustruct(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "allow-empty-declarations should silence var/:= empties: {messages:?}"
    );
}

#[test]
fn exhaustive_flags_missing_cases() {
    let pkg = support::typecheck_fixture("exhaustive", "example.com/exhaustive", "bad.go");
    let messages = support::run_analyzer(exhaustive(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("missing cases") && m.contains("C")),
        "expected missing C: {messages:?}"
    );
}

/// exhaustive v0.15.0 (golangci-lint 2.15.0) dropped v0.13.0's
/// declaration-side directives: an `//exhaustive:ignore` on a type or const
/// declaration no longer removes anything, and an unparsable declaration doc
/// is no longer reported. Every member is back, and the messages name the
/// constants bare. Measured against golangci-lint 2.15.0 on the same file.
#[test]
fn exhaustive_declaration_directives_are_gone() {
    let pkg = support::typecheck_fixture("exhaustive", "example.com/declignore", "declignore.go");
    let mut messages = support::run_analyzer(exhaustive(), &pkg);
    messages.sort();
    let mut want = vec![
        "missing cases in expression switch: LocalA, LocalB, LocalC",
        "missing cases in expression switch: KindA, KindB, BadConstA, BadConstB, IgnoredConst, \
         SpecIgnored, KindC",
        "missing cases in expression switch: BaseA",
        "missing cases in expression switch: IgnoredA",
        "missing cases in expression switch: BadTypeA, BadTypeB",
        "missing cases in expression switch: BadSpecA",
        "missing cases in expression switch: GoodSpecIgnoredA",
        "missing cases in expression switch: ConflictA",
        "missing cases in expression switch: SkippedSpecA",
        "missing cases in expression switch: EnforcedA",
    ];
    want.sort();
    assert_eq!(messages, want);
}

#[test]
fn exhaustive_allows_complete_switch() {
    let pkg = support::typecheck_fixture("exhaustive", "example.com/exhaustive/ok", "ok.go");
    let messages = support::run_analyzer(exhaustive(), &pkg);
    assert!(
        messages.is_empty(),
        "expected no diagnostics for complete switches: {messages:?}"
    );
}

#[test]
fn exhaustive_default_signifies_exhaustive() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::ExhaustiveOptions;

    let pkg =
        support::typecheck_fixture("exhaustive", "example.com/exhaustive/def", "default_ok.go");
    // Default off: missing Green/Blue.
    let messages = support::run_analyzer(exhaustive(), &pkg);
    assert!(
        messages.iter().any(|m| m.contains("missing cases")),
        "default alone should not satisfy exhaustiveness: {messages:?}"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "exhaustive",
        ExhaustiveOptions {
            default_signifies_exhaustive: true,
            ..ExhaustiveOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        exhaustive(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "default-signifies-exhaustive should silence: {messages:?}"
    );
}

#[test]
fn exhaustive_checks_map_literals_when_enabled() {
    use guff_style::ExhaustiveOptions;

    let pkg = support::typecheck_fixture("exhaustive", "example.com/exhaustive/map", "map.go");

    // Map checks are opt-in, matching upstream and golangci-lint defaults.
    let defaults = support::run_analyzer(exhaustive(), &pkg);
    assert!(
        defaults.is_empty(),
        "default settings should not check maps: {defaults:?}"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "exhaustive",
        ExhaustiveOptions {
            check_switch: false,
            check_map: true,
            ..ExhaustiveOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        exhaustive(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    // Since exhaustive v0.15.0 an empty literal is checked too.
    assert_eq!(
        messages,
        vec![
            "missing keys in map literal: South, West".to_string(),
            "missing keys in map literal: North, East, South, West".to_string(),
        ]
    );
}

/// `(line, message)` for every exhaustive finding in the directives fixture,
/// under one settings bag. Positions, not counts: most of these shapes say the
/// same sentence, so a count would hold for the wrong lines.
fn exhaustive_directive_findings(options: guff_style::ExhaustiveOptions) -> Vec<(i64, String)> {
    let pkg = support::typecheck_fixture(
        "exhaustive",
        "example.com/exhaustive/directives",
        "directives.go",
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut bag = SettingsBag::new();
    bag.insert("exhaustive", options);
    let mut out: Vec<(i64, String)> = support::run_analyzer_diagnostics_with_settings(
        exhaustive(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    )
    .into_iter()
    .map(|d| {
        (
            fset.position(guff::position::Pos(d.pos as i64)).line,
            d.message,
        )
    })
    .collect();
    out.sort();
    out
}

fn exhaustive_both() -> guff_style::ExhaustiveOptions {
    guff_style::ExhaustiveOptions {
        check_switch: true,
        check_map: true,
        ..guff_style::ExhaustiveOptions::default()
    }
}

const EXH_MISSING_TWO: &str = "missing cases in expression switch: Green, Blue";
const EXH_MISSING_DEFAULT: &str = "missing default case";
const EXH_MISSING_KEY: &str = "missing keys in map literal: Green, Blue";
const EXH_BAD_NAME: &str = "error parsing comment directives: invalid name \"ignoreme\"";

/// The directives as they behave with neither `explicit-exhaustive` nor
/// `default-case-required` — the shape golangci-lint runs by default.
///
/// Measured against golangci-lint 2.15.0 (exhaustive v0.15.0) on the same
/// sources, under the same three configs as the three tests below.
#[test]
fn exhaustive_honours_ignore_directives() {
    let got = exhaustive_directive_findings(exhaustive_both());
    let want: Vec<(i64, String)> = vec![
        // `//exhaustive:enforce-default-case-required` (the deprecated name of
        // `defrequire=1`) demands the default case even though the setting is
        // off; since v0.15.0 the missing members are reported as well.
        // `//exhaustive:ignoreme` (90) is an error, and the switch is then not
        // checked at all. A trailing comment on the `switch` line (100) is
        // associated with no node.
        //
        // Map literals: `ignore-default-case-required` (126) and
        // `enforce-default-case-required` (131) are neither ignore nor
        // enforce, and since v0.15.0 a literal whose type is elided (167-169,
        // 192-194, inside 184) is checked too.
        (20, EXH_MISSING_TWO.to_string()),
        (40, EXH_MISSING_TWO.to_string()),
        (52, EXH_MISSING_TWO.to_string()),
        (52, EXH_MISSING_DEFAULT.to_string()),
        (90, EXH_BAD_NAME.to_string()),
        (100, EXH_MISSING_TWO.to_string()),
        (108, EXH_MISSING_KEY.to_string()),
        (118, EXH_MISSING_KEY.to_string()),
        (126, EXH_MISSING_KEY.to_string()),
        (131, EXH_MISSING_KEY.to_string()),
        (136, EXH_MISSING_KEY.to_string()),
        (143, EXH_MISSING_KEY.to_string()),
        (152, EXH_MISSING_KEY.to_string()),
        (167, EXH_MISSING_KEY.to_string()),
        (168, EXH_MISSING_KEY.to_string()),
        (169, EXH_MISSING_KEY.to_string()),
        (174, EXH_MISSING_KEY.to_string()),
        (175, EXH_MISSING_KEY.to_string()),
        (176, EXH_MISSING_KEY.to_string()),
        (185, EXH_MISSING_KEY.to_string()),
        (192, EXH_MISSING_KEY.to_string()),
        (193, EXH_MISSING_KEY.to_string()),
        (194, EXH_MISSING_KEY.to_string()),
    ];
    assert_eq!(got, want);
}

/// `explicit-exhaustive` (golangci also ORs in the deprecated
/// `explicit-exhaustive-switch` / `-map`): nothing is checked but what
/// carries `//exhaustive:enforce`, and the ignore directives stop being
/// consulted at all.
#[test]
fn exhaustive_explicit_checks_only_enforced_nodes() {
    let got = exhaustive_directive_findings(guff_style::ExhaustiveOptions {
        explicit_exhaustive: true,
        ..exhaustive_both()
    });
    let want: Vec<(i64, String)> = vec![
        (40, EXH_MISSING_TWO.to_string()),
        // The parse error is reported whatever explicit mode says.
        (90, EXH_BAD_NAME.to_string()),
        (118, EXH_MISSING_KEY.to_string()),
        // Line 136's enforce is on a `return`, line 143's on the `FuncDecl`;
        // `compositeLitComments` reads neither. Line 152's sits on a `var`
        // two nodes above the literal, which it does.
        (152, EXH_MISSING_KEY.to_string()),
    ];
    assert_eq!(got, want);
}

/// `default-case-required` plus the two directives that turn it off and on per
/// switch.
#[test]
fn exhaustive_default_case_directives_override_the_setting() {
    let got = exhaustive_directive_findings(guff_style::ExhaustiveOptions {
        default_case_required: true,
        ..exhaustive_both()
    });
    let want: Vec<(i64, String)> = vec![
        // Line 63 lists every member and has no default, and is silent only
        // because of `//exhaustive:ignore-default-case-required`; line 76 is
        // the same switch without it.
        (20, EXH_MISSING_TWO.to_string()),
        (20, EXH_MISSING_DEFAULT.to_string()),
        (40, EXH_MISSING_TWO.to_string()),
        (40, EXH_MISSING_DEFAULT.to_string()),
        (52, EXH_MISSING_TWO.to_string()),
        (52, EXH_MISSING_DEFAULT.to_string()),
        (76, EXH_MISSING_DEFAULT.to_string()),
        (90, EXH_BAD_NAME.to_string()),
        (100, EXH_MISSING_TWO.to_string()),
        (100, EXH_MISSING_DEFAULT.to_string()),
        (108, EXH_MISSING_KEY.to_string()),
        (118, EXH_MISSING_KEY.to_string()),
        (126, EXH_MISSING_KEY.to_string()),
        (131, EXH_MISSING_KEY.to_string()),
        (136, EXH_MISSING_KEY.to_string()),
        (143, EXH_MISSING_KEY.to_string()),
        (152, EXH_MISSING_KEY.to_string()),
        (167, EXH_MISSING_KEY.to_string()),
        (168, EXH_MISSING_KEY.to_string()),
        (169, EXH_MISSING_KEY.to_string()),
        (174, EXH_MISSING_KEY.to_string()),
        (175, EXH_MISSING_KEY.to_string()),
        (176, EXH_MISSING_KEY.to_string()),
        (185, EXH_MISSING_KEY.to_string()),
        (192, EXH_MISSING_KEY.to_string()),
        (193, EXH_MISSING_KEY.to_string()),
        (194, EXH_MISSING_KEY.to_string()),
    ];
    assert_eq!(got, want);
}

#[test]
fn musttag_flags_missing_json_tags() {
    let pkg = support::typecheck_fixture("musttag", "example.com/musttag", "bad.go");
    let messages = support::run_analyzer(musttag(), &pkg);
    assert!(
        messages
            .iter()
            .filter(|m| m.contains("annotated with the `json` tag"))
            .count()
            >= 2,
        "expected Marshal + Unmarshal diagnostics: {messages:?}"
    );
}

#[test]
fn musttag_allows_tagged_structs() {
    let pkg = support::typecheck_fixture("musttag", "example.com/musttag/ok", "ok.go");
    let messages = support::run_analyzer(musttag(), &pkg);
    assert!(
        messages.is_empty(),
        "expected no diagnostics for tagged structs: {messages:?}"
    );
}

#[test]
fn musttag_custom_functions_from_settings() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::{MusttagFunc, MusttagOptions};

    let pkg = support::typecheck_fixture("musttag", "example.com/musttag", "custom.go");
    assert!(
        support::run_analyzer(musttag(), &pkg).is_empty(),
        "custom DecodeYAML is not a builtin"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "musttag",
        MusttagOptions {
            functions: vec![MusttagFunc {
                name: "example.com/musttag.DecodeYAML".into(),
                tag: "yaml".into(),
                arg_pos: 1,
            }],
        },
    );
    let messages = support::run_analyzer_with_settings(
        musttag(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.iter().any(|m| m.contains("`yaml` tag")),
        "custom function should require yaml tags: {messages:?}"
    );
}

#[test]
fn loggercheck_flags_odd_kv_pairs() {
    let pkg = support::typecheck_fixture("loggercheck", "example.com/loggercheck", "bad.go");
    let messages = support::run_analyzer(loggercheck(), &pkg);
    let odd = messages
        .iter()
        .filter(|m| m.contains("odd number of arguments"))
        .count();
    assert!(
        odd >= 5,
        "expected multiple odd-kv diagnostics, got {odd}: {messages:?}"
    );
}

#[test]
fn loggercheck_allows_even_kv_pairs() {
    let pkg = support::typecheck_fixture("loggercheck", "example.com/loggercheck/ok", "ok.go");
    let messages = support::run_analyzer(loggercheck(), &pkg);
    assert!(
        messages.is_empty(),
        "expected no diagnostics for even kv pairs: {messages:?}"
    );
}

#[test]
fn loggercheck_custom_rules_from_settings() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::LoggercheckOptions;

    let pkg = support::typecheck_fixture("loggercheck", "example.com/loggercheck", "custom.go");
    assert!(
        support::run_analyzer(loggercheck(), &pkg).is_empty(),
        "MyLog is not a builtin logger"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "loggercheck",
        LoggercheckOptions {
            rules: vec!["example.com/loggercheck.MyLog".into()],
            ..LoggercheckOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        loggercheck(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .filter(|m| m.contains("odd number of arguments"))
            .count()
            >= 2,
        "custom rule should flag odd kv: {messages:?}"
    );
}

#[test]
fn loggercheck_disable_slog_skips_diagnostics() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::LoggercheckOptions;

    let pkg = support::typecheck_fixture("loggercheck", "example.com/loggercheck", "bad.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "loggercheck",
        LoggercheckOptions {
            slog: false,
            ..LoggercheckOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        loggercheck(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.is_empty(),
        "slog=false should skip slog calls: {messages:?}"
    );
}

#[test]
fn loggercheck_require_string_key_and_noprintflike() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::LoggercheckOptions;

    let pkg = support::typecheck_fixture("loggercheck", "example.com/loggercheck", "settings.go");
    assert!(
        support::run_analyzer(loggercheck(), &pkg).is_empty(),
        "defaults should not flag requirestringkey/noprintflike"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "loggercheck",
        LoggercheckOptions {
            require_string_key: true,
            no_printf_like: true,
            ..LoggercheckOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        loggercheck(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("inlined constant strings")),
        "require-string-key: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("format specifier")),
        "no-printf-like: {messages:?}"
    );
}

#[test]
fn sloglint_flags_mixed_args_by_default() {
    let pkg = support::typecheck_fixture("sloglint", "example.com/sloglint", "bad.go");
    let messages = support::run_analyzer(sloglint(), &pkg);
    let mixed = messages
        .iter()
        .filter(|m| m.contains("should not be mixed"))
        .count();
    assert!(
        mixed >= 3,
        "expected mixed-args diagnostics, got {mixed}: {messages:?}"
    );
}

#[test]
fn sloglint_allows_pure_kv_or_attrs() {
    let pkg = support::typecheck_fixture("sloglint", "example.com/sloglint/ok", "ok.go");
    let messages = support::run_analyzer(sloglint(), &pkg);
    assert!(
        messages.is_empty(),
        "expected no diagnostics for clean slog usage: {messages:?}"
    );
}

#[test]
fn sloglint_settings_static_msg_forbidden_keys_and_attr_only() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::SloglintOptions;

    let pkg = support::typecheck_fixture("sloglint", "example.com/sloglint", "settings.go");
    assert!(
        support::run_analyzer(sloglint(), &pkg).is_empty(),
        "defaults should only enforce no-mixed-args"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "sloglint",
        SloglintOptions {
            no_mixed_args: false,
            attr_only: true,
            static_msg: true,
            msg_style: Some("lowercased".into()),
            no_global: Some("default".into()),
            forbidden_keys: vec!["time".into(), "level".into()],
            no_raw_keys: true,
            allowed_keys: vec!["user_id".into()],
            ..SloglintOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        sloglint(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("default logger should not be used")),
        "no-global: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("string literal or a constant")),
        "static-msg: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("message should be lowercased")),
        "msg-style: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("forbidden") && m.contains("time")),
        "forbidden-keys: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("key-value pairs should not be used")),
        "attr-only: {messages:?}"
    );
}

#[test]
fn testifylint_flags_common_anti_patterns() {
    let pkg = support::typecheck_fixture("testifylint", "example.com/testifylint", "bad.go");
    let messages = support::run_analyzer(testifylint(), &pkg);
    assert!(
        messages.iter().any(|m| m.contains("bool-compare")),
        "bool-compare: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("compares")),
        "compares: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("empty")),
        "empty: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("error-nil")),
        "error-nil: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("nil-compare")),
        "nil-compare: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("len")),
        "len: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("float-compare")),
        "float-compare: {messages:?}"
    );
    // `zero` must stay *off*: golangci-lint 2.12 vendors testifylint v1.6.4,
    // which does not ship that checker, so `IMPLEMENTED` deliberately omits it
    // (see the comment there). `bad.go:50` has `assert.True(t, ts.IsZero())`,
    // which `check_zero` would flag, so this asserts the gate rather than the
    // absence of a test case — enabling `zero` by default would show up here
    // instead of as `guff_only` findings against golangci-lint.
    assert!(
        !messages.iter().any(|m| m.starts_with("zero:")),
        "zero must stay disabled to match golangci-lint: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("negative-positive")),
        "negative-positive: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("useless-assert")),
        "useless-assert: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("contains")),
        "contains: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("equal-values")),
        "equal-values: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("regexp")),
        "regexp: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("error-is-as")),
        "error-is-as: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("encoded-compare")),
        "encoded-compare: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("expected-actual")),
        "expected-actual: {messages:?}"
    );
    // time-compare / zero are omitted under defaults to match golangci 2.12
    // (vendors testifylint v1.6.4 which does not ship them).
    assert!(
        !messages.iter().any(|m| m.starts_with("time-compare:")),
        "time-compare should stay disabled by default: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("formatter")),
        "formatter: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("suite-extra-assert-call")),
        "suite-extra-assert-call: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("suite-dont-use-pkg")),
        "suite-dont-use-pkg: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("suite-subtest-run")),
        "suite-subtest-run: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("suite-method-signature")),
        "suite-method-signature: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("suite-broken-parallel")),
        "suite-broken-parallel: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("require-error")),
        "require-error: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("go-require") && m.contains("require must only")),
        "go-require goroutine: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("go-require") && m.contains("FailNow")),
        "go-require FailNow: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("go-require") && m.contains("helperWithRequire")),
        "go-require nested helper: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("go-require") && m.contains("http handlers")),
        "go-require http handler: {messages:?}"
    );
    assert!(
        messages.iter().all(|m| !m.contains("suite-thelper")),
        "suite-thelper should be off by default: {messages:?}"
    );
    // `implements` answers are memoized per package, keyed by type: the
    // `notT.Parallel()` next to the third `s.T().Parallel()` stays silent, and
    // `SuiteGood.SetupTest` does not inherit `SuiteBad`'s conflict.
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.starts_with("suite-broken-parallel"))
            .count(),
        3,
        "suite-broken-parallel: {messages:?}"
    );
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.contains("method conflicts with suite.SetupTestSuite"))
            .count(),
        1,
        "suite-method-signature: {messages:?}"
    );
}

#[test]
fn testifylint_allows_idiomatic_assertions() {
    let pkg = support::typecheck_fixture("testifylint", "example.com/testifylint/ok", "ok.go");
    let messages = support::run_analyzer(testifylint(), &pkg);
    assert!(
        messages.is_empty(),
        "expected no diagnostics for idiomatic testify usage: {messages:?}"
    );
}

#[test]
fn testifylint_flags_blank_imports() {
    let pkg =
        support::typecheck_fixture("testifylint", "example.com/testifylint/blank", "blank.go");
    let messages = support::run_analyzer(testifylint(), &pkg);
    assert!(
        messages
            .iter()
            .filter(|m| m.contains("blank-import"))
            .count()
            >= 2,
        "blank-import: {messages:?}"
    );
}

/// `mock-expect` is off unless a config names it.
///
/// testifylint v1.6.4 — what golangci-lint 2.12.2 vendors — has no such
/// checker: its registry stops at `useless-assert`. jaeger v2.20.0, which
/// golangci-lint reports as entirely clean, came back with 354 of them.
#[test]
fn testifylint_mock_expect_is_off_by_default() {
    let pkg = support::typecheck_fixture(
        "testifylint",
        "example.com/testifylint/mockexpect",
        "mock_expect.go",
    );
    let messages = support::run_analyzer(testifylint(), &pkg);
    assert!(
        !messages.iter().any(|m| m.contains("mock-expect")),
        "the pinned testifylint has no mock-expect checker: {messages:?}"
    );
}

#[test]
fn testifylint_flags_mock_expect() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::TestifylintOptions;

    let pkg = support::typecheck_fixture(
        "testifylint",
        "example.com/testifylint/mockexpect",
        "mock_expect.go",
    );
    // Ahead of the pin: reachable only when named. See `AHEAD_OF_PIN`.
    let mut bag = SettingsBag::new();
    bag.insert(
        "testifylint",
        TestifylintOptions {
            disable_all: true,
            enable: vec!["mock-expect".into()],
            ..TestifylintOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        testifylint(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    let mock_msgs: Vec<_> = messages
        .iter()
        .filter(|m| m.contains("mock-expect"))
        .collect();
    assert!(
        mock_msgs
            .iter()
            .any(|m| m.contains("u.EXPECT().CreateUser")),
        "CreateUser: {mock_msgs:?}"
    );
    assert!(
        mock_msgs.iter().any(|m| m.contains("u.EXPECT().Void")),
        "Void: {mock_msgs:?}"
    );
    assert!(
        mock_msgs
            .iter()
            .any(|m| m.contains("u.EXPECT().CountUsers")),
        "CountUsers: {mock_msgs:?}"
    );
    assert!(
        mock_msgs.iter().any(|m| m.contains("u.EXPECT().Variadic")),
        "Variadic: {mock_msgs:?}"
    );
    assert!(
        mock_msgs
            .iter()
            .any(|m| m.contains("holder.user.EXPECT().Void")),
        "holder.user: {mock_msgs:?}"
    );
    assert!(
        mock_msgs
            .iter()
            .any(|m| m.contains("mockFrom(u).EXPECT().Void")),
        "mockFrom: {mock_msgs:?}"
    );
    // Ignored cases must not report.
    assert!(
        mock_msgs.iter().all(|m| !m.contains("DoesNotExist")),
        "ignored DoesNotExist: {mock_msgs:?}"
    );
    assert!(
        mock_msgs.len() >= 10,
        "expected many mock-expect hits, got {}: {mock_msgs:?}",
        mock_msgs.len()
    );
}

#[test]
fn testifylint_disable_all_then_enable_subset() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::TestifylintOptions;

    let pkg = support::typecheck_fixture("testifylint", "example.com/testifylint", "settings.go");
    let all = support::run_analyzer(testifylint(), &pkg);
    assert!(
        all.iter().any(|m| m.contains("bool-compare")),
        "defaults should flag bool-compare: {all:?}"
    );
    assert!(
        all.iter().any(|m| m.contains("empty")),
        "defaults should flag empty: {all:?}"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "testifylint",
        TestifylintOptions {
            disable_all: true,
            enable: vec!["bool-compare".into()],
            ..TestifylintOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        testifylint(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.iter().any(|m| m.contains("bool-compare")),
        "enabled bool-compare: {messages:?}"
    );
    assert!(
        messages.iter().all(|m| !m.contains("empty:")),
        "empty should be disabled: {messages:?}"
    );
}

#[test]
fn testifylint_suite_thelper_when_enabled() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::TestifylintOptions;

    let pkg = support::typecheck_fixture("testifylint", "example.com/testifylint", "bad.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "testifylint",
        TestifylintOptions {
            disable_all: true,
            enable: vec!["suite-thelper".into()],
            ..TestifylintOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        testifylint(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("suite-thelper") && m.contains("s.T().Helper()")),
        "suite-thelper: {messages:?}"
    );
}

#[test]
fn testifylint_require_error_fn_pattern() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::TestifylintOptions;

    let pkg = support::typecheck_fixture("testifylint", "example.com/testifylint", "bad.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "testifylint",
        TestifylintOptions {
            disable_all: true,
            enable: vec!["require-error".into()],
            require_error_fn_pattern: Some("^NoError$".into()),
            ..TestifylintOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        testifylint(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.iter().any(|m| m.contains("require-error")),
        "fn-pattern NoError should still flag: {messages:?}"
    );

    let mut bag_all = SettingsBag::new();
    bag_all.insert(
        "testifylint",
        TestifylintOptions {
            disable_all: true,
            enable: vec!["require-error".into()],
            require_error_fn_pattern: Some("^DoesNotMatch$".into()),
            ..TestifylintOptions::default()
        },
    );
    let none = support::run_analyzer_with_settings(
        testifylint(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag_all),
            ..RunnerOptions::default()
        },
    );
    assert!(
        none.iter().all(|m| !m.contains("require-error")),
        "non-matching fn-pattern should suppress: {none:?}"
    );
}

/// require-error skips exactly the calls inside an assertion's arguments
/// (upstream prunes that subtree); a call after it — even one deeper in the
/// tree — still counts, and go-require still sees a pruned assertion.
/// `compat/golden/cases/testifylint-mock` pins the positions against
/// golangci-lint; this pins the counts with each checker on its own, since
/// the two share one walk with the other `CallExpr` checkers.
#[test]
fn testifylint_require_error_prunes_assertion_arguments() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::TestifylintOptions;

    let pkg = support::typecheck_fixture(
        "testifylint",
        "example.com/testifylint",
        "require_error_prune.go",
    );
    let count = |enable: &[&str], needle: &str| {
        let mut bag = SettingsBag::new();
        bag.insert(
            "testifylint",
            TestifylintOptions {
                disable_all: true,
                enable: enable.iter().map(|s| (*s).to_string()).collect(),
                ..TestifylintOptions::default()
            },
        );
        let messages = support::run_analyzer_with_settings(
            testifylint(),
            &pkg,
            &RunnerOptions {
                settings: Arc::new(bag),
                ..RunnerOptions::default()
            },
        );
        (messages.iter().filter(|m| m.contains(needle)).count(), messages)
    };

    let (n, messages) = count(&["require-error"], "require-error");
    assert_eq!(n, 3, "{messages:?}");
    let (n, messages) = count(&["go-require"], "go-require");
    assert_eq!(n, 1, "{messages:?}");
    let (n, messages) = count(&["require-error", "go-require"], "require");
    assert_eq!(n, 4, "{messages:?}");
}

#[test]
fn testifylint_go_require_ignore_http_handlers() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::TestifylintOptions;

    let pkg = support::typecheck_fixture("testifylint", "example.com/testifylint", "bad.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "testifylint",
        TestifylintOptions {
            disable_all: true,
            enable: vec!["go-require".into()],
            go_require_ignore_http_handlers: true,
            ..TestifylintOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        testifylint(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("go-require") && m.contains("require must only")),
        "goroutine require still flagged: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .all(|m| !(m.contains("go-require") && m.contains("http handlers"))),
        "http handlers should be ignored: {messages:?}"
    );
}

#[test]
fn exptostd_flags_exp_maps() {
    let pkg = support::typecheck_fixture("exptostd", "example.com/exptostd", "bad_maps.go");
    let messages = support::run_analyzer(exptostd(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("golang.org/x/exp/maps.Clone()") && m.contains("maps.Clone()")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("golang.org/x/exp/maps.Clear()") && m.contains("clear()")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m
                .contains("Import statement 'golang.org/x/exp/maps' may be replaced by 'maps'")),
        "{messages:?}"
    );
}

/// Upstream rebuilds the `clear` / `slices.AppendSeq` call as a fresh node and
/// prints it with `token.NewFileSet()` (exptostd.go:342-404), replacing the
/// *whole* call: any argument expression is printed, comments inside the call
/// are dropped, and a multi-line argument list collapses. Measured against
/// golangci-lint 2.16.0's json (`SuggestedFixes[].TextEdits`); no gate compares
/// NewText, so this test does.
#[test]
fn exptostd_fixes_reprint_the_whole_call() {
    let mut pkg = support::typecheck_fixture("exptostd", "example.com/exptostd", "fix_shapes.go");
    // `maps.Keys` / `maps.Values` need go1.23 (the golden case's go.mod).
    std::sync::Arc::make_mut(&mut pkg).module = Some(guff_packages::Module {
        go_version: "1.23.0".into(),
        ..Default::default()
    });
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let line_of = |p: u32| fset.position(guff::position::Pos(p as i64)).line;
    let mut got = Vec::new();
    for d in support::run_analyzer_diagnostics(exptostd(), &pkg) {
        if d.message.starts_with("Import statement") {
            continue;
        }
        assert_eq!(d.suggested_fixes.len(), 1, "{}", d.message);
        let edits = &d.suggested_fixes[0].text_edits;
        assert_eq!(edits.len(), 1);
        // The edit spans the whole call, which is where the finding starts.
        assert_eq!(edits[0].pos, d.pos, "{}", d.message);
        got.push((line_of(edits[0].pos), edits[0].new_text.clone()));
    }
    got.sort();
    let want: Vec<(i64, String)> = [
        (21, "clear(m)"),
        (22, "clear(h.m)"),
        (23, "clear(get())"),
        (24, "clear(ms[0])"),
        (25, "clear((m))"),
        (26, "clear(m)"),
        (27, "clear(m)"),
        (30, "clear(map[string]string{\"a\": \"b\"})"),
        (33, "clear(m)"),
        (38, "slices.AppendSeq(make([]FIXME, 0, len(m)), maps.Keys(m))"),
        (39, "slices.AppendSeq(make([]FIXME, 0, len(h.m)), maps.Keys(h.m))"),
        (40, "slices.AppendSeq(make([]FIXME, 0, len(get())), maps.Keys(get()))"),
        (41, "slices.AppendSeq(make([]FIXME, 0, len((m))), maps.Values((m)))"),
        (42, "slices.AppendSeq(make([]FIXME, 0, len(m)), maps.Values(m))"),
        (43, "slices.AppendSeq(make([]FIXME, 0, len(m)), maps.Values(m))"),
    ]
    .into_iter()
    .map(|(l, t)| (l, t.to_string()))
    .collect();
    assert_eq!(got, want);
}

#[test]
fn exptostd_flags_exp_slices_import_only_when_fully_replaceable() {
    let pkg = support::typecheck_fixture("exptostd", "example.com/exptostd", "bad_slices.go");
    let messages = support::run_analyzer(exptostd(), &pkg);
    assert!(
        messages.iter().any(|m| m
            .contains("Import statement 'golang.org/x/exp/slices' may be replaced by 'slices'")),
        "{messages:?}"
    );
    // Upstream reports only the import when every slices call is 1:1 replaceable.
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("golang.org/x/exp/slices.Equal()")),
        "per-call slices diagnostics should be omitted: {messages:?}"
    );
}

#[test]
fn exptostd_flags_exp_constraints() {
    let pkg = support::typecheck_fixture("exptostd", "example.com/exptostd", "bad_constraints.go");
    let messages = support::run_analyzer(exptostd(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m
                .contains("golang.org/x/exp/constraints.Ordered can be replaced by cmp.Ordered")),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m
            .contains("Import statement 'golang.org/x/exp/constraints' may be replaced by 'cmp'")),
        "{messages:?}"
    );
}

#[test]
fn exptostd_allows_non_exp_maps() {
    let pkg = support::typecheck_fixture("exptostd", "example.com/exptostd/ok", "ok.go");
    assert!(support::run_analyzer(exptostd(), &pkg).is_empty());
}

#[test]
fn modernize_flags_common_patterns() {
    let pkg = support::typecheck_fixture("modernize", "example.com/modernize", "bad.go");
    let messages = support::run_analyzer(modernize(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("interface{} can be replaced by any")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("for loop can be modernized using range")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("if/else statement can be modernized using min")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("fmt.Appendf") || m.contains("Appendf")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("sort.Slice can be modernized using slices.Sort")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("copying variable is unneeded")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("HasPrefix + TrimPrefix can be simplified to CutPrefix")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Loop can be simplified using slices.Contains")),
        "{messages:?}"
    );
}

/// minmax's **pattern 2**: `v := x` immediately above `if v > y { v = y }`,
/// with no else. Upstream words it "if statement", where pattern 1 says
/// "if/else statement", so the two are told apart by that word alone.
#[test]
fn modernize_minmax_matches_the_assignment_above_the_if() {
    let pkg = support::typecheck_fixture("modernize", "example.com/modernize/minmax", "minmax.go");
    let messages = support::run_analyzer(modernize(), &pkg);
    let mut got: Vec<&String> = messages.iter().collect();
    got.sort();
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.starts_with("if statement can be modernized using"))
            .count(),
        6,
        "{got:?}"
    );
    // The if/else control still fires, and the three silent shapes stay silent:
    // a different variable above, operands unrelated to it, and floats.
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.starts_with("if/else statement can be modernized using"))
            .count(),
        1,
        "{got:?}"
    );
    // Seven in total: six pattern-2 findings and the one if/else control.
    assert_eq!(messages.len(), 7, "{got:?}");
}

/// minmax's *other* arm: a package-level `func min`/`func max` the built-in
/// already does.
///
/// Eight shapes across two packages, three findings. The silent five are a
/// *method* named `min` (the lookup is in the package scope), a three-parameter
/// `min3`, a body whose direction spells `max` under the name `min`, and — in
/// the second package, because only one `min` can be declared in one — a
/// float-parameter `min`, which `maybeNaN` refuses.
#[test]
fn modernize_minmax_flags_a_user_defined_min_or_max() {
    let user = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/minmaxuser",
        "minmaxuser.go",
    );
    let mut got: Vec<String> = support::run_analyzer(modernize(), &user)
        .into_iter()
        .filter(|m| m.starts_with("user-defined"))
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            "user-defined max function is equivalent to built-in max and can be removed"
                .to_string(),
            "user-defined min function is equivalent to built-in min and can be removed"
                .to_string(),
        ],
    );

    let float = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/minmaxfloat",
        "minmaxfloat.go",
    );
    let got: Vec<String> = support::run_analyzer(modernize(), &float)
        .into_iter()
        .filter(|m| m.starts_with("user-defined"))
        .collect();
    assert_eq!(
        got,
        vec![
            "user-defined max function is equivalent to built-in max and can be removed"
                .to_string()
        ],
        "the float-parameter min must stay silent",
    );
}

/// The rewrite writes `min(a, b)`, so `min` has to still mean the builtin.
///
/// `!is[*types.Builtin](lookup(pass.TypesInfo, curIfStmt, sym))` is the guard
/// upstream puts in front of both arms, and guff had neither. beats'
/// `x-pack/filebeat/input/awss3` declares its own package-level `min`, so every
/// `min` rewrite in that package is silent upstream and `max` still fires —
/// guff reported `s3_objects_test.go:517` on its own.
///
/// Six shapes, three findings: the declaration itself (the other arm of the
/// rule), and the two `max` rewrites that nothing shadows. Silent are the two
/// `min` rewrites under the package-level declaration and one `max` rewrite
/// under a *local* `max`, which is why the lookup starts at the innermost
/// scope rather than at the package.
#[test]
fn modernize_minmax_declines_a_shadowed_builtin() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/minmaxshadow",
        "minmaxshadow.go",
    );
    let mut got: Vec<String> = support::run_analyzer(modernize(), &pkg)
        .into_iter()
        .filter(|m| m.contains("min") || m.contains("max"))
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            "if statement can be modernized using max".to_string(),
            "if/else statement can be modernized using max".to_string(),
            "user-defined min function is equivalent to built-in min and can be removed"
                .to_string(),
        ],
        "{got:?}"
    );
}

/// A file's own `//go:build go1.N` decides every modernize gate.
///
/// Upstream runs all of them through `analyzerutil.FileUsesGoVersion`, which
/// reads `pass.TypesInfo.FileVersions[file]` and compares that alone — the
/// suite has no other version helper. guff asked `code::stdlib_version`, which
/// is `max(module, file)`: the right answer for how new the *standard library*
/// may be (a `//go:build go1.18` line lowers the language version without
/// taking the newer stdlib away), and the wrong one here. It made every gate
/// ignore a build tag *below* the module version, and guff offered to rewrite
/// flipt's `//go:build go1.18` fuzz test with a range over int — a construct
/// that file cannot compile.
#[test]
fn modernize_gates_on_the_files_own_go_version() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/rangeintgo118",
        "rangeint_go118.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    assert!(
        messages.is_empty(),
        "range-over-int is a go1.22 feature and this file is go1.18: {messages:?}"
    );
}

#[test]
fn modernize_rangeint_skips_mutated_limits() {
    let pkg =
        support::typecheck_fixture("modernize", "example.com/modernize/rangeint", "rangeint.go");
    let messages = support::run_analyzer(modernize(), &pkg);
    let hits: Vec<_> = messages
        .iter()
        .filter(|m| m.contains("for loop can be modernized using range"))
        .collect();
    // param/const/local/len, plus the two `for i = 0` loops whose index is not
    // read after the loop. `nopeIndexReadAfterLoop` returns its index, so a
    // range loop — which would leave it holding limit-1 — is not offered.
    // Then three whose *body* never reads the index: two `:=` (the fix drops
    // the declaration) and one `=` (it does not). Whether the index survives is
    // a property of the fix, not of the finding — all nine report identically.
    // Plus `nestedShadowedIndex`, whose inner loop shadows the index with an
    // `i` of its own — both loops report, because `isScalarLvalue` resolves by
    // object and the inner `i++` is a different variable.
    assert_eq!(
        hits.len(),
        11,
        "expected 11 rangeint hits, got {} {messages:?}",
        hits.len()
    );
    for bad in ["k", "incLimit", "addrLimit", "chks", "outer"] {
        assert!(
            !messages
                .iter()
                .any(|m| m.contains(&format!("range over {bad}"))),
            "mutated/addr-taken limit {bad:?} must be skipped: {messages:?}"
        );
    }
    // Upstream (x/tools modernize) always says "range over int".
    assert!(
        messages
            .iter()
            .filter(|m| m.contains("range over int"))
            .count()
            >= 4,
        "expected ≥4 range-over-int diagnostics: {messages:?}"
    );
}

/// The four functions upstream looks up are `strings.Split`, `strings.Fields`,
/// `bytes.Split` and `bytes.Fields` — `bytes` grew `SplitSeq`/`FieldsSeq` in
/// the same release. guff had only the `strings` half.
#[test]
fn modernize_flags_stringsseq() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/stringsseq",
        "stringsseq.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    let mut seq: Vec<&str> = messages
        .iter()
        .filter(|m| m.contains("SplitSeq") || m.contains("FieldsSeq"))
        .map(|m| m.as_str())
        .collect();
    seq.sort_unstable();
    // Counted: two `Split`s, two `Fields`, and a `SplitN` that is not one of
    // the four.
    assert_eq!(
        seq,
        vec![
            "Ranging over FieldsSeq is more efficient",
            "Ranging over FieldsSeq is more efficient",
            "Ranging over SplitSeq is more efficient",
            "Ranging over SplitSeq is more efficient",
        ],
        "{messages:?}"
    );
}

#[test]
fn modernize_fmtappendf_wants_exactly_a_byte_slice_and_a_format_that_cannot_be_empty() {
    // Two guards, both measured against golangci-lint on the shapes below.
    //
    // The conversion must be `[]byte` by `types.Identical`, not by underlying
    // type: guff rewrote `json.RawMessage(fmt.Sprintf(…))` (k6
    // `cloudapi/logs_test.go`), and a named byte slice keeps its own methods.
    //
    // And `[]byte(fmt.Sprintf(""))` is an empty but non-nil slice where
    // `fmt.Appendf(nil, "")` is nil, so `Sprint`/`Sprintf` are skipped when the
    // format may render empty — the whole string is operations and every verb
    // is one of `s v x X`. `%d` is reported and `%s` is not.
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/fmtappendf",
        "fmtappendf.go",
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<i64> = support::run_analyzer_diagnostics(modernize(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("fmt.Append"))
        .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line)
        .collect();
    got.sort_unstable();
    assert_eq!(
        got,
        vec![
            15, // []byte(…)
            18, // an alias of []byte
            27, // %d
            32, // %q
            33, // a%s — literal text outside the operations
            36, // %.5d
            38, // "plain" — no operations at all
            39, // %%%s — `%%` is an operation whose verb is not s/v/x/X
            41, // %v%d
            45, // fmt.Sprint of a non-constant
            48, // fmt.Sprintln is never skipped
            // Operands that are calls. `expr_text` renders a call only when it
            // has exactly one argument, and a rendering that fails used to take
            // the *diagnostic* with it.
            55, // r.UserAgent() — no arguments
            59, // r.Header("a", "b") — two
        ],
        "{got:?}"
    );
}

/// The three modernize checks that read a statement's **neighbour** —
/// `minmax` pattern 2, `slicescontains`, `waitgroupgo` — in each of the three
/// statement lists a neighbour can live in.
///
/// guff dispatched all three from `NodeRef::BlockStmt` alone, so every pair
/// written inside a `switch` or `select` case was invisible: upstream reaches
/// the neighbour with `Cursor.PrevSibling`/`NextSibling`, which is a statement
/// on `BlockStmt_List`, `CaseClause_Body` **and** `CommClause_Body`
/// (`slicescontains.go:311` names the three).
///
/// Asserted as the set of report positions with the check name: nine of the
/// ten findings repeat one of three messages, so `any(contains(…))` — and a
/// bare total — hold for most subsets of this file. The tenth shape
/// (`minmaxCommIsNotAStatement`) must produce **nothing**, which only an exact
/// set can say. Every row was measured against golangci-lint 2.12.2 on this
/// same file before it was written down.
#[test]
fn modernize_reads_the_neighbouring_statement_in_case_and_comm_clauses() {
    let pkg =
        support::typecheck_fixture("modernize", "example.com/modernize/stmtlist", "stmtlist.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64, String)> = support::run_analyzer_diagnostics(modernize(), &pkg)
        .into_iter()
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column, d.category)
        })
        .collect();
    got.sort();
    let want: Vec<(i64, i64, String)> = vec![
        // minmax: block, `case` body, `select` comm clause body.
        (18, 5, "minmax"),
        (29, 6, "minmax"),
        (41, 6, "minmax"),
        // …and nothing at line 56: there the assignment above the `if` is the
        // clause's own `Comm`, which upstream rejects and which is not in the
        // body slice at all.
        //
        // slicescontains: `return false` as the next sibling, `found = false`
        // as the previous sibling in each clause kind, and the type-switch
        // binding beats ranges over.
        (69, 3, "slicescontains"),
        (85, 3, "slicescontains"),
        (100, 3, "slicescontains"),
        (115, 3, "slicescontains"),
        // waitgroupgo: `wg.Add(1)` above the `go`, in all three lists.
        (128, 2, "waitgroupgo"),
        (138, 3, "waitgroupgo"),
        (149, 3, "waitgroupgo"),
    ]
    .into_iter()
    .map(|(l, c, n): (i64, i64, &str)| (l, c, n.to_string()))
    .collect();
    assert_eq!(got, want);
}

#[test]
fn modernize_flags_waitgroupgo() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/waitgroupgo",
        "waitgroupgo.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    assert!(
        messages.iter().any(|m| m.contains("WaitGroup.Go")),
        "{messages:?}"
    );
}

/// The destination can be a call result — syncthing writes `w.Header()[k] = v`.
/// That one went unreported not because the shape was rejected but because the
/// fix text could not be built: rendering the tree by hand had no case for a
/// call with no arguments, and a failure there drops the diagnostic.
#[test]
fn modernize_flags_mapsloop() {
    let pkg =
        support::typecheck_fixture("modernize", "example.com/modernize/mapsloop", "mapsloop.go");
    let messages = support::run_analyzer(modernize(), &pkg);
    // Counted: two loops, two findings — a plain map variable and a call
    // result.
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.contains("Replace m[k]=v loop with maps.Copy"))
            .count(),
        2,
        "{messages:?}"
    );
}

#[test]
fn modernize_flags_slicesbackward() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/slicesbackward",
        "slicesbackward.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    assert!(
        messages.iter().any(|m| m.contains("slices.Backward")),
        "{messages:?}"
    );
}

/// Every `reflecttypefor` call site in the fixture, by line.
///
/// The message carries no operand, so counting it is the only way to tell the
/// shapes apart — and the count alone is why the old assertion (`hits.len() ==
/// 2`) survived three separate defects: `NoEffects` matched only the outermost
/// node and knew nothing of the pure builtins, and the `.Elem()` arm had no
/// length rule.
#[test]
fn modernize_flags_reflecttypefor() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/reflecttypefor",
        "reflecttypefor.go",
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64)> = support::run_analyzer_diagnostics(modernize(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("TypeFor"))
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column)
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (17, 9), // TypeOf((*T)(nil)).Elem()
            (38, 3), // *new(string) — `new` is a pure builtin
            (39, 3), // *new(int64)
            (40, 3), // *new([]byte)
            (50, 3), // make([]int, 3)
            (51, 3), // min(1, 2)
            (86, 9),  // TypeOf((*T)(nil)) with no .Elem() after it
            (97, 3),  // map[string]any(nil) — `any` is an alias, not an unnamed interface
            (98, 3),  // []int(nil)
            (99, 3),  // map[string]int(nil)
            (126, 3), // List[int]{}
            (128, 3), // List[Expr]{} — a *named* interface type argument
            (132, 3), // uint(0)
        ],
        "since golangci-lint 2.14.0 an operand naming a value is never rewritten \
         (`usesNonTypeSymbol`): lines 13, 49, 58-61, 80 and 112/114 go through a \
         variable and are silent now. Lines 22 (interface), 69-71 (effects one \
         level down), 79 (element type too long), 113/115 and 127/129 (a List \
         of an unnamed struct, of an unnamed interface), 130 (an interface) and \
         131 (a field key) must stay silent",
    );
}

#[test]
fn modernize_flags_reflecttypeassert() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/reflecttypeassert",
        "reflecttypeassert.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    let hits: Vec<_> = messages
        .iter()
        .filter(|m| m.contains("can be simplified using reflect.TypeAssert"))
        .collect();
    assert_eq!(
        hits.len(),
        6,
        "expected exactly 6 reflecttypeassert hits (6 positive / negatives skipped), got {} {messages:?}",
        hits.len()
    );
    assert!(
        hits.iter().any(|m| m.contains("Interface().(string)")),
        "{messages:?}"
    );
    assert!(
        hits.iter().any(|m| m.contains("Interface().(payload)")),
        "{messages:?}"
    );
    assert!(
        hits.iter().any(|m| m.contains("Interface().(io.Reader)")),
        "{messages:?}"
    );
    assert!(
        hits.iter().any(|m| m.contains("Interface().(int)")),
        "{messages:?}"
    );
    assert!(
        hits.iter().any(|m| m.contains("Interface().(error)")),
        "{messages:?}"
    );
}

#[test]
fn modernize_flags_atomictypes() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/atomictypes",
        "atomictypes.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    let hits: Vec<_> = messages
        .iter()
        .filter(|m| m.contains("may be simplified using atomic."))
        .collect();
    // goodLocal (x Int32), goodShadowAlias (x Int32), goodField (X.x Int32 + Z.y Int64)
    assert_eq!(
        hits.len(),
        4,
        "expected exactly 4 atomictypes hits, got {} {messages:?}",
        hits.len()
    );
    assert_eq!(
        hits.iter().filter(|m| m.contains("atomic.Int32")).count(),
        3,
        "{messages:?}"
    );
    assert!(
        hits.iter().any(|m| m.contains("atomic.Int64")),
        "{messages:?}"
    );
    // Negatives must not be reported.
    assert!(
        !messages.iter().any(|m| m.contains("var x2 ")),
        "init-assigned var must be skipped: {messages:?}"
    );
    assert!(
        !messages.iter().any(|m| m.contains("var z ")),
        "unsynchronized load must be skipped: {messages:?}"
    );
    assert!(
        !messages.iter().any(|m| m.contains("var n ")),
        "a field named in an elided `[]*P{{…}}` literal must be skipped: {messages:?}"
    );
}

/// `atomictypes` keeps only local vars once the package has files it cannot see.
///
/// Upstream: `if !isLocal(v) && len(pass.IgnoredFiles) > 0 { continue }`. A
/// package-level var or a struct field can be used from a build-excluded file,
/// so the rewrite the analyzer proposes might not compile there; a local var
/// cannot be. coredns's `plugin/forward` and `plugin/grpc` each carry a
/// `//go:build gofuzz` file, which is what makes their `robin uint32` fields
/// silent upstream — guff reported both.
#[test]
fn modernize_atomictypes_drops_non_locals_when_the_package_has_ignored_files() {
    let names = |pkg: &std::sync::Arc<guff_packages::Package>| -> Vec<String> {
        support::run_analyzer(modernize(), pkg)
            .into_iter()
            .filter(|m| m.contains("may be simplified using atomic."))
            .collect()
    };

    let clean = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/ignoredfiles",
        "ignoredfiles.go",
    );
    let all = names(&clean);
    assert_eq!(all.len(), 3, "field, package var and local var: {all:?}");

    let with_ignored = support::typecheck_fixture_with_ignored_files(
        "modernize",
        "example.com/modernize/ignoredfiles",
        "ignoredfiles.go",
        &["ignoredfiles_gofuzz.go"],
    );
    let kept = names(&with_ignored);
    assert_eq!(
        kept.len(),
        1,
        "only the local var survives an ignored file: {kept:?}"
    );
    assert!(kept[0].contains("var n uint32"), "{kept:?}");
}

/// The goroutine's own call has to go, or the fix does not parse.
///
/// `go func() {...}()` becomes `wg.Go(func() {...})`: the `(` of the trailing
/// `()` is deleted so the `)` closes `wg.Go(`. guff was leaving it, writing
/// `wg.Go(func() {...}()` — a syntax error. Both spellings report the same
/// diagnostic, so only the edits can tell them apart.
#[test]
fn modernize_waitgroupgo_fix_removes_the_goroutine_call_parens() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/waitgroupgo",
        "waitgroupgo.go",
    );
    let mut checked = 0;
    for d in support::run_analyzer_diagnostics(modernize(), &pkg) {
        if !d.message.contains("WaitGroup.Go") {
            continue;
        }
        let edits = &d.suggested_fixes[0].text_edits;
        assert!(
            edits.iter().any(|e| e.new_text.ends_with(".Go(")),
            "{edits:?}"
        );
        // A one-byte deletion spanning `(`: lparen..rparen of the go call.
        assert!(
            edits
                .iter()
                .any(|e| e.new_text.is_empty() && e.end == e.pos + 1),
            "the trailing `()` must lose its `(`: {edits:?}"
        );
        checked += 1;
    }
    // The `defer wg.Done()` goroutine and the three that end with a bare
    // `wg.Done()` — the edits are the same shape for both arms.
    assert_eq!(checked, 4, "four reported goroutines in the fixture");
}

/// An index the body never reads must not survive into the range clause.
///
/// `for i := 0; i < n; i++` with no use of `i` becomes `for range n` upstream,
/// not `for i := range n` — the latter is `declared and not used` and does not
/// compile. Nothing in the finding says which one guff writes, so only the edit
/// text can pin it (COMPAT-HARDENING, `compat/fix/`).
/// x/tools v0.53 rangeint (go.dev/issue/77161, 82954): every loop in the
/// fixture is marked `// want` or `// nope`, and the marks were checked against
/// golangci-lint 2.16.0 by `compat/golden/cases/modernize-rangeint-v053`.
/// Pins the reported line set exactly: each of upstream's three aliasing
/// branches for `for i = 0` (a use after the loop, an assignment or `&i`
/// outside it, a closure starting after `i`'s declaration), their
/// boundaries, and the cgo conversion skip.
#[test]
fn modernize_rangeint_v053_aliasing_and_cgo_shapes() {
    let file = "rangeint_v053_extra.go";
    let pkg = support::typecheck_fixture("modernize", "example.com/modernize/extra", file);
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let src = std::fs::read_to_string(support::testdata("modernize").join(file)).expect("fixture source");
    let want: Vec<i64> = src
        .lines()
        .enumerate()
        .filter(|(_, l)| l.contains("for ") && l.contains("// want"))
        .map(|(i, _)| i as i64 + 1)
        .collect();
    let nope = src.lines().filter(|l| l.contains("for ") && l.contains("// nope")).count();
    let mut got: Vec<i64> = support::run_analyzer_diagnostics(modernize(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("range over int"))
        .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line)
        .collect();
    got.sort();
    assert_eq!(want.len(), 12, "fixture marks changed");
    assert_eq!(nope, 17, "fixture marks changed");
    assert_eq!(got, want, "rangeint lines differ from the // want marks");
}

/// x/tools v0.53 (go.dev/issue/82954): errorsastype and reflecttypefor skip a
/// type whose `TypeString` would spell a `_Ctype_`/`_Cfunc_` name; a named or
/// alias type over one prints its own name and is reported. The fixture also
/// pins errorsastype on generic instances (`G[int]`, `G2[K, V]`), which the
/// source-text type spelling used to give up on.
#[test]
fn modernize_errorsastype_reflecttypefor_v053_cgo_shapes() {
    let file = "cgo_types_v053_extra.go";
    let pkg = support::typecheck_fixture("modernize", "example.com/modernize/extra", file);
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let src = std::fs::read_to_string(support::testdata("modernize").join(file)).expect("fixture source");
    let marked = |mark: &str| -> Vec<i64> {
        src.lines()
            .enumerate()
            .filter(|(_, l)| {
                l.contains(mark) && (l.contains("errors.As(") || l.contains("reflect.TypeOf("))
            })
            .map(|(i, _)| i as i64 + 1)
            .collect()
    };
    let want = marked("// want");
    let nope = marked("// nope");
    let mut got: Vec<i64> = support::run_analyzer_diagnostics(modernize(), &pkg)
        .into_iter()
        .filter(|d| d.message.starts_with("errors.As can be") || d.message.starts_with("reflect.TypeOf call"))
        .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line)
        .collect();
    got.sort();
    got.dedup();
    assert_eq!(want.len(), 21, "fixture marks changed");
    assert_eq!(nope.len(), 23, "fixture marks changed");
    assert_eq!(got, want, "errorsastype/reflecttypefor lines differ from the // want marks");
}

/// x/tools v0.53 reflecttypefor drops `.Elem()` only when the TypeOf
/// operand's own type has an Elem method (pointer, slice, array, chan, map).
/// A defined type, an alias or a type parameter over one goes down the plain
/// arm: `reflect.TypeFor[P]().Elem()`. Both arms report at the same position,
/// so the arm is read off the fix: three edits drop `.Elem()`, two keep it.
#[test]
fn modernize_reflecttypefor_elem_needs_a_structural_operand() {
    let file = "reflecttypefor_elem_named.go";
    let pkg = support::typecheck_fixture("modernize", "example.com/modernize/elemnamed", file);
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let src = std::fs::read_to_string(support::testdata("modernize").join(file)).expect("fixture source");
    let marked = |mark: &str| -> Vec<(i64, &'static str)> {
        src.lines()
            .enumerate()
            .filter(|(_, l)| l.contains("reflect.TypeOf(") && l.trim_end().ends_with(&format!("// {mark}")))
            .map(|(i, _)| (i as i64 + 1, if mark == "elem" { "elem" } else { "plain" }))
            .collect()
    };
    let mut want = marked("elem");
    want.extend(marked("plain"));
    want.sort();
    assert_eq!(want.len(), 29, "fixture marks changed"); // + 2 stdlib lines only the golden case sees
    assert_eq!(marked("nope").len(), 6, "fixture marks changed");
    let mut got: Vec<(i64, &'static str)> = support::run_analyzer_diagnostics(modernize(), &pkg)
        .into_iter()
        .filter(|d| d.message.starts_with("reflect.TypeOf call"))
        .map(|d| {
            let edits = d.suggested_fixes[0].text_edits.len();
            let arm = if edits == 3 { "elem" } else { "plain" };
            (fset.position(guff::position::Pos(d.pos as i64)).line, arm)
        })
        .collect();
    got.sort();
    assert_eq!(got, want, "reflecttypefor arms differ from the fixture marks");
}

#[test]
fn modernize_rangeint_drops_an_index_the_body_never_reads() {
    let pkg =
        support::typecheck_fixture("modernize", "example.com/modernize/rangeint", "rangeint.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let src = std::fs::read_to_string(support::testdata("modernize").join("rangeint.go"))
        .expect("fixture source");
    let mut headers: Vec<String> = Vec::new();
    for d in support::run_analyzer_diagnostics(modernize(), &pkg) {
        if !d.message.contains("range over int") {
            continue;
        }
        // The fix is upstream's handful of small edits around the limit;
        // apply them to the loop's line and read the header back.
        let base = fset.file(guff::position::Pos(d.pos as i64)).expect("file").base() as u32;
        let line_start = src[..(d.pos - base) as usize].rfind('\n').map_or(0, |i| i + 1);
        let line_end = line_start + src[line_start..].find('\n').unwrap_or(src.len() - line_start);
        let mut edits: Vec<_> = d.suggested_fixes[0]
            .text_edits
            .iter()
            .filter(|e| (e.pos - base) as usize >= line_start && (e.end - base) as usize <= line_end)
            .collect();
        edits.sort_by_key(|e| std::cmp::Reverse((e.pos, e.end)));
        let mut line = src[line_start..line_end].to_string();
        for e in edits {
            let (p, q) = ((e.pos - base) as usize - line_start, (e.end - base) as usize - line_start);
            line.replace_range(p..q, &e.new_text);
        }
        headers.push(line.split('{').next().unwrap_or(&line).trim().to_string());
    }

    // `indexUnused`, `indexShadowedInBody` and `nestedShadowedIndex`'s outer
    // loop. All three are why resolution is by object: an inner `i` — a
    // declaration or another loop's index — would read as a use by name.
    assert_eq!(
        headers.iter().filter(|h| *h == "for range n").count(),
        3,
        "{headers:?}"
    );
    // `for i = 0` has no declaration to drop, so `assignIndexUnusedInBody`
    // keeps its index even though the body never reads it.
    assert!(
        headers.iter().any(|h| h == "for i = range n"),
        "{headers:?}"
    );
    assert!(
        headers.iter().any(|h| h == "for i := range n"),
        "a read index still binds: {headers:?}"
    );
}

/// The `found := false` / `found = true` shape must keep the source's own
/// assignment token.
///
/// Upstream replaces only the previous assignment's right-hand side, so `:=`
/// survives. guff rewrote from the left-hand side and spelled `=`, turning
/// `found := false` into `found = slices.Contains(...)` — `undefined: found`,
/// a `--fix` that does not compile.
#[test]
fn modernize_slicescontains_reads_the_predicate_signature() {
    // The `ContainsFunc` half declines a variadic predicate, and one whose
    // parameter type is not *identical* to the slice's element type —
    // assignability is not enough, because `slices.ContainsFunc` instantiates
    // `F ~func(E) bool` with the element type. guff checked neither, and k6
    // `internal/js/modules/k6/grpc/client.go:445` is the second shape: `stack`
    // is `[]*sobek.Object` while `SameAs(other Value) bool` takes the interface.
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/slicescontains",
        "slicescontains.go",
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<i64> = support::run_analyzer_diagnostics(modernize(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("Loop can be simplified using slices."))
        .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line)
        .collect();
    got.sort_unstable();
    assert_eq!(
        got,
        vec![
            4,   // v == needle
            13,  // s[i] == needle
            23,  // a func literal predicate of the element type
            32,  // a break body
            42,  // the bool accumulator
            125, // a predicate whose parameter *is* the element type
            135, // …and one where the element type is the interface
            // Not 147 or 159: a needle that is a *call*. x/tools v0.50
            // (golangci-lint 2.14.0) requires `NoEffects` of the needle; v0.44
            // had no purity check and rewrote both.
        ],
        "{got:?}"
    );
}

#[test]
fn modernize_slicescontains_keeps_the_assignment_token() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/slicescontains",
        "slicescontains.go",
    );
    let mut found = 0;
    for d in support::run_analyzer_diagnostics(modernize(), &pkg) {
        if !d.message.contains("Loop can be simplified using slices.") {
            continue;
        }
        let edits = &d.suggested_fixes[0].text_edits;
        // The bool-accumulator shape is the one that rewrites an rhs to a bare
        // `slices.Contains(...)` with no assignment token of its own.
        if let Some(e) = edits.iter().find(|e| {
            e.new_text.starts_with("slices.Contains(") || e.new_text.starts_with("!slices.Contains(")
        }) {
            assert!(
                !e.new_text.contains('='),
                "the fix must not spell the assignment itself: {e:?}"
            );
            found += 1;
        }
    }
    assert!(found > 0, "the fixture has the bool-accumulator shape");
}

/// A fix that names a package has to add the import, and has to name the
/// package the way *this file* can.
///
/// `mapsloop.go` does not import `maps` at all, so the fix must carry the
/// import edit or `--fix` writes a file that does not compile. That is not
/// visible in any finding-set comparison: the message says `maps.Copy` either
/// way (COMPAT-HARDENING, `compat/fix/`).
#[test]
fn modernize_mapsloop_fix_adds_the_maps_import() {
    let pkg =
        support::typecheck_fixture("modernize", "example.com/modernize/mapsloop", "mapsloop.go");
    let mut replacements = Vec::new();
    for d in support::run_analyzer_diagnostics(modernize(), &pkg) {
        if !d.message.contains("maps.Copy") {
            continue;
        }
        let edits = &d.suggested_fixes[0].text_edits;
        assert_eq!(edits.len(), 2, "import edit + replacement: {edits:?}");
        // The import edit comes first and is an insertion.
        assert_eq!(edits[0].pos, edits[0].end);
        assert_eq!(edits[0].new_text, "import \"maps\"\n\n");
        replacements.push(edits[1].new_text.clone());
    }
    replacements.sort();
    // The second one names a call, which is the shape the hand-written printer
    // could not render — and a fix it cannot write is a finding it does not
    // make.
    assert_eq!(
        replacements,
        vec![
            "maps.Copy(dst, src)".to_string(),
            "maps.Copy(w.Header(), r.header)".to_string(),
        ]
    );
}

/// The prefix comes from the declaration's imports, not from the call site's
/// alias.
///
/// `atomictypes.go` imports `sync/atomic` twice — once plainly and once as
/// `myatomic` — and one function reaches the package through the alias. guff
/// used to copy the alias into the *declaration*, writing
/// `var x myatomic.Int32`; upstream writes `atomic.Int32`, because the name it
/// picks is the one `AddImport` finds in scope at the declaration, and the
/// plain import is the first spec in the file.
#[test]
fn modernize_atomictypes_fix_names_the_package_the_declaration_can_see() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/atomictypes",
        "atomictypes.go",
    );
    let mut type_edits: Vec<String> = Vec::new();
    for d in support::run_analyzer_diagnostics(modernize(), &pkg) {
        if !d.message.contains("may be simplified using atomic.") {
            continue;
        }
        for edit in &d.suggested_fixes[0].text_edits {
            assert!(
                !edit.new_text.starts_with("import "),
                "sync/atomic is already imported; nothing to add: {edit:?}"
            );
            if edit.new_text.starts_with("atomic.") || edit.new_text.starts_with("myatomic.") {
                type_edits.push(edit.new_text.clone());
            }
        }
    }
    assert!(!type_edits.is_empty(), "the fixture reports something");
    assert!(
        type_edits.iter().all(|t| t.starts_with("atomic.")),
        "the alias must not reach the declaration: {type_edits:?}"
    );
}

/// omitzero offers **two** fixes, and they deliberately conflict.
///
/// Upstream reports a deletion and a replacement over the same span, so
/// golangci-lint's fixer sees an overlap and drops every modernize edit in the
/// file — a user running `--fix` gets nothing here. guff emitted only the
/// `omitzero` half, which had nothing to conflict with, so it silently rewrote
/// the tag: `omitempty` -> `omitzero` is a change to what the encoder puts on
/// the wire, made without asking.
///
/// The spans are asserted relative to the tag literal (the diagnostic's own
/// Pos), because that is where the old code was wrong in the other direction:
/// it replaced the *whole literal* rather than the `,omitempty` run inside it.
#[test]
fn modernize_omitzero_offers_a_removal_and_a_replacement() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/omitzeroshapes",
        "omitzero_shapes.go",
    );
    let mut spans: Vec<(u32, u32, String)> = Vec::new();
    for d in support::run_analyzer_diagnostics(modernize(), &pkg) {
        if !d.message.contains("Omitempty has no effect") {
            continue;
        }
        assert_eq!(
            d.suggested_fixes.len(),
            2,
            "both alternatives are reported: {:?}",
            d.suggested_fixes
        );
        assert_eq!(d.suggested_fixes[0].message, "Remove redundant omitempty tag");
        assert_eq!(
            d.suggested_fixes[1].message,
            "Replace omitempty with omitzero (behavior change)"
        );
        for fix in &d.suggested_fixes {
            let edit = &fix.text_edits[0];
            spans.push((edit.pos - d.pos, edit.end - edit.pos, edit.new_text.clone()));
        }
    }

    // Offsets from the start of the tag literal; lengths in source bytes.
    // Confirmed against golangci-lint 2.12.2 on the same fixture.
    assert_eq!(
        spans,
        vec![
            // `"json:\"value,omitempty\""` — the escaped quote is two source
            // bytes for one value byte, so the run starts at 13, not 11.
            (13, 10, String::new()),
            (13, 10, ",omitzero".to_string()),
            // `` `json:",omitempty"` `` — json carries nothing else, so the
            // removal takes the literal whole, backquotes included.
            (0, 19, String::new()),
            (7, 10, ",omitzero".to_string()),
            // Another key follows, so only the json tag goes — and the regex's
            // trailing `\s?` takes the space with it.
            (1, 18, String::new()),
            (7, 10, ",omitzero".to_string()),
        ],
        "upstream's spans, per omitzero.go and astutil.RangeInStringLiteral"
    );
}

/// `omitzero` is off for a package that carries a kubebuilder marker.
///
/// kubebuilder has its own interpretation of the tag (go.dev/issue/76649), so
/// upstream returns before reporting — for the whole package, not just the
/// fields near a marker. dapr's `pkg/apis/**` are CRD types of exactly this
/// shape: 24 findings golangci-lint does not make.
///
/// The marker lives in a comment, and the production load parses without
/// `PARSE_COMMENTS`, so the check re-reads the retained source. The fixture
/// keeps the marker on a doc comment two fields away from the tags it silences.
#[test]
fn modernize_omitzero_is_off_for_a_kubebuilder_package() {
    let with_marker = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/omitzerokubebuilder",
        "omitzero_kubebuilder.go",
    );
    let silenced = support::run_analyzer(modernize(), &with_marker);
    assert!(
        !silenced.iter().any(|m| m.contains("Omitempty")),
        "a kubebuilder package reports no omitzero at all: {silenced:?}"
    );

    let plain = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/omitzeroplain",
        "omitzero_plain.go",
    );
    let reported = support::run_analyzer(modernize(), &plain);
    assert_eq!(
        reported
            .iter()
            .filter(|m| m.contains("Omitempty has no effect on nested struct fields"))
            .count(),
        2,
        "the same shape without a marker keeps both: {reported:?}"
    );
}

/// Exact list, not `any(contains(…))`: eight of the nine rows differ only in a
/// name, and eight *more* shapes in the same file must stay silent — the
/// `synctest.Test` wrapper vitess writes its subtests with, a literal at
/// argument index 0, a blank context, a shadowed `t`. A single-shape fixture
/// with a `contains` assertion is what let all of them through.
#[test]
fn modernize_flags_testingcontext() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/testingcontext",
        "testingcontext.go",
    );
    let mut messages: Vec<String> = support::run_analyzer(modernize(), &pkg)
        .into_iter()
        .filter(|m| m.contains(".Context"))
        .collect();
    messages.sort();
    assert_eq!(
        messages,
        vec![
            "context.WithCancel can be modernized using b.Context",
            "context.WithCancel can be modernized using sub.Context",
            // TestPlain, TestSubtest, TestTODO, TestNestedBlock, TestForBody,
            // TestSwitchCase.
            "context.WithCancel can be modernized using t.Context",
            "context.WithCancel can be modernized using t.Context",
            "context.WithCancel can be modernized using t.Context",
            "context.WithCancel can be modernized using t.Context",
            "context.WithCancel can be modernized using t.Context",
            "context.WithCancel can be modernized using t.Context",
        ],
        "{messages:?}"
    );
}

#[test]
fn modernize_flags_unsafefuncs() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/unsafefuncs",
        "unsafefuncs.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    assert!(
        messages.iter().filter(|m| m.contains("unsafe.Add")).count() >= 2,
        "{messages:?}"
    );
    assert!(
        !messages.iter().any(|m| m.contains("namedUP")),
        "{messages:?}"
    );
}

#[test]
fn modernize_flags_importcomment() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/importcomment",
        "importcomment.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("canonical import path comment")),
        "{messages:?}"
    );
}

/// x/tools v0.44's stringscut is **Index → Cut**: `strings.Split(…)[0]` is a
/// later upstream's pattern and golangci-lint 2.12 does not report it, so the
/// Split shapes in `stringscut.go` are silent controls.
#[test]
fn modernize_stringscut_ignores_split_first() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/stringscut",
        "stringscut.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    assert!(
        !messages.iter().any(|m| m.contains("stringscut")),
        "{messages:?}"
    );
}

/// The Index → Cut / Contains shapes, every branch of upstream's use
/// classification. 23 reports out of 33 calls, pinned by line: the messages
/// repeat, and the ten silent calls (`i > 0`, `i` escaping, `s` reassigned or
/// its address taken, a field argument, an unguarded one-byte `s[i+1:]`, a
/// plain `i =`, a guard behind a function literal, a three-index slice, a
/// parenthesised `i`) are what a looser rule gets wrong.
#[test]
fn modernize_flags_index_that_could_be_cut() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/indexcut",
        "indexcut.go",
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, String)> = support::run_analyzer_diagnostics(modernize(), &pkg)
        .into_iter()
        .filter(|d| d.category == "stringscut")
        .map(|d| (fset.position(guff::position::Pos(d.pos as i64)).line, d.message))
        .collect();
    got.sort();
    let want: Vec<(i64, String)> = [
        (21, "strings.Index can be simplified using strings.Cut"),
        (30, "strings.IndexByte can be simplified using strings.Cut"),
        (38, "strings.IndexByte can be simplified using strings.Cut"),
        (47, "strings.Index can be simplified using strings.Contains"),
        (56, "strings.Index can be simplified using strings.Contains"),
        (57, "strings.Index can be simplified using strings.Contains"),
        (58, "strings.Index can be simplified using strings.Contains"),
        (59, "strings.Index can be simplified using strings.Contains"),
        (65, "strings.Index can be simplified using strings.Contains"),
        (66, "strings.Index can be simplified using strings.Contains"),
        (67, "strings.Index can be simplified using strings.Contains"),
        (114, "bytes.Index can be simplified using bytes.Cut"),
        (123, "bytes.IndexByte can be simplified using bytes.Contains"),
        (129, "strings.IndexByte can be simplified using strings.Contains"),
        (141, "strings.Index can be simplified using strings.Cut"),
        (147, "strings.Index can be simplified using strings.Cut"),
        (157, "strings.Index can be simplified using strings.Contains"),
        (171, "strings.Index can be simplified using strings.Cut"),
        (180, "strings.Index can be simplified using strings.Cut"),
        (181, "strings.Index can be simplified using strings.Cut"),
        (194, "strings.Index can be simplified using strings.Cut"),
        (203, "strings.Index can be simplified using strings.Cut"),
        (212, "strings.Index can be simplified using strings.Cut"),
    ]
    .into_iter()
    .map(|(l, m)| (l, m.to_string()))
    .collect();
    assert_eq!(got, want);
}

#[test]
fn modernize_flags_newexpr() {
    let pkg =
        support::typecheck_fixture("modernize", "example.com/modernize/newexpr", "newexpr.go");
    let messages = support::run_analyzer(modernize(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("intVar can be an inlinable wrapper around new(expr)")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("varOf can be an inlinable wrapper around new(expr)")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("alreadyAnnotated can be an inlinable wrapper around new(expr)")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("call of intVar(x) can be simplified to new(x)")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("call of stringVar(x) can be simplified to new(x)")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("call of varOf(x) can be simplified to new(x)")),
        "{messages:?}"
    );
    // Untyped int → int64 parameter must not rewrite.
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("call of int64Var(x) can be simplified to new(x)")),
        "{messages:?}"
    );
    // Variadic must not be flagged as a new-like wrapper.
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("variadic can be an inlinable wrapper")),
        "{messages:?}"
    );
}

/// The `call of F(x)` arm when `F` was declared in a package guff did not
/// analyse.
///
/// Upstream exports a `newLike` fact from the declaring package and
/// golangci-lint runs the analyzer over dependencies, so a wrapper in another
/// module arrives as a fact. guff imports dependencies from export data, so
/// the fact never comes — and azcore's `to.Ptr` plus govmomi's `NewBool` were
/// 42 of beats' golangci-only rows on that alone.
///
/// The three silent shapes are the predicate: a body that takes the address of
/// a *copy*, a second parameter, and an address that is not the parameter's.
#[test]
fn modernize_newexpr_reads_a_wrapper_declared_in_a_dependency() {
    let dir = support::testdata("modernize");
    let dep = dir.join("stub/dep/to/to.go");
    let pkg = support::typecheck_with_deps(
        "example.com/modernize/newexprdep",
        &dir.join("newexpr_dep.go"),
        &[("example.com/dep/to", &dep)],
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    let calls: Vec<&String> = messages
        .iter()
        .filter(|m| m.contains("can be simplified to new(x)"))
        .collect();
    assert_eq!(
        calls.len(),
        2,
        "only the two `to.Ptr` calls: {messages:?}"
    );
    assert!(
        calls
            .iter()
            .all(|m| m.contains("call of Ptr(x) can be simplified to new(x)")),
        "{calls:?}"
    );
    // The declaration arm belongs to the package that declares it, which guff
    // is not analysing here.
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("can be an inlinable wrapper")),
        "{messages:?}"
    );
}

/// A dependency's *method* is not its function of the same name: `box.Ptr(v)`
/// and a call through an interface were reported because `func Ptr` is
/// new-like. golangci-lint 2.16.0 reports the function call only.
#[test]
fn modernize_newexpr_does_not_take_a_method_for_the_function_of_its_name() {
    let dir = support::testdata("modernize");
    let dep = dir.join("stub/dep/box/box.go");
    let pkg = support::typecheck_with_deps(
        "example.com/modernize/newexprdepmethod",
        &dir.join("newexpr_dep_method.go"),
        &[("example.com/dep/box", &dep)],
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    let calls = messages
        .iter()
        .filter(|m| m.contains("can be simplified to new(x)"))
        .count();
    assert_eq!(calls, 1, "only `box.Ptr`: {messages:?}");
}

/// The constant-argument shapes of the `call of F(x)` arm.
///
/// `new(expr)` gives a constant its **default** type, so the rewrite is only
/// offered when that default *is* the wrapper's element type. The type checker
/// cannot be asked directly: it records the converted type for an untyped
/// constant in an argument position, so `int64Of(1)` has `int64` on the `1`
/// even though `new(1)` is a `*int` (go.dev/issue/70638; upstream re-runs
/// `types.CheckExpr` on the argument alone, guff reads the shape).
///
/// Counted per shape rather than `any(contains(…))`: the previous test asserted
/// that *some* `call of varOf(x)` was reported, and stayed green while every
/// `boolPtr(true)` in the corpus went missing — `true` is an `Ident`, not a
/// literal, and the old matcher only looked at literals. On elastic/beats that
/// was 138 golangci-only findings.
#[test]
fn modernize_newexpr_uses_the_constants_default_type() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/newexprshapes",
        "newexpr_shapes.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    let calls: Vec<&String> = messages
        .iter()
        .filter(|m| m.contains("can be simplified to new(x)"))
        .collect();
    let count = |name: &str| {
        calls
            .iter()
            .filter(|m| m.contains(&format!("call of {name}(x)")))
            .count()
    };

    // 8 wrappers are declared; each is reported once as new-like.
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.contains("can be an inlinable wrapper around new(expr)"))
            .count(),
        8,
        "{messages:?}"
    );

    // anyOf: 2 typed operands + 11 untyped constants + 10 constant
    // expressions + 3 conversions. `anyOf[int64](1)` is not among them.
    assert_eq!(count("anyOf"), 26, "{calls:?}");
    // intOf: the plain literal, `len("abc")`, `int(untypedInt)`,
    // `math.MaxInt8`, and three of the four calls in `localConstants`.
    assert_eq!(count("intOf"), 7, "{calls:?}");
    assert_eq!(count("stringOf"), 1, "{calls:?}");
    // int64Of: the typed package-level and the typed local int64 constant.
    // `int64Of(1)` and `int64Of(untypedInt)` default to int, so `new(x)`
    // would change the type.
    assert_eq!(count("int64Of"), 2, "{calls:?}");
    // complexOf(1i): untyped imaginary defaults to complex128.
    assert_eq!(count("complexOf"), 1, "{calls:?}");
    // float32Of(1.5) and myIntOf(1) are silent for the same reason: float64
    // and int are not float32 and myInt.
    assert_eq!(count("float32Of"), 0, "{calls:?}");
    assert_eq!(count("myIntOf"), 0, "{calls:?}");
    // math.Pi: since x/tools v0.53.0 the argument is re-checked at the call
    // position, so a qualified name resolves (it was silent before).
    assert_eq!(count("float64Of"), 1, "{calls:?}");

    assert_eq!(calls.len(), 38, "{calls:?}");
}

/// x/tools v0.53.0 `newexpr` re-type-checks *every* argument on its own at the
/// call position (`types.CheckExpr(…, call.Pos(), arg, …)`) and judges it on
/// its default type (PHASE10-LEDGER xtools #12): untyped non-constant
/// arguments, typed `&&`/`!` over a typed constant, `nil`, func types, an
/// inferred or partially instantiated generic function, local and imported
/// constants, the builtins whose result is untyped, and constant versus
/// non-constant shifts of an untyped float. The reported lines are golangci-lint 2.16.0's,
/// and the fixture's `// report` comments must name exactly those lines.
#[test]
fn modernize_newexpr_judges_the_argument_on_its_own() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/newexpruntyped",
        "newexpr_untyped.go",
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<i64> = support::run_analyzer_diagnostics(modernize(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("can be simplified to new(x)"))
        .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line)
        .collect();
    got.sort();
    let want: Vec<i64> = vec![
        54, 56, 59, 60, 61, 63, 65, 66, 67, 69, 74, 75, 92, 94, 102, 104, 105, 106, 107, 109, 111,
        113, 114, 116, 119, 126, 128, 129, 131, 132, 133, 137, 138, 140, 147, 168, 169, 170, 172,
    ];
    assert_eq!(got, want);

    let src = std::fs::read_to_string(support::testdata("modernize").join("newexpr_untyped.go"))
        .expect("read fixture");
    let commented: Vec<i64> = src
        .lines()
        .enumerate()
        .filter(|(_, l)| {
            let l = l.trim_start();
            !l.starts_with("//") && l.contains("// report")
        })
        .map(|(i, _)| i as i64 + 1)
        .collect();
    assert_eq!(commented, want, "the fixture's `// report` comments drifted");
}

#[test]
fn modernize_flags_errorsastype() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/errorsastype",
        "errorsastype.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    let as_type: Vec<_> = messages
        .iter()
        .filter(|m| m.contains("errors.As can be simplified using AsType"))
        .collect();
    assert!(
        as_type.len() >= 9,
        "expected >=9 AsType suggestions, got {} {messages:?}",
        as_type.len()
    );
    assert!(
        as_type.iter().any(|m| m.contains("AsType[*os.PathError]")),
        "{messages:?}"
    );
    assert!(
        as_type.iter().any(|m| m.contains("AsType[*os.LinkError]")),
        "{messages:?}"
    );
    assert!(
        as_type.iter().any(|m| m.contains("AsType[FooError]")),
        "{messages:?}"
    );
}

#[test]
fn modernize_flags_stringsbuilder() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/stringsbuilder",
        "stringsbuilder.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    let hits: Vec<_> = messages
        .iter()
        .filter(|m| m.contains("using string += string in a loop is inefficient"))
        .collect();
    assert_eq!(
        hits.len(),
        4,
        "expected exactly 4 stringsbuilder hits (4 positive / 5 negative), got {} {messages:?}",
        hits.len()
    );
}

/// Where the variable may live, how it may be declared, and every kind of use.
/// The golden case `modernize-stringsbuilder-uses` pins the lines; this counts.
#[test]
fn modernize_stringsbuilder_uses() {
    for (path, file, want) in [
        ("uses", "stringsbuilder_uses.go", 22),
        ("rangeuses", "stringsbuilder_uses_range.go", 3),
    ] {
        let pkg = support::typecheck_fixture(
            "modernize",
            &format!("example.com/modernize/{path}"),
            file,
        );
        let messages = support::run_analyzer(modernize(), &pkg);
        let hits = messages
            .iter()
            .filter(|m| m.contains("using string += string in a loop is inefficient"))
            .count();
        assert_eq!(hits, want, "{file}: {messages:?}");
    }
}

/// A `_test.go` file is skipped, since golangci-lint 2.14.0.
///
/// x/tools v0.44 had no such gate — `within(pass, "strings", "runtime")` was
/// all — and guff once skipped test files with no reason recorded, missing
/// beats' `summarizer_test.go:173`. v0.50 skips them on purpose: "suggested
/// fixes may increase verbosity, and performance doesn't matter as much"
/// (go.dev/issue/78613). The fixture still holds two loops that would
/// otherwise be reported, so this fails if the gate goes missing.
#[test]
fn modernize_stringsbuilder_skips_test_files() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/stringsbuildertest",
        "stringsbuilder_test.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.contains("using string += string in a loop is inefficient"))
            .count(),
        0,
        "{messages:?}"
    );
}

#[test]
fn modernize_flags_slicesdelete() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/slicesdelete",
        "slicesdelete.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    let hits: Vec<_> = messages
        .iter()
        .filter(|m| m.contains("Replace append with slices.Delete"))
        .collect();
    assert_eq!(
        hits.len(),
        8,
        "expected exactly 8 slicesdelete hits, got {} {messages:?}",
        hits.len()
    );
}

#[test]
fn modernize_flags_bloop() {
    let pkg = support::typecheck_fixture("modernize", "example.com/modernize/bloop", "bloop.go");
    let messages = support::run_analyzer(modernize(), &pkg);
    let hits: Vec<_> = messages
        .iter()
        .filter(|m| m.contains("b.N can be modernized using b.Loop()"))
        .collect();
    assert_eq!(
        hits.len(),
        4,
        "expected exactly 4 bloop hits (A/C/D/E), got {} {messages:?}",
        hits.len()
    );
}

#[test]
fn modernize_flags_stditerators() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/stditerators",
        "stditerators.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    let struct_hits = messages
        .iter()
        .filter(|m| m.contains("NumFields/Field loop can simplified using Struct.Fields iteration"))
        .count();
    assert_eq!(
        struct_hits, 2,
        "expected 2 Struct hits (C-style + range), got {struct_hits}: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Len/At loop can simplified using Tuple.Variables iteration")),
        "expected a Tuple hit, got {messages:?}"
    );
    // extraUse / plainSlice must not be flagged.
    let total = messages
        .iter()
        .filter(|m| m.contains("loop can simplified using"))
        .count();
    assert_eq!(
        total, 3,
        "expected exactly 3 stditerators hits, got {total}: {messages:?}"
    );
}

#[test]
fn modernize_flags_slicescontains_variants() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/slicescontains",
        "slicescontains.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    assert!(
        messages
            .iter()
            .filter(|m| m.contains("slices.Contains") && !m.contains("ContainsFunc"))
            .count()
            >= 4,
        "expected Contains variants, got {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("slices.ContainsFunc")),
        "expected ContainsFunc, got {messages:?}"
    );
}

#[test]
fn modernize_flags_stringscutprefix_pattern2_and_bytes() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/stringscutprefix",
        "stringscutprefix.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("TrimPrefix can be simplified to CutPrefix")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("TrimSuffix can be simplified to CutSuffix")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .filter(|m| m.contains("HasPrefix + TrimPrefix can be simplified to CutPrefix"))
            .count()
            >= 1,
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("HasSuffix + TrimSuffix can be simplified to CutSuffix")),
        "{messages:?}"
    );
}

/// stringscutprefix pattern 1 walks every call in the *first* statement of the
/// `if` body in preorder, passes over any Trim call of the other kind or with
/// other arguments, and pairs the Has call with the first whose arguments are
/// `astutil.EqualSyntax` — a mismatched Trim is not a reason to stop (lima:
/// the match sat in the `else` of a nested `if`), and `suffix()` equals
/// `suffix()` syntactically. guff took only the first Trim of the Has call's
/// kind, and could not render a zero-argument call for its fix, so both shapes
/// were silent. Ten functions in `stringscutprefix_search.go`, each commented
/// with golangci-lint 2.12.2's answer; the reported lines are pinned.
#[test]
fn modernize_stringscutprefix_searches_the_whole_first_statement() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/stringscutprefixsearch",
        "stringscutprefix_search.go",
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut lines: Vec<i64> = support::run_analyzer_diagnostics(modernize(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("can be simplified to Cut"))
        .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line)
        .collect();
    lines.sort();
    assert_eq!(lines, vec![13, 20, 46, 52, 71, 77]);
}

#[test]
fn modernize_allows_modern_code() {
    let pkg = support::typecheck_fixture("modernize", "example.com/modernize/ok", "ok.go");
    assert!(
        support::run_analyzer(modernize(), &pkg).is_empty(),
        "{:?}",
        support::run_analyzer(modernize(), &pkg)
    );
}

#[test]
fn modernize_flags_obsolete_plusbuild() {
    let pkg = support::typecheck_fixture(
        "modernize",
        "example.com/modernize/plusbuild",
        "plusbuild.go",
    );
    let messages = support::run_analyzer(modernize(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("+build line is no longer needed")),
        "{messages:?}"
    );
}

#[test]
fn modernize_disable_skips_checkers() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::ModernizeOptions;

    let pkg = support::typecheck_fixture("modernize", "example.com/modernize", "bad.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "modernize",
        ModernizeOptions {
            disable: vec!["any".into(), "rangeint".into(), "minmax".into()],
        },
    );
    let messages = support::run_analyzer_with_settings(
        modernize(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("interface{} can be replaced by any")),
        "{messages:?}"
    );
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("for loop can be modernized using range")),
        "{messages:?}"
    );
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("if/else statement can be modernized using min")),
        "{messages:?}"
    );
}

/// `dupArg` has two halves, and guff only had part of one.
///
/// The method half (`$x.Equal($x)`, `.Equals`, `.Compare`, `.Cmp`) was missing
/// altogether — k6 `lib/execution_segment_test.go:34` writes `es.Equal(es)`.
/// The call half was missing eleven names, and compared arguments 0 and 1 for
/// all of them, when `strings.Replace($_, $x, $x, $_)` compares 1 and 2 and
/// `draw.Draw($x, $_, $x, $_, $_)` compares 0 and 2.
///
/// Exact counts, not `any(contains(…))`: every method-form finding carries the
/// same message, so only a count can tell ten from three.
#[test]
fn gocritic_dup_arg_covers_the_method_form_and_every_call_pattern() {
    let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic", "duparg.go");
    let messages = support::run_analyzer(gocritic(), &pkg);
    let method = messages
        .iter()
        .filter(|m| *m == "dupArg: suspicious method call with the same argument and receiver")
        .count();
    assert_eq!(method, 15, "{messages:?}");

    let mut calls: Vec<&str> = messages
        .iter()
        .filter(|m| m.starts_with("dupArg: suspicious duplicated args in "))
        .map(|m| m.trim_start_matches("dupArg: suspicious duplicated args in "))
        .collect();
    calls.sort_unstable();
    assert_eq!(
        calls,
        vec![
            "bytes.LastIndex(b, b)",
            "bytes.Replace(nil, b, b, n)",
            "bytes.ReplaceAll(nil, b, b)",
            "bytes.Split(b, b)",
            "bytes.SplitAfter(b, b)",
            "bytes.SplitAfterN(b, b, n)",
            "bytes.SplitN(b, b, n)",
            "draw.Draw(dst, r, dst, p, draw.Src)",
            "gotypes.Identical(t, t)",
            "gotypes.IdenticalIgnoreTags(t, t)",
            "strings.LastIndex(s, s)",
            "strings.Replace(\"z\", s, s, n)",
            "strings.ReplaceAll(\"z\", s, s)",
            "strings.Split(s, s)",
            "strings.SplitAfter(s, s)",
            "strings.SplitAfterN(s, s, n)",
            "strings.SplitN(s, s, n)",
        ],
        "{messages:?}"
    );
}

/// cluster-api v1.14.0's three gocritic shapes, by position.
///
/// **`dupOption`**: upstream's `isOptionType` starts with
/// `typeInfo.Underlying()`, so a variadic parameter over a *named* func type
/// still qualifies. guff stopped at the `Named` and stayed silent —
/// cluster-api's `func And(filters ...Func) Func` is that shape, while an
/// unnamed `...func(int) bool` element worked all along.
///
/// **`offBy1`**: upstream has four slice forms over `strings.Index` /
/// `bytes.Index`; guff had only the `x[len(x)]` index form.
///
/// **`badCond`**: `x == a && x == b` also requires both right-hand sides to be
/// side-effect free, and `typep.SideEffectFree` counts a call only when it is a
/// type conversion — so `i == len(v) && i == len(o)` is *not* reported. guff
/// omitted that condition and reported it alone.
///
/// Every line measured against golangci-lint 2.12.2.
#[test]
fn gocritic_cluster_api_dup_option_off_by1_and_bad_cond() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::GocriticOptions;

    // `typecheck_fixture` collects every stub under `testdata/gocritic/stub`,
    // which is where `example.com/gocritic/opts` lives alongside `strings`.
    let pkg = support::typecheck_fixture(
        "gocritic",
        "example.com/gocritic/clusterapi",
        "clusterapi.go",
    );
    // `dupOption` is tagged experimental, so it is off by default. cluster-api
    // turns on diagnostic/experimental/performance; the first two are what
    // these three checks need.
    let mut bag = SettingsBag::new();
    bag.insert(
        "gocritic",
        GocriticOptions {
            enabled_tags: vec!["diagnostic".into(), "experimental".into()],
            ..GocriticOptions::default()
        },
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, String)> = support::run_analyzer_diagnostics_with_settings(
        gocritic(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    )
        .into_iter()
        .filter(|d| {
            d.message.starts_with("dupOption:")
                || d.message.starts_with("offBy1:")
                || d.message.starts_with("badCond:")
        })
        .map(|d| {
            let pos = fset.position(guff::position::Pos(d.pos as i64));
            (pos.line, d.message.clone())
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            // opts.And(trueFilter, trueFilter) — named element type
            (16, "dupOption: function argument `trueFilter` is duplicated".to_string()),
            // localAnd(f, f) — unnamed element type, the control
            (19, "dupOption: function argument `f` is duplicated".to_string()),
            // segment[:strings.Index(segment, delim)]
            (
                37,
                "offBy1: Index() can return -1; maybe you wanted to do Index()+1".to_string()
            ),
            // segment[strings.Index(segment, delim):]
            (
                41,
                "offBy1: Index() can return -1; maybe you wanted to do Index()+1".to_string()
            ),
            // i == a && i == b — plain identifiers are side-effect free
            (61, "badCond: `i == a && i == b` condition is suspicious".to_string()),
            // i == int(a) && i == int(b) — a conversion is side-effect free
            (
                69,
                "badCond: `i == int(a) && i == int(b)` condition is suspicious".to_string()
            ),
        ],
        "the len() badCond, the differing-subject slice and the three non-option \
         variadic calls must all stay silent"
    );
}

/// cometbft v0.40.0's two gocritic shapes, by position.
///
/// **`dupBranchBody`**: upstream compares branch bodies with `astequal.Stmt`,
/// so a `go`/`defer` statement's arguments count. guff rendered both forms as
/// `go f(...);`, eliding every argument, and called two branches identical
/// when only the arguments differed.
///
/// **`ifElseChain`**: `countIfelseLen` gives up on an `if` carrying an init
/// statement, but marks the chain visited only *as it walks* — so giving up at
/// the head leaves the rest unvisited and the walker counts again from the
/// first `else if`. guff marked the whole chain up front, so a head with an
/// init swallowed it and reported nothing at all.
///
/// Positions matter here: the init-statement chain is reported at its first
/// `else if`, not at the `if`. Both were measured against golangci-lint
/// 2.12.2.
#[test]
fn gocritic_cometbft_dup_branch_args_and_if_else_chain_with_init() {
    let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic", "cometbft.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, String)> = support::run_analyzer_diagnostics(gocritic(), &pkg)
        .into_iter()
        .filter(|d| {
            d.message.starts_with("dupBranchBody:") || d.message.starts_with("ifElseChain:")
        })
        .map(|d| {
            let pos = fset.position(guff::position::Pos(d.pos as i64));
            (pos.line, d.message.clone())
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            // `if n < 4` — the branch pair that really is duplicated
            (
                31,
                "dupBranchBody: both branches in if statement have same body".to_string()
            ),
            // `} else if n == 1 {` — the init-statement chain reports here,
            // not at the `if` that carries the init
            (
                48,
                "ifElseChain: rewrite if-else to switch statement".to_string()
            ),
            // `if a {` — the control chain, reported at its head
            (
                59,
                "ifElseChain: rewrite if-else to switch statement".to_string()
            ),
        ],
        "the two go/defer branch pairs with differing arguments must stay silent, \
         and the init-statement chain must report at its first `else if`"
    );
}

/// `exitAfterDefer` walks the function body **generically** — upstream is
/// `astutil.Apply`, not a switch over statement kinds. guff enumerated the
/// kinds it recursed into and so missed every construct nobody had added:
/// `select`, type switches, labelled statements and `go`. Measured against
/// golangci-lint 2.12.2, guff found 1 of 4. celestia-node's shrex peer manager
/// is a `log.Fatal` inside a `select` inside a `for`, under two defers.
///
/// Six shapes fire and six must not, and the silent half is the point: a
/// traversal that simply visited everything would report the function literal,
/// the `else` branch, `defer os.Exit(…)` (allowed by go-critic #995), the call
/// that precedes its defer, and `log.Panic`, which is not one of the four
/// names.
#[test]
fn gocritic_exit_after_defer_walks_every_construct() {
    let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic", "exitafterdefer.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, String)> = support::run_analyzer_diagnostics(gocritic(), &pkg)
        .into_iter()
        .filter(|d| d.message.starts_with("exitAfterDefer:"))
        .map(|d| {
            (
                fset.position(guff::position::Pos(d.pos as i64)).line,
                d.message,
            )
        })
        .collect();
    got.sort();
    let fatal = |line: i64| {
        (
            line,
            "exitAfterDefer: log.Fatal will exit, and `defer log.Println(\"bye\")` will not run"
                .to_string(),
        )
    };
    assert_eq!(
        got,
        vec![
            fatal(24), // inside a `select`, inside a `for`
            fatal(36), // inside an `if` — the one shape guff already had
            fatal(44), // inside a type switch
            fatal(54), // inside a labelled `for`
            fatal(61), // inside a `go` statement
            (
                67,
                "exitAfterDefer: os.Exit will exit, and `defer log.Println(\"bye\")` will not run"
                    .to_string()
            ), // inside a `range` body
        ],
        "{got:?}"
    );
}

#[test]
fn gocritic_flags_common_patterns() {
    let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic", "bad.go");
    let messages = support::run_analyzer(gocritic(), &pkg);
    let expect = [
        "else if cond",
        "rewrite switch statement to if",
        "default` case as first or as last",
        "switch true",
        "always true",
        "always false",
        "can be len(",
        "could simplify",
        "*new(bool)",
        "append result not assigned",
        "is duplicated",
        "should not be capitalized",
        "exitAfterDefer: log.Fatal will exit, and `defer os.Remove(name)` will not run",
        "rewrite if-else to switch",
        "can re-write as",
        "flagDeref: immediate deref in *flag.Bool(\"b\", false, \"docs\")",
        "no-op append",
        "suspicious Join",
        "probably meant -1",
        "x++",
        "x *=",
        "dupArg: suspicious duplicated args in strings.Contains(a, a)",
        "both branches in if statement have same body",
        "identical LHS and RHS",
        "contains whitespace",
        "suspicious whitespace",
        "always panics",
        "type switch with assignment",
        "in loop; probably meant",
        "condition is suspicious",
        "replace `",
        "MustCompile",
        "wrapperFunc: use strings.Split method in `strings.SplitN(s, \",\", -1)`",
        "arguments order looks reversed",
        "must go before the",
        "Code generated .* DO NOT EDIT",
        "put a space between",
        "Deprecated: ` (note the casing)",
        "from/to types are identical",
    ];
    for needle in expect {
        assert!(
            messages.iter().any(|m| m.contains(needle)),
            "missing `{needle}` in {messages:?}"
        );
    }
}

#[test]
fn gocritic_allows_clean_code() {
    let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic/ok", "ok.go");
    let messages = support::run_analyzer(gocritic(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn gocritic_disabled_checks_are_skipped() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::GocriticOptions;

    let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic", "bad.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "gocritic",
        GocriticOptions {
            enable_all: true,
            disabled_checks: vec![
                "appendAssign".into(),
                "ifElseChain".into(),
                "underef".into(),
            ],
            ..GocriticOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        gocritic(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("append result not assigned")),
        "{messages:?}"
    );
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("rewrite if-else to switch")),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("else if cond")),
        "{messages:?}"
    );
}

#[test]
fn gocritic_disabled_tags_style_skips_if_else_chain() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::GocriticOptions;

    let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic", "bad.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "gocritic",
        GocriticOptions {
            disabled_tags: vec!["style".into()],
            ..GocriticOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        gocritic(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("rewrite if-else to switch")),
        "ifElseChain is style-tagged; disabled-tags:style must suppress it: {messages:?}"
    );
    // Diagnostic-tagged checks remain on.
    assert!(
        messages
            .iter()
            .any(|m| m.contains("append result not assigned")),
        "{messages:?}"
    );
}

/// Which doc comments `deprecatedComment` is shown, and what each malformed
/// notice is called.
///
/// The checker is `astwalk.WalkerForDocComment`, whose file walk starts at
/// `f.Decls` and reaches a `GenDecl`'s doc *and* every spec inside it, plus
/// every `Field` under a `TypeSpec`'s type. guff walked only the outermost two
/// and additionally visited the *package* doc, which upstream never reaches —
/// six `Deprecated: ` notices on Tekton pipeline's grouped constants and struct
/// fields went unreported, and a `//nolint:gocritic` covering a seventh was
/// called unused.
///
/// Asserted as `(line, message)` pairs. Four of the five messages this checker
/// can produce had no fixture at all before this one, and one of them was
/// wrong: `warnPattern` says ``the proper format is `Deprecated: <text>` ``,
/// not ``the proper format is `Deprecated: ` ``. Measured against
/// golangci-lint 2.12.2 (go-critic v0.14.3).
#[test]
fn gocritic_deprecated_comment_sees_every_declaration_doc() {
    let pkg = support::typecheck_fixture(
        "gocritic",
        "example.com/gocritic/deprecated",
        "deprecated.go",
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let paragraph = "deprecatedComment: `Deprecated: ` notices should be in a dedicated paragraph, separated from the rest";
    let pattern = "deprecatedComment: the proper format is `Deprecated: <text>`";
    let casing = "deprecatedComment: use `Deprecated: ` (note the casing) instead of `DEPRECATED: `";
    let mut got: Vec<(i64, String)> = support::run_analyzer_diagnostics(gocritic(), &pkg)
        .into_iter()
        .map(|d| {
            (
                fset.position(guff::position::Pos(d.pos as i64)).line,
                d.message,
            )
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            // an ImportSpec doc, then a GenDecl doc — and the GenDecl one is
            // reported once, though guff's parser hangs it on the lone
            // ValueSpec as well
            (19, paragraph.into()),
            (26, paragraph.into()),
            // a spec inside `const (…)` and one inside `type (…)`
            (31, paragraph.into()),
            (37, paragraph.into()),
            // struct fields, including one nested two types deep…
            (43, paragraph.into()),
            (46, pattern.into()),
            (53, paragraph.into()),
            // …and an interface method
            (60, paragraph.into()),
            // a previous line shorter than the prefix still counts as text
            (73, paragraph.into()),
            // the five messages, one declaration each
            (97, casing.into()),
            (100, "deprecatedComment: use `:` instead of `,` in `Deprecated, `".into()),
            (103, "deprecatedComment: typo in `Deprecatd`; should be `Deprecated`".into()),
            (106, pattern.into()),
            (109, pattern.into()),
            (112, pattern.into()),
            (115, pattern.into()),
            (118, pattern.into()),
            (121, pattern.into()),
            (124, pattern.into()),
            // two problems in one comment: the walk returns after the first
            (128, casing.into()),
        ],
        "deprecatedComment findings"
    );
}

/// ptrToRefParam ignores everything spelled through an alias: `isRefType` has
/// no `*types.Alias` arm and the parameter's `(*types.Pointer)` assertion does
/// not look through one either, so `*any` (trivy), `*MapAlias`, an alias of a
/// named interface and an alias of a pointer type are all silent, while
/// `*interface{}`, `*error`, `*map`, `*NamedIface` and `*chan` report. Twelve
/// shapes, five reports, pinned by (line, column).
#[test]
fn gocritic_ptr_to_ref_param_does_not_look_through_aliases() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::GocriticOptions;

    let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic/ptrtoref", "ptrtoref.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut bag = SettingsBag::new();
    bag.insert(
        "gocritic",
        GocriticOptions {
            enabled_checks: vec!["ptrToRefParam".into()],
            ..GocriticOptions::default()
        },
    );
    let mut got: Vec<(i64, i64)> = support::run_analyzer_diagnostics_with_settings(
        gocritic(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    )
    .into_iter()
    .filter(|d| d.message.contains("non-pointer type"))
    .map(|d| {
        let p = fset.position(guff::position::Pos(d.pos as i64));
        (p.line, p.column)
    })
    .collect();
    got.sort();
    assert_eq!(got, vec![(18, 20), (19, 15), (20, 13), (24, 21), (26, 14)]);
}

#[test]
fn gocritic_enable_all_extras() {
    // Counts over `extras.go` alone (the golden case also reads bad.go and
    // testfuncs.go, so its numbers are larger).
    const PSW: usize = 6;
    const PFP: usize = 4;
    const RSPRINT: usize = 3;
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::GocriticOptions;

    let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic/extras", "extras.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "gocritic",
        GocriticOptions {
            enable_all: true,
            ..GocriticOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        gocritic(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    let expect = [
        "replace `len(s)",
        "replace empty case containing only fallthrough",
        "empty var() block",
        "empty const() block",
        "empty type() block",
        "use new octal literal style, 0o755",
        "returned expr is always nil",
        "consider to change order in expression to p == nil",
        "consider to change order in expression to *p == 10",
        "can rewrite as `defer fmt.Println",
        "consider to move `sideEffectExtra()` before if",
        "shadowing of predeclared identifier: len",
        "shadowing of predeclared identifier: complex64",
        "package is imported 2 times under different aliases",
        "remove commented-out \"os\" import",
        "func(a int, b int) could be replaced with func(a, b int)",
        "\"dir/\" contains a path separator",
        "append all `ns` data while range it",
        "nil check may not be enough, check for len",
        "function argument `withWidth(w)` is duplicated",
        "consider to change `methodFoo.bar` to `f.bar`",
        "copy of xs (512 bytes) can be avoided with &xs",
        "'.com' should probably be '\\.com'",
        "^ applied only to",
        "is duplicated",
        "`\\w` intersects with `_`",
        "cmp func must use xs slice in comparison",
        "use db.Exec() if returned result is not needed",
        "ignoring Query() rows result may lead to a connection leak",
        "rewrite if-else to type switch statement",
        "truncation in comparison",
        "definition of type 'typeDefFirstRecv'",
        "Possible resource leak, 'defer' is called in the 'for' loop",
        "prefer 0x over 0X",
        "don't mix hex literal letter digits casing",
        "invert if cond, replace body with `continue`",
        "may want to add detail/assignee to this TODO/FIXME/BUG comment",
        "silencing go lint doc-comment warnings is unadvised",
        "block doesn't have definitions, can be simply deleted",
        "re-assignment to `err` can be replaced with",
        "http.NoBody should be preferred",
        "utf8.DecodeRuneInString",
        "consider writing single byte rune '\\n' with w.WriteByte('\\n')",
        "bytes.Index(",
        "stringXbytes: can simplify `[]byte(s)` to `s`",
        "stringXbytes: suggestion: len(b) == 0",
        "stringXbytes: suggestion: len(b)",
        "filepath.Join(",
        "stringsCompare: suggestion: a == b",
        "avoid bytes.Repeat",
        "suspicious sort.StringSlice usage",
        "rewrite as for-range so compiler can recognize",
        "preferFprint: fmt.Fprint(w, x) should be preferred to the w.Write([]byte(fmt.Sprint(x)))",
        "preferFprint: suggestion: fmt.Fprintf(w, \"%d\", x)",
        "preferFprint: suggestion: fmt.Fprintln(w, x)",
        "preferStringWriter: w.WriteString(s) should be preferred to the w.Write([]byte(s))",
        "use m.LoadAndDelete to perform load+delete",
        "use errors.New(msg) or fmt.Errorf",
        "use errors.New(f()) or fmt.Errorf",
        "stringConcatSimplify: suggestion: x + y",
        "stringConcatSimplify: suggestion: x + y + z",
        "stringConcatSimplify: suggestion: x + glue + y",
        "sync.OnceFunc(f) result is not used",
        "consider to assign sync.OnceFunc(f) to a variable",
        "consider replacing with strings.EqualFold(x, y)",
        "consider replacing with !strings.EqualFold(x, y)",
        "consider replacing with bytes.EqualFold(xb, yb)",
        "use %q instead of \"%s\" for quoted strings",
        "use t.UnixMilli() instead of",
        "use tp.UnixMicro() instead of",
        "can combine chain of 2 appends into one",
        "defer appendCombineExtra() is placed just before return",
        "s is already string",
        "use w.String() instead",
        "could simplify [](func()) to []func()",
        "shadow of imported package 'filepath'",
        "consider giving a name to these results",
        "include an explanation for nolint directive",
        "is heavy (",
        "each iteration copies",
        "consider `m' to be of non-pointer type",
        "consider `ch' to be of non-pointer type",
        "function has more than 5 results",
        "may want to evaluate evalOrderMutate(&x) before the return statement",
        "label label1 is redundant",
        "change `continue outer` to `break`",
        "Possibly return is missed after the http.Error call",
        "may want to remove commented-out code",
        "don't embed sync.Mutex",
        "don't embed *sync.RWMutex",
        "defer is missing, mutex is unlocked immediately",
        "suspicious unlock, maybe Unlock was intended?",
        "suspicious unlock, maybe RUnlock was intended?",
        "maybe defer rw.Unlock() was intended?",
        "maybe defer rw.RUnlock() was intended?",
        "suspicious reassignment of error from another package",
        "err error is unchecked, maybe intended to check it instead of err2",
        "can simplify `!!x` to `x`",
        "can simplify `!(a >= b)` to `a < b`",
        "can simplify `!x == !y` to `x == y`",
        "can simplify `a > b || a == b` to `a >= b`",
        "can simplify `a < b+1` to `a <= b`",
        "can simplify `a+1 > b` to `a >= b`",
        "can simplify `a >= b+1` to `a > b`",
        "can simplify `!(a >= b+1)` to `a <= b`",
        "can simplify `a > 10 && a < 12` to `a == 11`",
        "can simplify `a < 11 || a > 11` to `a != 11`",
        "can re-write `[0-9]+` as `\\d+`",
        "can re-write `(?:a|b|c)` as `[abc]`",
        "can re-write `foo|fo` as `foo?`",
        "can re-write `axx*y` as `ax+y`",
    ];
    for needle in expect {
        assert!(
            messages.iter().any(|m| m.contains(needle)),
            "missing `{needle}` in {messages:?}"
        );
    }
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.contains("consider writing single byte rune"))
            .count(),
        1,
        "{messages:?}"
    );
    // `unnamedResult` reads its type names off `types.Type`, where every
    // unnamed type answers the empty string — so `(bool, []string)` is two
    // results with *the same* name and does want naming. Reading them off the
    // syntax made those two look different, and four of the twenty measured
    // shapes went unreported: `(bool, []string)`, `([]byte, bool, error)`,
    // `(int, string)`, `(int, string, error)`. fiber carries ten
    // `//nolint:gocritic // unnamedResult` directives on exactly that family.
    //
    // Thirteen: the ten shapes the fixture now says report, plus
    // `unnamedResultExtra`, `tooManyResultsExtra` and `evalOrderExtra`, which
    // are `(float64, float64)` and `(int, int)` shapes of their own.
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.contains("consider giving a name to these results"))
            .count(),
        13,
        "unnamedResult shapes: {messages:?}"
    );
    // `Type.Implements` is `types.Implements`: the method set of the type as
    // written. A `WriteString` or `String` with a pointer receiver is not in
    // the value type's method set, so only the pointer forms report. Counting
    // is the whole test — the value forms are silent, and an `any(contains(…))`
    // over these three messages was already true of the pointer forms.
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.contains("should be preferred to the") && m.contains("WriteString"))
            .count(),
        PSW,
        "preferStringWriter: {messages:?}"
    );
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.contains("preferFprint") || m.contains("fmt.Fprint"))
            .count(),
        PFP,
        "preferFprint: {messages:?}"
    );
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.contains("instead") && m.contains(".String()"))
            .count(),
        RSPRINT,
        "redundantSprint: {messages:?}"
    );
}

#[test]
/// `rangeValCopy` / `rangeExprCopy` take `skipTestFuncs`, default **true**, and
/// are the only two checkers that do. `isUnitTestFunc` is name + signature
/// (`Test` prefix, one `*testing.T`, no results), never the file name — so a
/// benchmark, a `Test…` with a result, and a plain helper are all still
/// reported. k9s had three of these in `internal/render/*_test.go`; the same
/// bytes go through golangci-lint in `compat/golden/cases/gocritic`.
#[test]
fn gocritic_range_copy_skips_unit_test_funcs() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::GocriticOptions;

    let pkg = support::typecheck_fixture(
        "gocritic",
        "example.com/gocritic/testfuncs",
        "testfuncs.go",
    );
    let mut bag = SettingsBag::new();
    bag.insert(
        "gocritic",
        GocriticOptions {
            enable_all: true,
            ..GocriticOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        gocritic(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    // Exact counts, because the whole point is what is *absent*. Measured
    // against golangci-lint 2.12.2 in compat/golden/cases/gocritic: six
    // rangeValCopy sites, of which the two inside TestRangeValCopySkipped
    // (its body and its `t.Run` closure, pruned with the parent) go
    // unreported; two rangeExprCopy sites, one of them pruned.
    let val_copies = messages
        .iter()
        .filter(|m| m.contains("each iteration copies"))
        .count();
    let expr_copies = messages
        .iter()
        .filter(|m| m.contains("can be avoided with &"))
        .count();
    assert_eq!(
        val_copies, 4,
        "rangeValCopy should skip the two sites in the unit test func: {messages:?}"
    );
    assert_eq!(
        expr_copies, 1,
        "rangeExprCopy should skip the site in the unit test func: {messages:?}"
    );
}

#[test]
fn gocritic_extras_off_by_default() {
    let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic/extras", "extras.go");
    let messages = support::run_analyzer(gocritic(), &pkg);
    assert!(
        !messages.iter().any(|m| {
            m.contains("empty var() block")
                || m.contains("octal literal")
                || m.contains("yoda")
                || m.contains("always nil")
                || m.contains("can rewrite as `defer")
                || m.contains("before if")
                || m.contains("shadowing of predeclared")
                || m.contains("imported 2 times")
                || m.contains("commented-out")
                || m.contains("could be replaced with func(a, b int)")
                || m.contains("path separator")
                || m.contains("append all")
                || m.contains("nil check may not be enough")
                || m.contains("is duplicated")
                || m.contains("consider to change `methodFoo")
                || m.contains("can be avoided with &")
                || m.contains("should probably be")
                || m.contains("applied only to")
                || m.contains("intersects with")
                || m.contains("must use xs slice")
                || m.contains("use db.Exec()")
                || m.contains("connection leak")
                || m.contains("type switch statement")
                || m.contains("truncation in comparison")
                || m.contains("definition of type")
                || m.contains("Possible resource leak")
                || m.contains("prefer 0x over 0X")
                || m.contains("don't mix hex literal")
                || m.contains("invert if cond")
                || m.contains("detail/assignee")
                || m.contains("doc-comment warnings")
                || m.contains("block doesn't have definitions")
                || m.contains("re-assignment to")
                || m.contains("http.NoBody")
                || m.contains("DecodeRuneInString")
                || m.contains("bytes.Index(")
                || m.contains("can simplify `[]byte")
                || m.contains("filepath.Join(")
                || m.contains("strings.Compare")
                || m.contains("bytes.Repeat")
                || m.contains("sort.StringSlice")
                || m.contains("for-range so compiler")
                || m.contains("should be preferred")
                || m.contains("LoadAndDelete")
                || m.contains("errors.New")
                || m.contains("strings.Join")
                || m.contains("sync.OnceFunc")
                || m.contains("EqualFold")
                || m.contains("EqualFold")
                || m.contains("%q instead")
                || m.contains("%#q instead")
                || m.contains("UnixMilli")
                || m.contains("UnixMicro")
                || m.contains("combine chain of")
                || m.contains("just before return")
                || m.contains("already string")
                || m.contains(".String() instead")
                || m.contains("could simplify [](func())")
                || m.contains("shadow of imported")
                || m.contains("giving a name to these results")
                || m.contains("explanation for nolint")
                || m.contains("is heavy (")
                || m.contains("each iteration copies")
                || m.contains("non-pointer type")
                || m.contains("more than 5 results")
                || m.contains("before the return statement")
                || m.contains("label label1 is redundant")
                || m.contains("continue outer")
                || m.contains("return is missed after the http.Error")
                || m.contains("don't embed sync.Mutex")
                || m.contains("don't embed *sync.RWMutex")
        }),
        "extras should be off by default: {messages:?}"
    );
}

#[test]
fn noinlineerr_flags_inline_error_handling() {
    let pkg = support::typecheck_fixture("noinlineerr", "example.com/noinlineerr", "bad.go");
    let messages = support::run_analyzer(noinlineerr(), &pkg);
    assert_eq!(
        messages.len(),
        3,
        "expected exactly 3 inline-error reports: {messages:?}"
    );
    assert!(
        messages
            .iter()
            .all(|m| m.contains("avoid inline error handling")),
        "{messages:?}"
    );
}

#[test]
fn noinlineerr_allows_plain_assignment() {
    let pkg = support::typecheck_fixture("noinlineerr", "example.com/noinlineerr/ok", "ok.go");
    let messages = support::run_analyzer(noinlineerr(), &pkg);
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn testableexamples_flags_missing_output() {
    let pkg = support::typecheck_fixture(
        "testableexamples",
        "example.com/testableexamples",
        "bad_test.go",
    );
    let messages = support::run_analyzer(testableexamples(), &pkg);
    assert_eq!(
        messages.len(),
        1,
        "expected exactly 1 missing-output report: {messages:?}"
    );
    assert!(
        messages[0].contains("missing output for example"),
        "{messages:?}"
    );
}

#[test]
fn testableexamples_allows_examples_with_output() {
    let pkg = support::typecheck_fixture(
        "testableexamples",
        "example.com/testableexamples/ok",
        "ok_test.go",
    );
    let messages = support::run_analyzer(testableexamples(), &pkg);
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn testableexamples_flags_whole_file_example_without_output() {
    let pkg = support::typecheck_fixture(
        "testableexamples/whole_bad",
        "example.com/testableexamples/whole_bad",
        "whole_bad_test.go",
    );
    let messages = support::run_analyzer(testableexamples(), &pkg);
    assert_eq!(
        messages.len(),
        1,
        "expected whole-file missing output: {messages:?}"
    );
    assert!(
        messages[0].contains("missing output for example"),
        "{messages:?}"
    );
}

#[test]
fn funcorder_flags_default_violations() {
    let pkg = support::typecheck_fixture("funcorder", "example.com/funcorder", "bad.go");
    let messages = support::run_analyzer(funcorder(), &pkg);
    assert_eq!(messages.len(), 3, "{messages:?}");
    assert!(
        messages.iter().any(|m| m
            == "constructor \"NewOther\" for struct \"Other\" should be placed after the struct declaration"),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m
            == "unexported method \"lenName\" for struct \"Other\" should be placed after the exported method \"GetName\""),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m
            == "constructor \"NewThird\" for struct \"Third\" should be placed before struct method \"Do\""),
        "{messages:?}"
    );
}

/// funcorder v0.6.1 (golangci-lint 2.16.0): bare `New`/`Must` are
/// constructors (`>=` on the name length). Same set as the
/// `funcorder-bare-ctor` golden case.
#[test]
fn funcorder_bare_new_and_must_are_constructors() {
    let pkg =
        support::typecheck_fixture("funcorder", "example.com/funcorder/bare", "bare/bare.go");
    let mut messages = support::run_analyzer(funcorder(), &pkg);
    messages.sort();
    assert_eq!(
        messages,
        vec![
            "constructor \"Must\" for struct \"Bar\" should be placed after the struct declaration",
            "constructor \"Mustard\" for struct \"Bar\" should be placed after the struct declaration",
            "constructor \"New\" for struct \"Foo\" should be placed after the struct declaration",
            "constructor \"NewBaz\" for struct \"Baz\" should be placed before struct method \"Do\"",
            "constructor \"NewFoo\" for struct \"Foo\" should be placed after the struct declaration",
        ],
    );
    // Bare `New`/`Must` returning a non-struct (`int`, `[]Foo`): nothing.
    let pkg = support::typecheck_fixture(
        "funcorder",
        "example.com/funcorder/barenonstruct",
        "barenonstruct/nonstruct.go",
    );
    assert_eq!(support::run_analyzer(funcorder(), &pkg), Vec::<String>::new());
}

#[test]
fn funcorder_allows_correct_order() {
    let pkg = support::typecheck_fixture("funcorder", "example.com/funcorder/ok", "ok.go");
    assert!(support::run_analyzer(funcorder(), &pkg).is_empty());
}

#[test]
fn funcorder_alphabetical_is_opt_in() {
    use guff_style::FuncorderOptions;

    let pkg = support::typecheck_fixture(
        "funcorder",
        "example.com/funcorder/alpha",
        "alphabetical.go",
    );

    // Default settings: alphabetical off → no diagnostics.
    assert!(
        support::run_analyzer(funcorder(), &pkg).is_empty(),
        "alphabetical should be off by default"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "funcorder",
        FuncorderOptions {
            alphabetical: true,
            ..FuncorderOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        funcorder(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert_eq!(messages.len(), 3, "{messages:?}");
    assert!(
        messages.iter().any(|m| m
            == "constructor \"NewAS\" for struct \"S\" should be placed before constructor \"NewBS\""),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m
            == "method \"GoodAfternoon\" for struct \"S\" should be placed before method \"GoodMorning\""),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m
            == "method \"bye\" for struct \"S\" should be placed before method \"hello\""),
        "{messages:?}"
    );
}

#[test]
fn funcorder_function_check_is_opt_in() {
    use guff_style::FuncorderOptions;

    let pkg =
        support::typecheck_fixture("funcorder", "example.com/funcorder/func", "function.go");

    // Default settings: function off → no diagnostics.
    assert!(
        support::run_analyzer(funcorder(), &pkg).is_empty(),
        "function check should be off by default"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "funcorder",
        FuncorderOptions {
            function: true,
            ..FuncorderOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        funcorder(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(
        messages[0],
        "unexported function \"helper\" should be placed after the exported function \"PublicFunc\""
    );
}

#[test]
fn varnamelen_flags_short_names_with_long_scope() {
    let pkg = support::typecheck_fixture("varnamelen", "example.com/varnamelen", "bad.go");
    let messages = support::run_analyzer(varnamelen(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("variable name 'x' is too short")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("variable name 'y' is too short")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("parameter name 'z' is too short")),
        "{messages:?}"
    );
}

#[test]
fn varnamelen_allows_short_distance_and_long_names() {
    let pkg = support::typecheck_fixture("varnamelen", "example.com/varnamelen/ok", "ok.go");
    let messages = support::run_analyzer(varnamelen(), &pkg);
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn varnamelen_respects_ignore_names() {
    use guff_style::VarnamelenOptions;

    let pkg =
        support::typecheck_fixture("varnamelen", "example.com/varnamelen/settings", "settings.go");

    let default_msgs = support::run_analyzer(varnamelen(), &pkg);
    assert!(
        default_msgs
            .iter()
            .any(|m| m.contains("variable name 'x' is too short")),
        "{default_msgs:?}"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "varnamelen",
        VarnamelenOptions {
            ignore_names: vec!["x".into()],
            ..VarnamelenOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        varnamelen(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(messages.is_empty(), "{messages:?}");
}

/// An interface method belongs to the type that *implements* the interface.
///
/// Upstream skips a method only when the receiver's own named type is known to
/// implement an interface that requires it. guff also silenced any method whose
/// name and signature matched an interface declared in the package, whoever
/// implemented it — a rule upstream has no counterpart for, and the reason
/// syncthing's `(*stateTracker).getState` went unreported: the interface is
/// implemented by a `folder` that *embeds* the tracker.
#[test]
fn unparam_asks_whether_this_type_implements_the_interface() {
    let pkg =
        support::typecheck_fixture("unparam", "example.com/unparam/ifacename", "ifacename.go");
    let messages = support::run_analyzer(unparam(), &pkg);
    // Counted: two near-identical methods, and only the one whose own type is
    // not asserted to implement the interface is reported.
    assert_eq!(
        messages,
        vec!["(*tracker).getState - result changed is never used".to_string()],
        "{messages:?}"
    );
}

/// A parameter used only in the body of a `range` over a type-parameter value
/// is used (opentofu's `equalSlicesIgnoreOrder`), and one the body does not
/// mention is not.
#[test]
fn unparam_sees_uses_in_a_range_over_a_type_parameter() {
    let path = "example.com/unparam/typeparamrange";
    let pkg = support::typecheck_fixture("unparam", path, "typeparamrange.go");
    let messages = support::run_analyzer(unparam(), &pkg);
    assert_eq!(messages, vec!["count - match is unused".to_string()]);
}

/// "always receives" over call sites that spell the same constant two ways.
///
/// go/ssa's `NewConst` normalizes a zero value, so the constant for `var s
/// string` carries `""` and compares equal to a written `""`. A zero constant
/// that keeps "no value" disagrees with the literal and the parameter goes
/// unreported — authelia's `runCryptoPairGenerate` has four call sites writing
/// `""` and one passing a `var privateKeyLegacyPath string` straight down.
#[test]
fn unparam_sees_a_zero_variable_and_a_written_zero_as_one_constant() {
    let pkg = support::typecheck_fixture("unparam", "example.com/unparam/zeroconst", "zeroconst.go");
    let messages = support::run_analyzer(unparam(), &pkg);
    let mut got: Vec<&str> = messages.iter().map(|m| m.as_str()).collect();
    got.sort_unstable();
    // Counted: five functions, four of them findings. Without the
    // normalization the three mixed-spelling ones answer nothing.
    assert_eq!(
        got,
        vec![
            "mixedBool - on always receives false",
            "mixedInt - n always receives 0",
            "mixedString - legacyPath always receives \"\"",
            "nilPointer - p always receives nil",
        ],
        "{messages:?}"
    );
}

/// Call sites inside a package-level variable initialiser count too.
///
/// Upstream collects them with `ssautil.AllFunctions`, which reaches the
/// synthesized package `init` and the `func` literals under it. guff read
/// `src_funcs_with_methods()`, a list built from *named* functions, so every
/// call written inside `var _ = ...` was invisible — and because
/// `alwaysReceivedConst` gives up below four call sites, the miss was silent.
///
/// podman v6.1.0 is the case: its machine e2e suite is
/// `var _ = Describe("...", func() { It("...", func() { ... }) })` with eight
/// `setTimeout(time.Minute * 10)` calls inside. What surfaced was not a
/// missing unparam finding but a nolintlint one, `//nolint: unparam` reported
/// as unused.
///
/// `outsideInit` is the control: the same method with the same four call
/// sites, written in an ordinary function, which guff already reported.
#[test]
fn unparam_counts_call_sites_in_a_package_var_initialiser() {
    let pkg = support::typecheck_fixture("unparam", "example.com/unparam/varinit", "varinit.go");
    let messages = support::run_analyzer(unparam(), &pkg);
    let mut got: Vec<&str> = messages.iter().map(|m| m.as_str()).collect();
    got.sort_unstable();
    assert_eq!(
        got,
        vec![
            "(*builder).insideInit - timeout always receives 600",
            "(*builder).outsideInit - timeout always receives 600",
        ],
        "{messages:?}"
    );
}

/// `always receives` on func literals: upstream's `checkFunc` runs
/// `alwaysReceivedConst` over a literal just as over a declared function,
/// with the literal's call sites found through `findFunction` (a local, a
/// closure, a captured variable, `defer`/`go`). guff passed no constants for
/// a literal, so every one of these was silent (caddy's
/// `newAdminHandler$2`).
///
/// The controls stay silent upstream too: three calls, one differing
/// constant, a filled variadic tail, an escaping literal, immediately called
/// literals (one site each), a reassigned variable, and a literal inside an
/// exported function or method (`Exported$1`, `Run$1` — `ast.IsExported` of
/// go/ssa's name).
///
/// A literal written after a call that never returns is still built upstream
/// (`AnonFuncs`), and the calls in its body are call sites: `deadLit$1$1` and
/// `deadHelper` are reported, and `deadVaried`'s one non-constant call there
/// keeps it silent. Pinned against golangci-lint 2.16.0 by
/// `compat/golden/cases/unparam-literals`.
#[test]
fn unparam_reports_constants_always_passed_to_func_literals() {
    let pkg =
        support::typecheck_fixture("unparam", "example.com/unparam/literals", "literals/lits.go");
    let messages = support::run_analyzer(unparam(), &pkg);
    let mut got: Vec<&str> = messages.iter().map(|m| m.as_str()).collect();
    got.sort_unstable();
    assert_eq!(
        got,
        vec![
            "(T).run$1 - a always receives 1",
            "captured$1 - a always receives 9",
            "closure$1 - a always receives 3",
            "deadHelper - a always receives 6",
            "deadLit$1$1 - a always receives 4",
            "deadVariedCaller - x is unused",
            "deferAndGo$1 - a always receives 7",
            "fourSame$1 - a always receives 1",
            "init$1$1 - a always receives 1",
            "nested$1$1 - a always receives 2",
            "otherConsts$1 - p always receives nil",
            "otherConsts$1 - s always receives \"x\"",
            "otherConsts$1 - v always receives 1",
            "shadow - a is unused",
            "shadow$1 - a always receives 5",
            "spelledOneWay$1 - a always receives one (1)",
            "spelledTwoWays$1 - a always receives 1",
            "unusedConst$1 - a always receives 1",
            "variadicNil$1 - rest always receives nil",
            "withResult$1 - a always receives 1",
            "withResult$1 - result 0 (error) is always nil",
        ],
        "{messages:?}"
    );
}

/// The source spelling beside an `always receives` value is go/printer's
/// rendering of the argument (`nodeStr`), looked up by the call's `(`. guff
/// rendered only identifiers, literals, selectors, unary operators and
/// one-argument calls, so a binary expression, a two-argument call or a
/// multi-line argument printed the bare value; and a `defer`/`go` call was
/// looked up by its keyword, which no call is keyed by. The value is
/// `constant.Value.String()`, which prints a float with `%.6g`; guff printed
/// the exact fraction (`3602879701896397/18014398509481984` for 0.2). Pinned against
/// golangci-lint 2.16.0 by `compat/golden/cases/unparam-argtext`.
#[test]
fn unparam_spells_always_received_arguments_like_go_printer() {
    let pkg =
        support::typecheck_fixture("unparam", "example.com/unparam/argtext", "argtext/argtext.go");
    let messages = support::run_analyzer(unparam(), &pkg);
    assert_eq!(
        messages,
        vec![
            "bin - a always receives k + 1 (4)",
            "shift - a always receives 1 << 3 (8)",
            "mul - a always receives k*2 + 1 (7)",
            "mixed - a always receives k*(2+1) - 1 (8)",
            "cat - s always receives name + \"x\" (\"nx\")",
            "dur - d always receives 2 * time.Second (2000000000)",
            "two - a always receives max(1, 2) (2)",
            "size - a always receives unsafe.Sizeof(x) (8)",
            "ln - a always receives len(\"abc\") (3)",
            "cmplx - c always receives complex(1, 2) ((1 + 2i))",
            "neg - a always receives -k (-3)",
            "xor - a always receives ^0 (-1)",
            "deferred - a always receives k (3)",
            "spawned - a always receives k + 1 (4)",
            "both - a always receives k (3)",
            "(U).meth - a always receives k (3)",
            "twoWays - a always receives 4",
            "multi - a always receives k + 1 (4)",
            "ewma - f always receives weight (0.2)",
            "half - f always receives 1.5",
            "third - f always receives 1.0 / 3 (0.333333)",
            "huge - f always receives 1e30 (1e+30)",
            "cplx - c always receives 0.1 + 2.5i ((0.1 + 2.5i))",
            "ratio - result 0 (float64) is always 0.1",
        ],
    );
}

/// Upstream returns its issues sorted by position, and golangci-lint's
/// uniq-by-line keeps the first one on a line. guff emitted the result
/// families before the parameters, so a line with both kept the result.
#[test]
fn unparam_reports_in_position_order() {
    let pkg = support::typecheck_fixture(
        "unparam",
        "example.com/unparam/reportorder",
        "reportorder/order.go",
    );
    let messages = support::run_analyzer(unparam(), &pkg);
    assert_eq!(
        messages,
        vec![
            "newCond - b is unused",
            "newCond - result 0 (cond) is never used",
            "alwaysNil - b is unused",
            "alwaysNil - result 0 (error) is always nil",
            "lit$1 - b is unused",
            "lit$1 - result 0 (cond) is never used",
            "split - b is unused",
            "split - result 0 (cond) is never used",
        ],
    );
}

/// go/ssa puts no `Panic` behind the call a range statement makes of its
/// iterator, so code after `for range boom {}` is alive even when `boom` always
/// panics. A plain `boom(nil)` and a `mk()` that never returns do cut.
///
/// Pinned against golangci-lint 2.16.0 by
/// `compat/golden/cases/unparam-rangefunc`.
#[test]
fn unparam_keeps_code_after_a_range_over_a_panicking_iterator() {
    let pkg = support::typecheck_fixture(
        "unparam",
        "example.com/unparam/rangefunc",
        "rangefunc/rangefunc.go",
    );
    let messages = support::run_analyzer(unparam(), &pkg);
    let mut got: Vec<&str> = messages
        .iter()
        .filter_map(|m| m.strip_suffix(" - a is unused"))
        .collect();
    got.sort_unstable();
    assert_eq!(got, ["f7", "f9"]);
}

/// `signRequiredBy` for declared functions and methods is read off the IR, the
/// way upstream does: only a call argument, a phi, a result, a store, a map
/// value, a send, an interface or a conversion of the function's value pins
/// it. guff used a syntactic guess — any mention that was not a callee, and
/// methods by bare name — so `p := plain; p(8)` (static after lift), `f :=
/// t.m; f(…)`, `f != nil`, a captured variable only called, and another
/// type's same-named method all went silent.
///
/// `$bound` / `$thunk` wrappers stand for the method they wrap, and their
/// bodies are call sites: `t.m(1)` ×4 plus one `thunked.m(t, 1)` is silent
/// upstream (the thunk passes its own parameter), as is `mixed.m`, whose
/// bound value is called once. A single-result `$bound` body is `return
/// m(…)`, which fixes `m`'s results (`ru` is silent, `ru2` is not). A generic
/// function's instance (`gen[int]`) is pinned, not the generic function.
///
/// Only a wrapper some live instruction takes is walked: `t.m` or `T.m`
/// written after `panic` or `log.Fatal` sits in a block go/ssa deletes, so
/// `(dw).m`, `(dt).m` and `(dl).m` keep their four constant call sites.
/// Pinned against golangci-lint 2.16.0 by
/// `compat/golden/cases/unparam-signreq`.
#[test]
fn unparam_decides_sign_required_from_the_ir() {
    let pkg =
        support::typecheck_fixture("unparam", "example.com/unparam/signreq", "signreq/signreq.go");
    let messages = support::run_analyzer(unparam(), &pkg);
    let mut got: Vec<&str> = messages.iter().map(|m| m.as_str()).collect();
    got.sort_unstable();
    assert_eq!(
        got,
        vec![
            "(*inner).m - u is unused",
            "(base).m - u is unused",
            "(bound).m - u is unused",
            "(capBound).m - u is unused",
            "(deadBound).m - u is unused",
            "(deferred).m - u is unused",
            "(direct).m - a always receives 1",
            "(dl).m - a always receives 1",
            "(dt).m - a always receives 1",
            "(dw).m - a always receives 1",
            "(free).handle - u is unused",
            "(genRecv[T]).m - u is unused",
            "(nr).m - u is unused",
            "(ptrThunk).m - u is unused",
            "(ru2).m - result 0 (int) is never used",
            "(ru2).m - result 1 (*int) is never used",
            "(thunkLocal).m - u is unused",
            "captured - u is unused",
            "cmpConst - a always receives 3",
            "compared - u is unused",
            "directOnly - u is unused",
            "gen - u is unused",
            "inMod - result 1 (error) is always nil",
            "loopA - u is unused",
            "plainLocal - a always receives 8",
            "plainNR - u is unused",
            "seqUnused - u is unused",
            "unusedLocal - u is unused",
        ],
        "{messages:?}"
    );
}

/// A `$thunk` / `$bound` wrapper's body is a call site only when
/// `ssautil.AllFunctions` reaches the function that takes it: unparam adds
/// every source function itself but follows no operand of the ones only it
/// adds. A method of an unexported type nothing calls or boxes, a literal in
/// one, what only it calls, a method of a generic type, and a literal after
/// `panic` leave the wrapper's non-constant call unseen, so `(t1).m - a always
/// receives 1` stands. Boxing (directly, as a field, as a method result, as a
/// generic instance's type argument), exporting, promotion, `init` and a var
/// initializer reach it. Pinned against golangci-lint 2.16.0 by
/// `compat/golden/cases/unparam-wrapperreach`.
#[test]
fn unparam_walks_only_the_wrappers_all_functions_reaches() {
    let pkg = support::typecheck_fixture(
        "unparam",
        "example.com/unparam/wrapperreach",
        "wrapperreach/wrapperreach.go",
    );
    let messages = support::run_analyzer(unparam(), &pkg);
    let mut got: Vec<&str> = messages.iter().map(|m| m.as_str()).collect();
    got.sort_unstable();
    assert_eq!(
        got,
        vec![
            "(t1).m - a always receives 1",
            "(t11).m - a always receives 1",
            "(t13).m - a always receives 1",
            "(t15).m - a always receives 1",
            "(t20).f - result 0 (error) is always nil",
            "(t23).m - a always receives 1",
            "(t8).m - a always receives 1",
            "(t9).m - a always receives 1",
        ],
        "{messages:?}"
    );
}

/// The `AllFunctions` walk is skipped for a package where nothing could depend
/// on it. Each fixture here is a package of its own, since that is what the
/// decision is made on: wrappers of foreign or interface methods only (skip),
/// a `$thunk` that reaches a method through an instantiation wrapper, generic
/// functions only, and an instance's method set with no wrapper in the IR at
/// all (walk). Pinned against golangci-lint 2.16.0, with the foreign generic
/// types that hold a local one, by `compat/golden/cases/unparam-reachgate`.
#[test]
fn unparam_skips_the_reach_walk_only_when_nothing_depends_on_it() {
    let run = |name: &str| {
        let pkg = support::typecheck_fixture(
            "unparam",
            &format!("example.com/unparam/reachgate/{name}"),
            &format!("reachgate/{name}/{name}.go"),
        );
        let mut got: Vec<String> =
            support::run_analyzer(unparam(), &pkg).iter().map(|m| m.to_string()).collect();
        got.sort_unstable();
        got
    };
    assert_eq!(run("invoke"), ["(t).m - a always receives 1"]);
    assert_eq!(
        run("twostep"),
        [
            "(g[T]).none - result 0 (error) is always nil",
            "(g[T]).unreached - result 0 (error) is always nil",
        ]
    );
    assert_eq!(run("genericfunc"), ["unreached - result 0 (error) is always nil"]);
    assert_eq!(run("instonly"), ["(h[T]).helper - result 0 (error) is always nil"]);
}

/// Methods of a generic type reached through an instance's method set (`G[int]`
/// boxed into `any`, as a field of a boxed struct, embedded in an exported
/// type) are walked upstream through their instantiation wrappers, `return
/// (G[T]).m(recv, …)`: a non-constant call site, and a fixed result unless the
/// result's type mentions `T` (the wrapper coerces it). guff's shared IR has no
/// such wrapper, so its effect is added instead; without it every boxed shape
/// reported `result 0 (error) is always nil`. A directly called instance
/// method's wrapper needs the instance's substituted signature: with the
/// origin's (`func() []T`) nothing was coerced and `result 0 ([]T) is always
/// nil` went missing. No wrapper where upstream makes none: `G[T]` boxed in a
/// generic body, a type argument nothing mentions, a promoted method an outer
/// method shadows, a method with type parameters of its own. Pinned against
/// golangci-lint 2.16.0 by `compat/golden/cases/unparam-instboxed`.
#[test]
fn unparam_counts_the_wrappers_of_instance_methods() {
    let pkg = support::typecheck_fixture(
        "unparam",
        "example.com/unparam/instboxed",
        "instboxed/instboxed.go",
    );
    let messages = support::run_analyzer(unparam(), &pkg);
    let mut got: Vec<&str> = messages.iter().map(|m| m.as_str()).collect();
    got.sort_unstable();
    assert_eq!(
        got,
        vec![
            "(*g1b[T]).helper - result 0 (error) is always nil",
            "(*slp[T]).items - result 0 ([]T) is always nil",
            "(Pub4).helper - result 0 (error) is always nil",
            "(dsln[T]).items - result 0 ([]T) is always nil",
            "(g1[T]).helper - result 0 (error) is always nil",
            "(g3[T]).conv - result 0 (error) is always nil",
            "(inner4[T]).helper - result 0 (error) is always nil",
            "(mc[T]).two - result 1 (error) is always nil",
            "(nb[T]).helper - result 0 (error) is always nil",
            "(sl[T]).items - result 0 ([]T) is always nil",
            "(sle[T]).items - result 1 (error) is always nil",
            "(sln[T]).items - result 0 ([]T) is always nil",
            "(x2[T]).helper - result 0 (error) is always nil",
            "gs - result 0 ([]T) is always nil",
        ],
        "{messages:?}"
    );
}

/// "always receives" compares constant *values*, not their printed form.
///
/// `constant.Value.String()` is "a short, quoted (human-readable) form … for
/// String values the result may be a shortened string", and it shortens at 72
/// characters. Comparing that — which guff did — makes four different scripts
/// sharing a long opening line look like one constant. k6
/// `internal/js/runner_test.go:385` passes four distinct JavaScript sources
/// that share their first sixty-odd characters.
#[test]
fn unparam_compares_constant_values_not_their_shortened_form() {
    let pkg =
        support::typecheck_fixture("unparam", "example.com/unparam/longconst", "longconst.go");
    let messages = support::run_analyzer(unparam(), &pkg);
    // Three functions, four call sites each: only the one that really passes
    // the same script every time is a finding. The message quotes the shortened
    // form, which is upstream's `constValueString`, so match on the name alone.
    let mut got: Vec<&str> = messages
        .iter()
        .map(|m| m.split(" - ").next().unwrap_or(m))
        .collect();
    got.sort_unstable();
    assert_eq!(got, vec!["sameLongScript"], "{messages:?}");
}

#[test]
fn unparam_flags_unused_parameters() {
    let pkg = support::typecheck_fixture("unparam", "example.com/unparam", "bad.go");
    let messages = support::run_analyzer(unparam(), &pkg);
    assert!(
        messages.iter().any(|m| m.contains("example - unused is unused")),
        "{messages:?}"
    );
    assert!(
        !messages.iter().any(|m| m.contains("withBlank - _")),
        "underscore params should be skipped: {messages:?}"
    );
    assert!(
        !messages.iter().any(|m| m.contains("stub") || m.contains("discardOnly")),
        "stub / discard-only bodies should be skipped: {messages:?}"
    );
    assert!(
        !messages.iter().any(|m| m.contains("ExportedUnused")),
        "exported funcs skipped by default: {messages:?}"
    );
    // Statements behind a call that cannot return are not in upstream's IR, so
    // a parameter used only there is unused. One assertion per terminator
    // family: the stdlib table, in-package induction, and the call sites that
    // vanish with the block they were written in.
    for func in [
        "afterOsExit",
        "afterSyscallExit",
        "afterGoexit",
        "afterLogFatalf",
        "afterLogPanicln",
        "afterLoggerFatal",
        "afterTestingFatal",
        "afterTestingSkip",
        "afterTestingSkipNow",
        "afterNestedSkip",
        "afterDies",
        "afterDiesTwice",
    ] {
        assert!(
            messages
                .iter()
                .any(|m| m.contains(&format!("{func} - unused is unused"))),
            "{func}: expected a report behind the no-return call: {messages:?}"
        );
    }
    assert!(
        messages
            .iter()
            .any(|m| m.contains(r#"execCmd - cmd always receives "sh""#)),
        "call sites in dead code should not count: {messages:?}"
    );
    // `dummyImpl` is the IR's answer and the only one. Nine `return <expr>`
    // shapes whose value is outside upstream's operand whitelist, so the body
    // is not a stub and the parameter is reported. `retClosure` is scaleway-cli's
    // `deleteServer`; before this, an AST stand-in ran *after* `dummy_impl` and
    // called every one of them a stub.
    for func in [
        "retClosure",
        "retField",
        "retMapIndex",
        "retStringIndex",
        "retMethodValue",
        "retTypeAssert",
        "retFieldAddr",
        "retCall",
        "retConversion",
    ] {
        assert!(
            messages
                .iter()
                .any(|m| m.contains(&format!(r#"{func} - key always receives "K""#))),
            "{func}: not a stub, so its parameter is reported: {messages:?}"
        );
    }
    // The whole set, not a floor: the eleven shapes in `ok.go` that *are* stubs
    // are asserted by `unparam_allows_used_and_intentional_keep` being empty,
    // and this pins that nothing else crept in.
    assert_eq!(messages.len(), UNPARAM_BAD_KEYS, "{messages:?}");
}

/// Every diagnostic `testdata/unparam/bad.go` must produce — the same set
/// `compat/golden/cases/unparam` pins against golangci-lint.
const UNPARAM_BAD_KEYS: usize = 39;

#[test]
fn unparam_reads_variadic_parameters_and_func_literals() {
    // `bad.go` has neither a variadic parameter nor a func literal, so two
    // whole families went unmeasured.
    //
    // Variadic: go/ssa packs the tail into a slice, so upstream's
    // `call.Args[pos]` is a nil constant exactly when no caller fills it and an
    // `*ssa.Slice` — never constant — as soon as one does. guff does not build
    // that slice (`guff_ssa::builder::call`), and skipped the parameter
    // outright rather than reading the same answer off the argument count and
    // the `ellipsis` flag; `count always receives nil` was unreachable.
    //
    // Literals: `checkFunc` runs the result families over them too, which guff
    // never did, and `signRequiredBy` pins a literal's signature only when the
    // value can be followed back to its function. An assignment to a plain
    // local is not one of those ways — guff's syntactic stand-in treated it as
    // one, so a literal held in a variable was never checked at all.
    let pkg = support::typecheck_fixture("unparam", "example.com/unparam/literal", "literal.go");
    let messages = support::run_analyzer(unparam(), &pkg);
    assert_eq!(messages.len(), 14, "{messages:?}");

    // Four variadic parameters that no caller ever fills, one of them reached
    // through `nil...` and one of them a method (whose SSA argument list
    // carries the receiver and whose AST one does not).
    for want in [
        "neverGiven - count always receives nil",
        "spreadNil - count always receives nil",
        "onlyVariadic - count always receives nil",
        "(*box).tagged - count always receives nil",
    ] {
        assert!(messages.iter().any(|m| m == want), "{want}: {messages:?}");
    }
    // The three that *are* filled say nothing about their variadic parameter.
    for quiet in ["alwaysGiven - count", "spread - count", "mixedGiven - count"] {
        assert!(
            !messages.iter().any(|m| m.starts_with(quiet)),
            "{quiet}: {messages:?}"
        );
    }
    // Two of the literals are checkable: the plain immediately-invoked one,
    // and its twin `litDeadIIFE` in a statement nothing reaches. (The
    // capturing one held in a cell another closure captures was a third until
    // unparam 394cd0a56cd5 / golangci-lint 2.16.0, whose capturedFuncs follows
    // the cell to the literal, so `register(h)` pins its signature.) unparam 2fa3d841b0c8
    // (golangci-lint 2.14.0) reaches that one through `AnonFuncs`; 2.12.2's
    // did not. Only `unused` is reported for it: `used` is used in the
    // literal's own body, which is live from the literal's entry.
    let mut lits: Vec<&String> = messages.iter().filter(|m| m.contains("$1 -")).collect();
    lits.sort();
    assert_eq!(
        lits,
        vec![
            "litDeadIIFE$1 - unused is unused",
            "litLiveIIFE$1 - unused is unused",
        ],
        "{messages:?}"
    );
}

#[test]
fn unparam_allows_used_and_intentional_keep() {
    let pkg = support::typecheck_fixture("unparam", "example.com/unparam/ok", "ok.go");
    assert!(support::run_analyzer(unparam(), &pkg).is_empty());
}

#[test]
fn unparam_respects_check_exported() {
    use guff_style::UnparamOptions;

    let pkg =
        support::typecheck_fixture("unparam", "example.com/unparam/settings", "settings.go");
    assert!(
        support::run_analyzer(unparam(), &pkg).is_empty(),
        "exported func skipped when check-exported is false"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "unparam",
        UnparamOptions {
            check_exported: true,
        },
    );
    let messages = support::run_analyzer_with_settings(
        unparam(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.iter().any(|m| m.contains("Exported - x is unused")),
        "{messages:?}"
    );
}

#[test]
fn gosmopolitan_flags_han_scripts_and_time_local() {
    let pkg = support::typecheck_fixture("gosmopolitan", "example.com/gosmopolitan", "bad.go");
    let messages = support::run_analyzer(gosmopolitan(), &pkg);
    let han = messages
        .iter()
        .filter(|m| m.contains("string literal contains rune in Han script"))
        .count();
    assert_eq!(han, 2, "{messages:?}");
    assert!(
        messages.iter().any(|m| m == "usage of time.Local"),
        "{messages:?}"
    );
}

/// Test files are looked at.
///
/// gosmopolitan's own default is `LookAtTests: false`, but golangci-lint's
/// wrapper pins `"lookattests": true` — commented "Should be managed with
/// `linters.exclusions.rules`" — and the settings pointer it builds that config
/// from is never nil. So there is no knob not because the default is kept but
/// because it is forced on. Skipping `*_test.go` cost cert-manager's two
/// `//nolint: gosmopolitan` directives in `pkg/util/pki/asn1_util_test.go`,
/// which guff then reported as unused directives — a miss wearing the face of
/// an over-report.
#[test]
fn gosmopolitan_looks_at_test_files() {
    let pkg = support::typecheck_fixture(
        "gosmopolitan",
        "example.com/gosmopolitan",
        "bad_test.go",
    );
    let messages = support::run_analyzer(gosmopolitan(), &pkg);
    assert_eq!(
        messages,
        vec!["string literal contains rune in Han script".to_string()],
        "{messages:?}"
    );
}

#[test]
fn gosmopolitan_allows_ascii_and_utc() {
    let pkg = support::typecheck_fixture("gosmopolitan", "example.com/gosmopolitan/ok", "ok.go");
    let messages = support::run_analyzer(gosmopolitan(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn gosmopolitan_respects_allow_time_local_and_escape_hatches() {
    use guff_style::GosmopolitanOptions;

    let pkg = support::typecheck_fixture(
        "gosmopolitan",
        "example.com/gosmopolitan/settings",
        "settings.go",
    );

    // Default: both the Han literal and time.Local are reported.
    let flagged = support::run_analyzer(gosmopolitan(), &pkg);
    assert!(
        flagged
            .iter()
            .any(|m| m.contains("string literal contains rune in Han script")),
        "{flagged:?}"
    );
    assert!(
        flagged.iter().any(|m| m == "usage of time.Local"),
        "{flagged:?}"
    );

    // With allow-time-local + escape-hatch on i18n.T: both silenced.
    let mut bag = SettingsBag::new();
    bag.insert(
        "gosmopolitan",
        GosmopolitanOptions {
            allow_time_local: true,
            escape_hatches: vec!["i18n.T".into()],
            watch_for_scripts: vec!["Han".into()],
        },
    );
    let messages = support::run_analyzer_with_settings(
        gosmopolitan(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn goheader_flags_missing_header() {
    use guff_style::GoheaderOptions;
    use std::collections::HashMap;

    let pkg = support::typecheck_fixture("goheader", "example.com/goheader", "bad.go");
    let mut bag = SettingsBag::new();
    let mut const_values = HashMap::new();
    const_values.insert("COMPANY".into(), "Example Corp".into());
    const_values.insert("YEAR".into(), "2020".into());
    bag.insert(
        "goheader",
        GoheaderOptions {
            template: "Copyright {{ YEAR }} {{ COMPANY }}\nSPDX-License-Identifier: Apache-2.0"
                .into(),
            template_path: String::new(),
            const_values,
            regexp_values: HashMap::new(),
        },
    );
    let messages = support::run_analyzer_with_settings(
        goheader(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages.iter().any(|m| m == "Missed header for check"),
        "{messages:?}"
    );
}

#[test]
fn goheader_allows_matching_header() {
    use guff_style::GoheaderOptions;
    use std::collections::HashMap;

    let pkg = support::typecheck_fixture("goheader", "example.com/goheader/ok", "ok.go");
    let mut bag = SettingsBag::new();
    let mut const_values = HashMap::new();
    const_values.insert("COMPANY".into(), "Example Corp".into());
    const_values.insert("YEAR".into(), "2020".into());
    bag.insert(
        "goheader",
        GoheaderOptions {
            template: "Copyright {{ YEAR }} {{ COMPANY }}\nSPDX-License-Identifier: Apache-2.0"
                .into(),
            template_path: String::new(),
            const_values,
            regexp_values: HashMap::new(),
        },
    );
    let messages = support::run_analyzer_with_settings(
        goheader(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn goheader_flags_mismatching_header() {
    use guff_style::GoheaderOptions;
    use std::collections::HashMap;

    let pkg =
        support::typecheck_fixture("goheader", "example.com/goheader/mismatch", "mismatch.go");
    let mut bag = SettingsBag::new();
    let mut const_values = HashMap::new();
    const_values.insert("COMPANY".into(), "Example Corp".into());
    const_values.insert("YEAR".into(), "2020".into());
    bag.insert(
        "goheader",
        GoheaderOptions {
            template: "Copyright {{ YEAR }} {{ COMPANY }}\nSPDX-License-Identifier: Apache-2.0"
                .into(),
            template_path: String::new(),
            const_values,
            regexp_values: HashMap::new(),
        },
    );
    let messages = support::run_analyzer_with_settings(
        goheader(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    // golangci-lint 2.12.2 on this fixture:
    //   mismatch.go:1:14: Expected:2020, Actual: 2019 Wrong Corp
    assert!(
        messages
            .iter()
            .any(|m| m == "Expected:2020, Actual: 2019 Wrong Corp"),
        "{messages:?}"
    );
}

#[test]
fn protogetter_flags_direct_proto_field_reads() {
    let pkg = support::typecheck_fixture("protogetter", "example.com/protogetter", "bad.go");
    let messages = support::run_analyzer(protogetter(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m == "avoid direct access to proto field u.Name, use u.GetName() instead"),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m == "avoid direct access to proto field u.Age, use u.GetAge() instead"),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m
            == "avoid direct access to proto field u.Address.City, use u.GetAddress().GetCity() instead"),
        "{messages:?}"
    );
}

#[test]
fn protogetter_fix_message_is_the_diagnostic_text_like_upstream() {
    // protogetter v1.0.2 `Report.ToDiagReport` uses the same `msg` for the
    // diagnostic and for its one `SuggestedFix.Message`.
    let pkg = support::typecheck_fixture("protogetter", "example.com/protogetter", "bad.go");
    let diags = support::run_analyzer_diagnostics(protogetter(), &pkg);
    assert!(diags.len() >= 3, "{}", diags.len());
    for d in &diags {
        assert_eq!(d.suggested_fixes.len(), 1, "{}", d.message);
        assert_eq!(d.suggested_fixes[0].message, d.message);
        assert_eq!(d.suggested_fixes[0].text_edits.len(), 1, "{}", d.message);
    }
}

#[test]
fn protogetter_ignores_getters_writes_and_non_proto() {
    let pkg = support::typecheck_fixture("protogetter", "example.com/protogetter/ok", "ok.go");
    let messages = support::run_analyzer(protogetter(), &pkg);
    // The one finding is the alias shape, reported since protogetter v1.0.1.
    assert_eq!(messages, vec!["avoid direct access to proto field u.Name, use u.GetName() instead".to_string()]);
}

/// `msg.Field == nil` is filtered when `GetField` returns a non-pointer.
///
/// Upstream's `BinaryExpr` arm: for a `==`/`!=` against `nil` on a proto
/// message field, it asks whether the getter's first result is a pointer. If it
/// is not — a map, a slice — the getter answers the question identically, so
/// there is nothing to rewrite and the position is filtered. If it *is* a
/// pointer, nothing is filtered and the ordinary selector rule reports it.
///
/// The filter is keyed on the **left** operand's position, so `nil == m.Field`
/// filters the `nil` and the field is still reported. dapr writes 80 of the
/// common spelling (`if req.Metadata == nil`).
#[test]
fn protogetter_nil_comparison_follows_the_getter_result_type() {
    let ok = support::typecheck_fixture("protogetter", "example.com/protogetter/ok", "ok.go");
    let ok_messages = support::run_analyzer(protogetter(), &ok);
    // Nothing but the alias shape (protogetter v1.0.1), which is not a nil
    // comparison.
    assert_eq!(
        ok_messages,
        vec!["avoid direct access to proto field u.Name, use u.GetName() instead".to_string()],
        "a non-pointer getter's nil comparison is filtered"
    );

    let bad = support::typecheck_fixture("protogetter", "example.com/protogetter", "bad.go");
    let bad_messages = support::run_analyzer(protogetter(), &bad);
    assert!(
        bad_messages.iter().any(|m| m.contains("u.Address")),
        "a pointer getter's nil comparison is still reported: {bad_messages:?}"
    );
    assert!(
        bad_messages.iter().any(|m| m.contains("u.Meta")),
        "`nil == u.Meta` filters the nil, not the field: {bad_messages:?}"
    );
}

#[test]
fn unqueryvet_flags_select_star() {
    let pkg = support::typecheck_fixture("unqueryvet", "example.com/unqueryvet", "bad.go");
    let messages = support::run_analyzer(unqueryvet(), &pkg);
    let select_star = messages
        .iter()
        .filter(|m| m.contains("avoid SELECT * - explicitly specify needed columns"))
        .count();
    assert_eq!((select_star, messages.len()), (4, 4), "{messages:?}");
}

#[test]
fn unqueryvet_allows_explicit_and_default_patterns() {
    let pkg = support::typecheck_fixture("unqueryvet", "example.com/unqueryvet/ok", "ok.go");
    let messages = support::run_analyzer(unqueryvet(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

/// The file of the golden cases `unqueryvet-builders*`, which have the positions.
#[test]
fn unqueryvet_reports_sql_builders() {
    use guff_style::{UnqueryvetOptions, UnqueryvetSqlBuilders};

    let pkg =
        support::typecheck_fixture("unqueryvet-builders", "example.com/unqueryvetbuilders", "a.go");
    let counts = |options: UnqueryvetOptions| {
        let mut bag = SettingsBag::new();
        bag.insert("unqueryvet", options);
        let options = RunnerOptions { settings: Arc::new(bag), ..RunnerOptions::default() };
        let messages = support::run_analyzer_with_settings(unqueryvet(), &pkg, &options);
        ["Squirrel ", "GORM ", "sqlx ", "ent ", "pgx ", "bun ", "SQLBoiler ", "Jet ", "avoid "]
            .map(|library| messages.iter().filter(|m| m.starts_with(library)).count())
    };

    let all = UnqueryvetOptions::default();
    assert_eq!(counts(all.clone()), [37, 53, 9, 3, 6, 14, 6, 20, 19]);
    let off = UnqueryvetOptions { check_sql_builders: false, ..all.clone() };
    assert_eq!(counts(off), [0, 0, 0, 0, 0, 0, 0, 0, 48]);
    // What is no longer the library's is a string argument again.
    let sql_builders = UnqueryvetSqlBuilders { gorm: false, ..all.sql_builders.clone() };
    let without_gorm = counts(UnqueryvetOptions { sql_builders, ..all });
    assert_eq!(without_gorm, [37, 0, 9, 3, 6, 14, 6, 20, 28]);
}

#[test]
fn unqueryvet_respects_settings() {
    use guff_style::UnqueryvetOptions;

    let pkg = support::typecheck_fixture(
        "unqueryvet",
        "example.com/unqueryvet/settings",
        "settings.go",
    );

    let default_msgs = support::run_analyzer(unqueryvet(), &pkg);
    assert!(!default_msgs.is_empty());

    let mut bag = SettingsBag::new();
    bag.insert(
        "unqueryvet",
        UnqueryvetOptions {
            check_aliased_wildcard: false,
            ..UnqueryvetOptions::default()
        },
    );
    let flagged = support::run_analyzer_with_settings(
        unqueryvet(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        flagged.is_empty(),
        "aliased wildcard should be disabled: {flagged:?}"
    );
}

#[test]
fn promlinter_flags_bad_metric_names() {
    let pkg = support::typecheck_fixture("promlinter", "example.com/promlinter", "bad.go");
    let messages = support::run_analyzer(promlinter(), &pkg);
    for needle in [
        "_total",
        "no help text",
        "snake_case",
        "non-counter metrics should not have",
        "use base unit",
    ] {
        assert!(
            messages.iter().any(|m| m.contains(needle)),
            "missing {needle:?} in {messages:?}"
        );
    }
    assert!(
        messages.iter().any(|m| m.starts_with("Metric:")),
        "{messages:?}"
    );
}

/// `MetricTypeInName` reports *every* metric type name the metric name carries,
/// not just the metric's own type — golangci-lint builds promlinter v0.3.0
/// against client_golang v1.12.1, whose rule ranges over all of
/// `dto.MetricType_name` and skips only `UNTYPED`. A newer client_golang
/// checkout says the opposite, which is the rule guff had: syncthing's gauge
/// `syncthing_model_folder_summary` then went unreported.
#[test]
fn promlinter_reports_every_type_name_in_a_metric_name() {
    let pkg = support::typecheck_fixture(
        "promlinter",
        "example.com/promlinter/typeinname",
        "typeinname.go",
    );
    let messages = support::run_analyzer(promlinter(), &pkg);
    let mut type_msgs: Vec<&String> = messages
        .iter()
        .filter(|m| m.contains("should not include type"))
        .collect();
    type_msgs.sort();
    // Counted: seven metrics, four of them named after a type and one of those
    // carrying two type names. `any(contains(…))` passes with the three silent
    // shapes reported as well.
    assert_eq!(
        type_msgs
            .iter()
            .map(|m| m.as_str())
            .collect::<Vec<_>>(),
        vec![
            "Metric: folder_summary Error: metric name should not include type 'summary'",
            "Metric: queue_counter_gauge Error: metric name should not include type 'counter'",
            "Metric: queue_counter_gauge Error: metric name should not include type 'gauge'",
            "Metric: queue_gauge Error: metric name should not include type 'gauge'",
            "Metric: queue_histogram_depth Error: metric name should not include type 'histogram'",
        ],
        "{messages:?}"
    );
}

/// `Namespace` / `Name` given as a *name* rather than a literal.
///
/// Upstream's `parseValue` follows `ast.Ident.Obj.Decl` to the `ValueSpec` and
/// reads its first value; `parseOpts` returns nil on the first field it cannot
/// parse, so an unresolved name drops the whole metric rather than reporting it
/// half-named. cert-manager writes `Namespace: namespace` on all five of its
/// metrics, and guff — reading string literals only — produced none of the
/// eight findings golangci-lint does.
///
/// The last two functions are the point of the fixture: an `*ast.AssignStmt`
/// decl is an explicit TODO upstream and stays unresolved, so
/// `requests_from_short_var` must **not** appear. Without it, "resolve every
/// identifier" would pass just as well.
///
/// `Ident.obj` is only filled when parsing resolves objects, which
/// `TypecheckEnv::skip_object_resolution` turns off unless an enabled analyzer
/// is on `AST_OBJECT_RESOLUTION_ANALYZERS` — promlinter had to be added there
/// too, and this test does not cover that wiring (it parses its own fixture).
#[test]
fn promlinter_resolves_names_through_ident_obj() {
    let pkg = support::typecheck_fixture(
        "promlinter",
        "example.com/promlinter/consts",
        "consts.go",
    );
    let mut messages = support::run_analyzer(promlinter(), &pkg);
    messages.sort();
    assert_eq!(
        messages,
        vec![
            "Metric: app_requests_ns_const Error: counter metrics should have \"_total\" suffix",
            "Metric: app_requests_ns_const Error: metric names should not contain abbreviated units",
            "Metric: requests_from_const Error: counter metrics should have \"_total\" suffix",
            "Metric: requests_from_var Error: counter metrics should have \"_total\" suffix",
        ],
        "{messages:?}"
    );
}

#[test]
fn promlinter_allows_good_metrics() {
    let pkg = support::typecheck_fixture("promlinter", "example.com/promlinter/ok", "ok.go");
    let messages = support::run_analyzer(promlinter(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn promlinter_respects_disabled_linters() {
    use guff_style::PromlinterOptions;

    let pkg = support::typecheck_fixture(
        "promlinter",
        "example.com/promlinter/settings",
        "settings.go",
    );

    let default_msgs = support::run_analyzer(promlinter(), &pkg);
    assert!(
        default_msgs
            .iter()
            .any(|m| m.contains("counter metrics should have")),
        "{default_msgs:?}"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "promlinter",
        PromlinterOptions {
            strict: false,
            disabled_linters: vec!["Counter".to_string()],
        },
    );
    let flagged = support::run_analyzer_with_settings(
        promlinter(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        flagged.is_empty(),
        "Counter check should be disabled: {flagged:?}"
    );
}

#[test]
fn ginkgolinter_flags_common_assertion_mistakes() {
    let pkg = support::typecheck_fixture("ginkgolinter", "example.com/ginkgolinter", "bad.go");
    let messages = support::run_analyzer(ginkgolinter(), &pkg);
    for needle in [
        "wrong length assertion",
        "wrong nil assertion",
        "wrong boolean assertion",
        "missing assertion method",
    ] {
        assert!(
            messages.iter().any(|m| m.contains(needle)),
            "missing {needle:?} in {messages:?}"
        );
    }
    assert!(
        messages.iter().filter(|m| m.contains("wrong length")).count() >= 4,
        "expected ≥4 length reports: {messages:?}"
    );
    // Focus containers are opt-in.
    assert!(
        !messages.iter().any(|m| m.contains("Focus container")),
        "{messages:?}"
    );
}

/// `Expect(len(s))` against `BeNumerically` — 27 shapes, each commented in
/// `benumerically.go` with what golangci-lint 2.12.2 (ginkgolinter v0.23.0)
/// suggests. Upstream's `LenRule` applies only to `==`, `!=` and "greater
/// than zero" (`!= 0`, `> 0`, `>= 1`, with the value an *integer constant*,
/// named or literal), and every rule but `==` reverses the assertion first.
/// guff took `>= 0` as greater than zero (gosec's
/// `Expect(len(analyzers.Analyzers)).To(BeNumerically(">=", 0))`), never
/// reversed `ToNot` / `ShouldNot` / `NotTo`, and read only integer literals.
///
/// Pinned per line: the suggested assertion is what the rule computes, and a
/// count would pass with every suggestion wrong.
#[test]
fn ginkgolinter_benumerically_len_rule_matches_upstream() {
    let pkg = support::typecheck_fixture(
        "ginkgolinter",
        "example.com/ginkgolinter/benumerically",
        "benumerically.go",
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, String)> = support::run_analyzer_diagnostics(ginkgolinter(), &pkg)
        .into_iter()
        .map(|d| {
            let line = fset.position(guff::position::Pos(d.pos as i64)).line;
            let sug = d
                .message
                .split("`Expect(s).")
                .nth(1)
                .and_then(|r| r.split("` instead").next())
                .unwrap_or(&d.message)
                .to_string();
            (line, sug)
        })
        .collect();
    got.sort();
    let want: Vec<(i64, String)> = [
            (14, "ToNot(BeEmpty())"),
            (15, "ToNot(BeEmpty())"),
            (16, "ToNot(BeEmpty())"),
            (17, "To(BeEmpty())"),
            (22, "ToNot(BeEmpty())"),
            (24, "ShouldNot(BeEmpty())"),
            (25, "To(HaveLen(3))"),
            (28, "To(BeEmpty())"),
            (29, "Should(BeEmpty())"),
            (30, "To(BeEmpty())"),
            (31, "ToNot(BeEmpty())"),
            (32, "To(BeEmpty())"),
            (33, "To(BeEmpty())"),
            (34, "ToNot(BeEmpty())"),
            (35, "To(HaveLen(3))"),
            (36, "ToNot(HaveLen(3))"),
            (37, "To(HaveLen(zero + 3))"),
            (39, "To(HaveLen(0.0))"),
    ]
    .iter()
    .map(|&(l, s)| (l, s.to_string()))
    .collect();
    assert_eq!(got, want);
}

#[test]
fn ginkgolinter_allows_idiomatic_assertions() {
    let pkg = support::typecheck_fixture("ginkgolinter", "example.com/ginkgolinter/ok", "ok.go");
    let messages = support::run_analyzer(ginkgolinter(), &pkg);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
}

#[test]
fn ginkgolinter_respects_settings() {
    use guff_style::GinkgolinterOptions;

    let pkg = support::typecheck_fixture(
        "ginkgolinter",
        "example.com/ginkgolinter/settings",
        "settings.go",
    );

    let default_msgs = support::run_analyzer(ginkgolinter(), &pkg);
    assert!(
        default_msgs
            .iter()
            .any(|m| m.contains("wrong length assertion")),
        "{default_msgs:?}"
    );
    assert!(
        !default_msgs
            .iter()
            .any(|m| m.contains("Focus container")),
        "{default_msgs:?}"
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "ginkgolinter",
        GinkgolinterOptions {
            suppress_len_assertion: true,
            allow_havelen_zero: true,
            forbid_focus_container: true,
            force_expect_to: true,
            ..GinkgolinterOptions::default()
        },
    );
    let flagged = support::run_analyzer_with_settings(
        ginkgolinter(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        !flagged.iter().any(|m| m.contains("wrong length")),
        "len checks should be suppressed: {flagged:?}"
    );
    assert!(
        flagged.iter().any(|m| m.contains("Focus container")),
        "{flagged:?}"
    );
    assert!(
        flagged
            .iter()
            .any(|m| m.contains("must not use Expect with Should")),
        "{flagged:?}"
    );
}

#[test]
fn wastedassign_flags_unused_local_assignments() {
    let pkg = support::typecheck_fixture("wastedassign", "example.com/wastedassign", "bad.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, String)> = support::run_analyzer_diagnostics(wastedassign(), &pkg)
        .into_iter()
        .map(|d| {
            (
                fset.position(guff::position::Pos(d.pos as i64)).line,
                d.message,
            )
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (8, "assigned to a, but never used afterwards".to_string()),
            (14, "assigned to b, but reassigned without using the value".to_string()),
            // `break parsingLoop` leaves the outer loop and nothing reads
            // `line` again.
            (36, "assigned to line, but never used afterwards".to_string()),
            // Both stores in an integer-range loop whose top overwrites `x`
            // before reading it. Keeping the self-edge (see `ok.go`) must not
            // silence these: the revisit finds a Store, which is
            // `reassignedSoon`, not `notWasted`.
            (50, "assigned to x, but reassigned without using the value".to_string()),
            (54, "assigned to x, but reassigned without using the value".to_string()),
            // The declaration above the loop. The `if`-init store at line 66 is
            // read by the condition; excusing it *by object* used to cover
            // this one too.
            (63, "assigned to exists, but reassigned without using the value".to_string()),
            // A right-hand side that mentions the variable is evaluated before
            // the store, so it is not a later read. Line 93 is the control: the
            // same shape where the value really is read afterwards.
            (79, "assigned to name, but never used afterwards".to_string()),
            (85, "assigned to s, but reassigned without using the value".to_string()),
            // Methods. `srcFuncs` is every named function in the package's AST,
            // and a members-only list leaves every one of these out — the same
            // blind spot `collect_src_funcs_with_methods` was written for.
            (102, "assigned to x, but reassigned without using the value".to_string()),
            (108, "assigned to x, but reassigned without using the value".to_string()),
            // The beats shape: a method, whose `if`-init condition reads the
            // variable, whose declaration above the loop is the wasted store.
            (116, "assigned to exists, but reassigned without using the value".to_string()),
            // Composite-literal initialisers. Since x/tools v0.50
            // (golangci-lint 2.14.0) every literal is built in a temporary and
            // stored once, so the struct (145) and array (156) literals that
            // v0.44 wrote in place report too, alongside the slice, the map
            // and `&elem{}`.
            (145, "assigned to e, but reassigned without using the value".to_string()),
            (156, "assigned to a, but reassigned without using the value".to_string()),
            (167, "assigned to s, but reassigned without using the value".to_string()),
            (177, "assigned to m, but reassigned without using the value".to_string()),
            (189, "assigned to p, but reassigned without using the value".to_string()),
            // Inside a func literal. `srcFuncs` adds every `AnonFuncs` entry,
            // so upstream looks in here — but the capture guard collected every
            // `uses` entry in a literal's body, which includes the literal's
            // *own* locals, and a wasted store always mentions its variable
            // again. Every local of every literal was suppressed, so nothing in
            // a closure was reported at all; beats' four remaining wastedassign
            // rows were all of this shape.
            (208, "assigned to c, but reassigned without using the value".to_string()),
            (209, "assigned to c, but reassigned without using the value".to_string()),
            (217, "assigned to err, but reassigned without using the value".to_string()),
            // A *parameter* of the literal (beats' `libbeat/reader/debug`).
            (231, "assigned to offset, but never used afterwards".to_string()),
            // A local of the outer literal, wasted there: the inner literal
            // declares nothing, so its pass must not claim it.
            (243, "assigned to mid, but reassigned without using the value".to_string()),
            (244, "assigned to mid, but reassigned without using the value".to_string()),
            // A read the store cannot reach: the block ends in `return`, so the
            // mention of the variable on the next line is dead. Three
            // spellings, because it has nothing to do with the closure beats
            // happens to write it in, plus the `return` one block out.
            (259, "assigned to offset, but never used afterwards".to_string()),
            (269, "assigned to offset, but never used afterwards".to_string()),
            (279, "assigned to offset, but never used afterwards".to_string()),
            (292, "assigned to offset, but never used afterwards".to_string()),
        ],
        "{got:?}"
    );
}

/// wastedassign builds SSA only for functions whose syntax leaves room for a
/// wasted store. `shapes.go` has one function per shape that decision turns on;
/// the expected rows are golangci-lint 2.16.0's.
#[test]
fn wastedassign_reports_every_shape_the_prefilter_decides() {
    let pkg = support::typecheck_fixture("wastedassign", "example.com/wastedassign/shapes", "shapes.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, String)> = support::run_analyzer_diagnostics(wastedassign(), &pkg)
        .into_iter()
        .map(|d| (fset.position(guff::position::Pos(d.pos as i64)).line, d.message))
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (38, "assigned to x, but never used afterwards".to_string()),
            (50, "assigned to x, but never used afterwards".to_string()),
            (85, "assigned to x, but never used afterwards".to_string()),
            (100, "assigned to x, but never used afterwards".to_string()),
            (116, "assigned to s, but never used afterwards".to_string()),
            (126, "assigned to b, but never used afterwards".to_string()),
            (133, "assigned to x, but never used afterwards".to_string()),
            (139, "assigned to x, but never used afterwards".to_string()),
            (150, "assigned to x, but reassigned without using the value".to_string()),
            (153, "assigned to y, but reassigned without using the value".to_string()),
            (171, "assigned to x, but reassigned without using the value".to_string()),
            (178, "assigned to i, but reassigned without using the value".to_string()),
            (193, "assigned to v, but never used afterwards".to_string()),
            (212, "assigned to y, but never used afterwards".to_string()),
            (229, "assigned to x, but never used afterwards".to_string()),
            (235, "assigned to p, but never used afterwards".to_string()),
            (255, "assigned to n, but reassigned without using the value".to_string()),
            (266, "assigned to v, but never used afterwards".to_string()),
            (272, "assigned to w, but never used afterwards".to_string()),
            (306, "assigned to x, but never used afterwards".to_string()),
            (322, "assigned to x, but never used afterwards".to_string()),
            (339, "assigned to x, but never used afterwards".to_string()),
            (364, "assigned to x, but never used afterwards".to_string()),
            (395, "assigned to x, but never used afterwards".to_string()),
            (423, "assigned to i, but reassigned without using the value".to_string()),
            (442, "assigned to x, but reassigned without using the value".to_string()),
            (450, "assigned to i, but reassigned without using the value".to_string()),
            (462, "assigned to n, but never used afterwards".to_string()),
            (481, "assigned to y, but never used afterwards".to_string()),
            (489, "assigned to y, but reassigned without using the value".to_string()),
            (489, "assigned to y, but reassigned without using the value".to_string()),
            (498, "assigned to y, but reassigned without using the value".to_string()),
            (500, "assigned to y, but reassigned without using the value".to_string()),
            (519, "assigned to x, but reassigned without using the value".to_string()),
            (529, "assigned to x, but reassigned without using the value".to_string()),
            (536, "assigned to x, but reassigned without using the value".to_string()),
            (544, "assigned to x, but never used afterwards".to_string()),
            (572, "assigned to y, but reassigned without using the value".to_string()),
            (584, "assigned to y, but reassigned without using the value".to_string()),
            (595, "assigned to y, but reassigned without using the value".to_string()),
        ],
        "{got:?}"
    );
}

/// Stores whose variable is mentioned again by something that does not read
/// them. guff used to second-guess the SSA with a positional scan of the syntax
/// and kept quiet about most of these. A `// want` in `reads.go` marks a line
/// golangci-lint 2.16.0 reports, `// want 2` one it reports twice; the golden
/// case has the messages and columns.
#[test]
fn wastedassign_trusts_the_ssa_about_reads() {
    assert_wastedassign_wants("reads", include_str!("testdata/wastedassign/reads.go"), 44);
}

/// `range`, `make` and slicing of a type-parameter value. guff-ssa used to
/// build no body for such a `range`, so `seen` of samber/lo's `PartitionBy`,
/// read only in there, was reported.
#[test]
fn wastedassign_sees_the_code_around_type_parameter_values() {
    assert_wastedassign_wants("typeparam", include_str!("testdata/wastedassign/typeparam.go"), 22);
}

/// Checks `testdata/wastedassign/<name>.go` against its `// want` comments, of
/// which there must be `total`, counted with their multiplicity.
fn assert_wastedassign_wants(name: &str, src: &str, total: usize) {
    let path = format!("example.com/wastedassign/{name}");
    let pkg = support::typecheck_fixture("wastedassign", &path, &format!("{name}.go"));
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<i64> = support::run_analyzer_diagnostics(wastedassign(), &pkg)
        .into_iter()
        .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line)
        .collect();
    got.sort();
    let mut want = Vec::new();
    for (line, text) in (1..).zip(src.lines()) {
        if let Some((_, count)) = text.split_once("// want") {
            want.extend(std::iter::repeat_n(line, count.trim().parse().unwrap_or(1)));
        }
    }
    assert_eq!(want.len(), total);
    assert_eq!(got, want);
}

/// `_` denotes no location: go/ssa's `addr` answers with its `blank` lvalue
/// and allocates nothing, so a store through it is not an assignment anyone
/// could read. guff's `Builder::address` had no such arm, and the one caller
/// that did not check blank itself was the `select` comm clause — so
/// `case _, ok := <-ch:` built a local named `_`, stored into it, and
/// wastedassign reported the store. celestia-node `blob/service_test.go` had
/// two of them, and only a `select` with a second case reaches that path.
///
/// The fixture holds seven blank shapes that must stay silent and one control
/// that must not: a *named* receive variable in the same two-case `select`,
/// overwritten before it is read. Without the control, deleting wastedassign's
/// `select` handling entirely would pass this test.
#[test]
fn wastedassign_ignores_stores_to_the_blank_identifier() {
    let pkg = support::typecheck_fixture("wastedassign", "example.com/wastedassign", "blank.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, String)> = support::run_analyzer_diagnostics(wastedassign(), &pkg)
        .into_iter()
        .map(|d| {
            (
                fset.position(guff::position::Pos(d.pos as i64)).line,
                d.message,
            )
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (75, "assigned to v, but reassigned without using the value".to_string()),
            (77, "assigned to v, but reassigned without using the value".to_string()),
        ],
        "{got:?}"
    );
}

/// A store in a block ending in `break` / `continue`, with the variable
/// mentioned later in the text: a mention the branch jumps over is no read of
/// it. Six reports (D E F H J L) and three shapes that stay
/// silent (G: read on the next iteration, I: the break only leaves a switch,
/// K: read after the loop) — the silent ones are what a "skip everything after
/// a branch" rule would get wrong, and only a positional list can say so.
#[test]
fn wastedassign_skips_reads_a_break_or_continue_jumps_over() {
    let pkg = support::typecheck_fixture("wastedassign", "example.com/wastedassign/branch", "branch.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, String)> = support::run_analyzer_diagnostics(wastedassign(), &pkg)
        .into_iter()
        .map(|d| (fset.position(guff::position::Pos(d.pos as i64)).line, d.message))
        .collect();
    got.sort();
    let unused = |v: &str| format!("assigned to {v}, but never used afterwards");
    assert_eq!(
        got,
        vec![
            (35, unused("offset")),  // D: beats' mysql row loop
            (57, unused("offset")),  // E: nothing mentioned later (reported before)
            (72, unused("offset")),  // F: D without the `err`
            (100, "assigned to x, but reassigned without using the value".to_string()), // H: continue
            (129, unused("x")),      // J: labelled break past the outer body
            (157, unused("x")),      // L: the break-block nested in an `if`
        ],
        "{got:?}"
    );
}

/// A cell whose address is taken is heap-allocated by go/ssa and dropped from
/// `Function.Locals` in `finishBody`; wastedassign only walks `Locals`, so no
/// store to such a cell is a finding however dead it looks. syncthing
/// `cmd/syncthing/perfstats_unix.go` was one over-report of this shape
/// (`runtime.ReadMemStats(&prevMem)`, then `prevMem = curMem` at the tail of
/// the loop, never read).
#[test]
fn wastedassign_ignores_cells_whose_address_escapes() {
    let pkg = support::typecheck_fixture("wastedassign", "example.com/wastedassign", "escapes.go");
    let messages = support::run_analyzer(wastedassign(), &pkg);
    // Counted: the fixture has eight functions with a store that looks dead and
    // only the two controls may be reported. `any(contains(…))` would pass with
    // all six escaping shapes reported as well.
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(
        messages
            .iter()
            .all(|m| m.contains("assigned to x, but reassigned without using the value")
                || m.contains("assigned to y, but reassigned without using the value")),
        "only the two controls are reported: {messages:?}"
    );
}

#[test]
fn wastedassign_allows_used_assignments() {
    let pkg = support::typecheck_fixture("wastedassign", "example.com/wastedassign/ok", "ok.go");
    let messages = support::run_analyzer(wastedassign(), &pkg);
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn zerologlint_flags_undispatched_events() {
    let pkg = support::typecheck_fixture("zerologlint", "example.com/zerologlint", "bad.go");
    let messages = support::run_analyzer(zerologlint(), &pkg);
    let undispatched = messages
        .iter()
        .filter(|m| m.contains("must be dispatched by Msg or Send method"))
        .count();
    assert!(undispatched >= 4, "expected multiple reports, got {undispatched}: {messages:?}");
}

#[test]
fn zerologlint_allows_dispatched_events() {
    let pkg = support::typecheck_fixture("zerologlint", "example.com/zerologlint/ok", "ok.go");
    let messages = support::run_analyzer(zerologlint(), &pkg);
    assert!(messages.is_empty(), "{messages:?}");
}
#[test]
fn gocritic_selector_keys_follow_infer_enabled_checks() {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::GocriticOptions;

    // The fixture holds one finding per tag class; compat/golden/cases/
    // gocritic-* runs the same bytes through golangci-lint.
    let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic/settings", "settings.go");
    let run = |opts: GocriticOptions| -> Vec<String> {
        let mut bag = SettingsBag::new();
        bag.insert("gocritic", opts);
        let mut names: Vec<String> = support::run_analyzer_with_settings(
            gocritic(),
            &pkg,
            &RunnerOptions {
                settings: Arc::new(bag),
                ..RunnerOptions::default()
            },
        )
        .into_iter()
        // The checker name is the message's prefix up to the colon.
        .map(|m| m.split(':').next().unwrap_or("").to_string())
        .collect();
        names.sort();
        names
    };

    // Default: the checkers carrying none of the four opt-in tags.
    assert_eq!(
        run(GocriticOptions::default()),
        vec!["appendAssign", "singleCaseSwitch"]
    );

    // `enabled-tags` is a **union** with the default set, not a filter on it.
    // Read as a filter this is empty: no default-on checker carries an opt-in
    // tag.
    assert_eq!(
        run(GocriticOptions {
            enabled_tags: vec!["performance".into()],
            ..GocriticOptions::default()
        }),
        vec!["appendAssign", "rangeValCopy", "singleCaseSwitch"]
    );

    // `disabled-tags` runs *after* `enabled-checks`, so naming a checker and
    // then disabling its tag leaves it off.
    assert_eq!(
        run(GocriticOptions {
            enabled_checks: vec!["paramTypeCombine".into()],
            disabled_tags: vec!["opinionated".into()],
            ..GocriticOptions::default()
        }),
        vec!["appendAssign", "singleCaseSwitch"]
    );

    // `disable-all` revokes the default set; `enabled-checks` is then the only
    // thing left running.
    assert_eq!(
        run(GocriticOptions {
            disable_all: true,
            enabled_checks: vec!["rangeValCopy".into()],
            ..GocriticOptions::default()
        }),
        vec!["rangeValCopy"]
    );
}

fn gocritic_check_settings_messages(
    settings: guff_style::GocriticCheckSettings,
) -> Vec<String> {
    use std::sync::Arc;

    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::GocriticOptions;

    let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic", "checksettings.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "gocritic",
        GocriticOptions {
            disable_all: true,
            enabled_checks: vec![
                "hugeParam".into(),
                "rangeValCopy".into(),
                "rangeExprCopy".into(),
                "nestingReduce".into(),
                "truncateCmp".into(),
            ],
            check_settings: settings,
            ..GocriticOptions::default()
        },
    );
    let mut messages = support::run_analyzer_with_settings(
        gocritic(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    messages.sort();
    messages
}

/// Five gocritic checks read a number or a flag from `settings`, and guff had
/// all five baked in as constants.
///
/// go-critic's own `Params` defaults: `hugeParam.sizeThreshold` 80,
/// `rangeValCopy.sizeThreshold` 128, `rangeExprCopy.sizeThreshold` 512,
/// `nestingReduce.bodyWidth` 5, `truncateCmp.skipArchDependent` **true**.
/// telegraf moves the first two to 512 — 290 findings golangci-lint does not
/// make.
///
/// Every struct in the fixture sits exactly on a default, so a threshold that
/// moved shows up as a row appearing or disappearing. The two
/// `gocritic-check-settings-*` golden cases compare the same two sets against
/// golangci-lint.
#[test]
fn gocritic_reads_its_per_check_settings() {
    let default = gocritic_check_settings_messages(guff_style::GocriticCheckSettings::default());
    // 80 / 128 / 512 / 5 / skip: the row for the arch-dependent `int`
    // comparison is absent, and only the 512-byte array copies.
    assert_eq!(default.len(), 9, "{default:?}");
    assert!(
        default
            .iter()
            .any(|m| m == "rangeExprCopy: copy of xs (512 bytes) can be avoided with &xs"),
        "{default:?}"
    );
    assert!(
        !default
            .iter()
            .any(|m| m.contains("cast the other operand to int instead")),
        "{default:?}"
    );

    let tuned = gocritic_check_settings_messages(guff_style::GocriticCheckSettings {
        huge_param_size_threshold: 1,
        range_val_copy_size_threshold: 1,
        range_expr_copy_size_threshold: 1,
        nesting_reduce_body_width: 1,
        truncate_cmp_skip_arch_dependent: false,
        ..guff_style::GocriticCheckSettings::default()
    });
    assert_eq!(tuned.len(), 25, "{tuned:?}");
    // The one row only `skipArchDependent: false` can produce.
    assert!(
        tuned
            .iter()
            .any(|m| m.contains("cast the other operand to int instead")),
        "{tuned:?}"
    );
    assert!(
        tuned
            .iter()
            .any(|m| m == "rangeExprCopy: copy of xs (64 bytes) can be avoided with &xs"),
        "{tuned:?}"
    );
}

/// An enum declared in an **imported** package still has members.
///
/// Upstream learns them from an object fact it exported while analysing that
/// package; guff analyses only the packages it was asked about, so for
/// everything else the fact is simply absent and a switch over an imported
/// enum was never non-exhaustive. k6's
/// `internal/js/modules/k6/browser/common/remote_object.go` is the shape: it
/// switches over `github.com/chromedp/cdproto/runtime.Type` behind a
/// `//nolint:exhaustive`, and with the finding missing the directive read as
/// unused — the one thing separating k6 from golangci-lint.
///
/// The fixture's enum lives in a module of its own precisely so this test
/// cannot pass through the fact path. Every case here was measured against
/// golangci-lint 2.12.2 one shape at a time.
#[test]
fn exhaustive_reads_an_imported_packages_enum() {
    use guff_analysis::SettingsBag;
    use guff_runner::RunnerOptions;
    use guff_style::ExhaustiveOptions;
    use std::sync::Arc;

    let main = support::isolate_fixture("exhaustive", "foreign.go");
    let dep = support::isolate_fixture("exhaustive", "enumdep/enum.go");
    let pkg = support::typecheck_with_deps(
        "example.com/exhaustive/foreign",
        &main,
        &[("example.com/enumdep", dep.as_path())],
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "exhaustive",
        ExhaustiveOptions {
            check_map: true,
            ..ExhaustiveOptions::default()
        },
    );
    let messages = support::run_analyzer_with_settings(
        exhaustive(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );

    // Exact set, in report order. The four silent shapes in the fixture — a
    // complete switch, an enum whose only missing members are unexported, a
    // defined type over it, and a struct — are absent from this list, and that
    // is what says they stayed silent. The **alias** to the enum is reported
    // since exhaustive v0.13.0 (golangci-lint 2.14.0) unaliases in `fromType`.
    assert_eq!(
        messages,
        vec![
            // Declaration order, not lexical and not by value: the fixture's
            // `Kind` is declared Z, A, M with values "zeta", "alpha", "mu".
            "missing cases in expression switch: enumdep.KindA, enumdep.KindM".to_string(),
            // FlagOne and FlagUno share a value, so one stands for both, and
            // the unexported flagHide is never demanded across packages.
            "missing cases in expression switch: enumdep.FlagTwo".to_string(),
            // A `default` clause does not satisfy exhaustiveness by default.
            "missing cases in expression switch: enumdep.KindA, enumdep.KindM".to_string(),
            // The tag is a conversion to the foreign enum.
            "missing cases in expression switch: enumdep.KindA, enumdep.KindM".to_string(),
            // `switch k` on `enumdep.KindAlias`.
            "missing cases in expression switch: enumdep.KindA, enumdep.KindM".to_string(),
            "missing keys in map literal: enumdep.KindA, enumdep.KindM".to_string(),
        ],
        "foreign-enum shapes"
    );
}

/// dupSubExpr's two guards, by count.
///
/// `dupSubExpr` had no unit fixture at all, and guff's checker had neither of
/// upstream's guards: `resultIsFloat` (six operators where two equal float
/// operands are meaningful — `f == f` is the NaN test) and `SideEffectFree`
/// (two calls, or two channel receives, are not one value). Both were found
/// while closing cosmos-sdk; the `<-ch` one only became visible once
/// `exprs_equal` stopped applying an operator whitelist upstream has no trace
/// of, which had been suppressing it by accident.
///
/// Counted, not `any(contains(…))`: every finding of this checker carries the
/// same message modulo the operator.
#[test]
fn gocritic_dup_sub_expr_skips_floats_and_impure_operands() {
    let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic", "dupsubexpr.go");
    let messages = support::run_analyzer(gocritic(), &pkg);
    let mut found: Vec<&str> = messages
        .iter()
        .filter(|m| m.starts_with("dupSubExpr: "))
        .map(String::as_str)
        .collect();
    found.sort_unstable();
    let eq = "dupSubExpr: suspicious identical LHS and RHS for `==` operator";
    let lss = "dupSubExpr: suspicious identical LHS and RHS for `<` operator";
    let quo = "dupSubExpr: suspicious identical LHS and RHS for `/` operator";
    assert_eq!(
        found,
        vec![quo, lss, eq, eq, eq, eq, eq, eq, eq, eq, eq],
        "{messages:?}"
    );
}

/// The `MakeInterface` that records an implementation can come from a call to a
/// *generic* function.
///
/// guff read the callee's signature out of `Info.Types[e.Fun]`, and the
/// `IndexExpr` of an explicit instantiation (`f[int](x)`) has no entry there —
/// so no argument was converted to its parameter type, no `MakeInterface` was
/// emitted, and `typesImplementing` lost the type. Counted, because the two
/// silent halves of the fixture differ only in how the value is boxed.
#[test]
fn unparam_skips_methods_boxed_at_a_generic_call() {
    let pkg = support::typecheck_fixture(
        "unparam",
        "example.com/unparam/genericiface",
        "genericiface.go",
    );
    let messages = support::run_analyzer(unparam(), &pkg);
    assert_eq!(
        messages,
        vec!["(*lone).solo - result 1 (error) is always nil"],
        "{messages:?}"
    );
}

/// gosec's `//gosec:disable` spelling, in a file that contains the `#`-tag
/// spelling nowhere.
///
/// The byte screen in front of the comment reparse looked only for the tag, so
/// a file suppressing with the directive alone was never reparsed and every
/// directive in it was ignored.
#[test]
fn gosec_honours_the_directive_spelling_without_the_tag() {
    let pkg = support::typecheck_fixture(
        "gosec",
        "example.com/gosec/directiveonly",
        "directive_only.go",
    );
    let messages = support::run_analyzer(gosec(), &pkg);
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.starts_with("G101:"))
            .count(),
        2,
        "only `plain` and the G102-directive case: {messages:?}"
    );
}

/// A gocritic message that quotes a captured node quotes the **source**.
///
/// Every `Report("… $x …")` in `checkers/rules/rules.go` goes through
/// ruleguard's `nodeText`, which is `src[n.Pos():n.End()]` — the bytes as
/// written, with `go/printer` only as a fallback for out-of-range offsets.
/// guff re-printed the node, so `s+"/"` came back as `s + "/"` and the message
/// differed from upstream's by two spaces: photoprism's
/// `internal/auth/oidc/redirect_url_test.go:47` showed up as one finding on
/// each side rather than as a match.
#[test]
fn gocritic_argorder_quotes_the_source_not_a_reprint() {
    let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic", "bad.go");
    let mut found: Vec<String> = support::run_analyzer(gocritic(), &pkg)
        .into_iter()
        .filter(|m| m.starts_with("argOrder:"))
        .collect();
    found.sort();
    assert_eq!(
        found,
        vec![
            "argOrder: \"#\" and s arguments order looks reversed",
            "argOrder: \"#prefix\" and s+\"/\" arguments order looks reversed",
        ],
        "{found:?}"
    );
}

/// `strict` aligns tags by **key**, not by position.
///
/// Upstream collects the group's distinct keys, sorts them the way it sorts the
/// tags, then walks tags and columns together — a match writes the tag padded to
/// the column, a miss writes the column as spaces and only advances the column.
/// guff had the positional path only, so a field missing one of the keys was
/// reported as misaligned when it was padded exactly right, and a missing
/// *middle* column pulled the later tags left. ava-labs/avalanchego configures
/// `strict: true` and its `validatorMetadata` is that shape.
///
/// Counted as the exact list: every finding here carries the same message
/// modulo the tag text.
#[test]
fn tagalign_strict_aligns_by_key() {
    use guff_style::TagalignOptions;

    let pkg = support::typecheck_fixture("tagalign", "example.com/tagalign", "strict.go");
    let mut bag = SettingsBag::new();
    bag.insert(
        "tagalign",
        TagalignOptions {
            align: true,
            sort: true,
            order: Vec::new(),
            strict: true,
        },
    );
    let mut found = support::run_analyzer_with_settings(
        tagalign(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    found.sort();
    assert_eq!(
        found,
        vec![
            "tag is not aligned, should be:             tag2:\"true\"",
            "tag is not aligned, should be: tag1:\"true\" tag2:\"true\"",
        ],
        "AlignedStrict is padded correctly, MiddleMissing and ExtraKey are already \
         key-aligned; only UnpaddedStrict is a finding: {found:?}"
    );
}

/// `(diagnostic, [fix messages])` for testifylint over `fix_messages.go`, in
/// report order, for the diagnostics that carry a fix.
fn testifylint_fixes(options: guff_style::TestifylintOptions) -> Vec<(String, Vec<String>)> {
    let pkg = support::typecheck_fixture(
        "testifylint",
        "example.com/testifylint/fixmessages",
        "fix_messages.go",
    );
    let mut bag = SettingsBag::new();
    bag.insert("testifylint", options);
    let mut diags = support::run_analyzer_diagnostics_with_settings(
        testifylint(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    diags.sort_by_key(|d| d.pos);
    diags
        .into_iter()
        .filter(|d| !d.suggested_fixes.is_empty())
        .map(|d| {
            let fixes = d.suggested_fixes.iter().map(|f| f.message.clone()).collect();
            (d.message, fixes)
        })
        .collect()
}

/// testifylint v1.6.4 words every suggested fix (`helpers_diagnostic.go`'s
/// ``Remove `%s` `` / ``Replace `%s` with `%s` ``, and the checkers' own), and
/// `newRemoveFnAndUseDiagnostic` attaches *two* fixes. Only the json printer
/// shows either, so no compat key does; measured against golangci-lint 2.16.0's
/// json on the seven testifylint golden cases.
#[test]
fn testifylint_fix_messages_match_upstream() {
    use guff_style::{SuiteExtraAssertCallMode, TestifylintOptions};

    let base = TestifylintOptions {
        enable_all: true,
        formatter_check_format_string: true,
        formatter_require_string_msg: true,
        ..TestifylintOptions::default()
    };
    let got = testifylint_fixes(base.clone());
    let want: Vec<(&str, Vec<&str>)> = vec![
        ("bool-compare: need to simplify the assertion", vec!["Simplify the assertion"]),
        ("empty: use assert.Empty", vec!["Replace `Equal` with `Empty`"]),
        ("empty: use assert.Emptyf", vec!["Replace `Equalf` with `Emptyf`"]),
        ("empty: remove unnecessary len", vec!["Remove `len`"]),
        ("regexp: remove unnecessary regexp.MustCompile", vec!["Remove `regexp.MustCompile`"]),
        (
            "expected-actual: need to reverse actual and expected values",
            vec!["Reverse actual and expected values"],
        ),
        (
            "error-is-as: invalid usage of assert.Error, use assert.ErrorIs instead",
            vec!["Replace `Error` with `ErrorIs`"],
        ),
        ("formatter: remove unnecessary fmt.Sprintf", vec!["Remove `fmt.Sprintf`"]),
        ("formatter: empty message", vec!["Remove empty message"]),
        ("formatter: empty message", vec!["Remove empty message and use `Equal`"]),
        (
            "formatter: do not use non-string value as first element (msg) of msgAndArgs",
            vec!["Introduce \"%+v\" as the message"],
        ),
        (
            "suite-broken-parallel: testify v1 does not support suite's parallel tests and subtests",
            vec!["Remove `s.T().Parallel()` call"],
        ),
        (
            "suite-extra-assert-call: need to simplify the assertion to s.Equal",
            vec!["Remove `Assert()` call"],
        ),
        ("suite-dont-use-pkg: use s.Equal", vec!["Replace `assert` with `s`"]),
        (
            "suite-thelper: suite helper method must start with s.T().Helper()",
            vec!["Insert `s.T().Helper()`"],
        ),
    ];
    let want: Vec<(String, Vec<String>)> = want
        .into_iter()
        .map(|(m, f)| (m.to_string(), f.into_iter().map(String::from).collect()))
        .collect();
    assert_eq!(got, want);

    // `require-f-funcs`: the Sprintf unwrap and the rename are two fixes.
    let got = testifylint_fixes(TestifylintOptions {
        formatter_require_f_funcs: true,
        suite_extra_assert_call_mode: SuiteExtraAssertCallMode::Require,
        ..base
    });
    let pick = |prefix: &str| -> Vec<Vec<String>> {
        got.iter()
            .filter(|(m, _)| m.starts_with(prefix))
            .map(|(_, f)| f.clone())
            .collect()
    };
    assert_eq!(
        pick("formatter: remove unnecessary fmt.Sprintf and use assert.Equalf"),
        vec![vec![
            "Remove `fmt.Sprintf`".to_string(),
            "Replace `Equal` with `Equalf`".to_string(),
        ]],
        "{got:?}"
    );
    assert_eq!(
        pick("suite-extra-assert-call: use an explicit s.Assert()"),
        vec![vec!["Add `Assert()` call".to_string()]],
        "{got:?}"
    );
}

/// testifylint v1.6.4 never leaves `NewText` nil: its deletions are
/// `[]byte("")` (suite-broken-parallel, suite-dont-use-pkg,
/// suite-extra-assert-call) or `formatAsCallArgs` of no arguments, so
/// golangci-lint 2.16.0's json shows `""` where an omitted `NewText` would
/// show `null`. Measured on the seven testifylint golden cases.
#[test]
fn testifylint_empty_edits_are_non_nil() {
    use guff_style::{SuiteExtraAssertCallMode, TestifylintOptions};

    let pkg = support::typecheck_fixture(
        "testifylint",
        "example.com/testifylint/fixmessages",
        "fix_messages.go",
    );
    let mut empties: Vec<(String, bool)> = Vec::new();
    for mode in [SuiteExtraAssertCallMode::Remove, SuiteExtraAssertCallMode::Require] {
        let mut bag = SettingsBag::new();
        bag.insert(
            "testifylint",
            TestifylintOptions {
                enable_all: true,
                formatter_check_format_string: true,
                formatter_require_string_msg: true,
                suite_extra_assert_call_mode: mode,
                ..TestifylintOptions::default()
            },
        );
        let mut diags = support::run_analyzer_diagnostics_with_settings(
            testifylint(),
            &pkg,
            &RunnerOptions {
                settings: Arc::new(bag),
                ..RunnerOptions::default()
            },
        );
        diags.sort_by_key(|d| d.pos);
        for d in diags {
            for f in &d.suggested_fixes {
                for e in f.text_edits.iter().filter(|e| e.new_text.is_empty()) {
                    empties.push((d.message.clone(), e.empty_non_nil));
                }
            }
        }
    }
    empties.sort();
    empties.dedup();
    let want: Vec<(String, bool)> = [
        "suite-broken-parallel: testify v1 does not support suite's parallel tests and subtests",
        "suite-dont-use-pkg: use s.Equal",
        "suite-extra-assert-call: need to simplify the assertion to s.Equal",
    ]
    .iter()
    .map(|m| (m.to_string(), true))
    .collect();
    assert_eq!(empties, want);
}

/// x/tools v0.53 rangeint writes its `int(` / `)` insertions as
/// `[]byte(beforeLimit)` / `[]byte(afterLimit)` and leaves the `i++` deletion
/// with no `NewText`: golangci-lint 2.16.0's json shows `""`, `null`, `""`
/// for the three empty edits of a loop whose limit needs no conversion.
#[test]
fn modernize_rangeint_empty_edits_keep_upstream_nilness() {
    let pkg =
        support::typecheck_fixture("modernize", "example.com/modernize/rangeint", "rangeint.go");
    let diags = support::run_analyzer_diagnostics(modernize(), &pkg);
    let mut seen = 0;
    for d in diags.iter().filter(|d| d.message.contains("for loop can be modernized using range")) {
        let edits = &d.suggested_fixes[0].text_edits;
        let n = edits.len();
        assert!(n >= 4, "{edits:?}");
        // The last three: `int(`-or-nothing, the `i++` deletion, `)`-or-nothing.
        let tail: Vec<(bool, bool)> =
            edits[n - 3..].iter().map(|e| (e.new_text.is_empty(), e.empty_non_nil)).collect();
        assert_eq!(tail, vec![(true, true), (true, false), (true, true)], "{edits:?}");
        seen += 1;
    }
    assert!(seen >= 9, "{seen}");
}

/// The leading / trailing whitespace edits stop at the comments of a block, so
/// they replace blank space only. (Until 2026-12-31 the comments were not
/// looked at, and `--fix` deleted them.) The one exception is upstream's: in a
/// clause, a comment with no space between it and the first statement is not
/// seen (`c.End() < firstStatement.Pos()`), and its fix deletes it.
#[test]
fn wsl_edits_replace_only_blank_space() {
    let src = std::fs::read_to_string(support::testdata("wsl").join("shapes.go")).unwrap();
    let pkg = support::typecheck_fixture("wsl", "example.com/wsl/shapes", "shapes.go");
    let base = pkg.fset.as_ref().unwrap().files()[0].base() as usize;
    let mut spans = 0;
    let mut comments = Vec::new();
    for d in support::run_analyzer_diagnostics(wsl(), &pkg) {
        for e in d.suggested_fixes.iter().flat_map(|f| &f.text_edits) {
            let old = &src[e.pos as usize - base..e.end as usize - base];
            spans += usize::from(!old.is_empty());
            if !old.trim().is_empty() {
                comments.push(old.trim());
            }
        }
    }
    assert_eq!(comments, ["/* tight */"]);
    assert!(spans >= 30, "{spans}");
}

/// A comment behind the first statement on the line of the `{`: upstream moves
/// the start of its edit past it, so the edit ends before it starts. Offsets
/// measured with golangci-lint 2.16.0, whose `--fix` then writes nothing;
/// guff's skips the edit (`inverted_edit.go` is in no golden case for that).
#[test]
fn wsl_comment_behind_the_first_statement_inverts_the_edit() {
    let pkg = support::typecheck_fixture("wsl", "example.com/wsl/inverted", "inverted_edit.go");
    let base = pkg.fset.as_ref().unwrap().files()[0].base() as u32;
    let got: Vec<_> = support::run_analyzer_diagnostics(wsl(), &pkg)
        .iter()
        .map(|d| {
            let edits = d.suggested_fixes.iter().flat_map(|f| &f.text_edits);
            (d.pos - base, edits.map(|e| (e.pos - base, e.end - base)).collect::<Vec<_>>())
        })
        .collect();
    assert_eq!(got, [(319, vec![(319, 300)])]);
}

/// wsl v5 builds every fix from a slice (`[]byte{}` for a removed blank line,
/// `[]byte("\n")` for an added one): an empty edit is `""`, never `null`.
#[test]
fn wsl_v5_empty_edits_are_non_nil() {
    let pkg = support::typecheck_fixture("wsl_v5", "example.com/wsl_v5", "bad.go");
    let diags = support::run_analyzer_diagnostics(wsl_v5(), &pkg);
    let edits: Vec<_> = diags
        .iter()
        .flat_map(|d| d.suggested_fixes.iter())
        .flat_map(|f| f.text_edits.iter())
        .collect();
    assert!(edits.iter().any(|e| e.new_text.is_empty()), "no removal to measure: {edits:?}");
    assert!(edits.iter().all(|e| e.empty_non_nil), "{edits:?}");
}

/// Every edit of the first fix of each `modernize` diagnostic whose message
/// contains `prefix`, in emitted order, as `old text => new text`.
///
/// golangci-lint's json prints a fix's edits in the order the analyzer built
/// them and does not merge adjacent ones, so the split and the order are
/// output — and no gate looks at them: the golden key has no fix, and
/// `compat/fix/` compares only the rewritten tree.
fn modernize_fix_edits(file: &str, pkg_id: &str, prefix: &str) -> Vec<Vec<String>> {
    let src = std::fs::read_to_string(support::testdata("modernize").join(file))
        .expect("fixture source");
    // The loader attaches the file bytes; the fixture helper does not, and
    // without them `DeleteStmt`'s whole-line deletion falls back to the span.
    // `try_unwrap`, not a clone: on a cloned Package six of bad.go's eight
    // modernize findings disappear.
    let mut loaded = std::sync::Arc::try_unwrap(support::typecheck_fixture("modernize", pkg_id, file))
        .unwrap_or_else(|_| panic!("fixture package is shared"));
    loaded.source_files = vec![std::sync::Arc::from(src.as_bytes())];
    let pkg = std::sync::Arc::new(loaded);
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut diags = support::run_analyzer_diagnostics(modernize(), &pkg);
    diags.sort_by_key(|d| d.pos);
    diags
        .iter()
        .filter(|d| d.message.contains(prefix))
        .map(|d| {
            let base = fset.file(guff::position::Pos(d.pos as i64)).expect("file").base() as u32;
            d.suggested_fixes[0]
                .text_edits
                .iter()
                .map(|e| {
                    // A Windows checkout gives the fixture CRLF endings, and
                    // DeleteStmt's line deletion then takes the `\r` too (as
                    // upstream's would); compare in LF.
                    let old = src[(e.pos - base) as usize..(e.end - base) as usize].replace("\r\n", "\n");
                    format!("{old:?} => {:?}", e.new_text)
                })
                .collect()
        })
        .collect()
}

/// x/tools v0.53 builds these fixes from several small edits; guff had merged
/// them, reordered them, or spanned a different range. `--fix` wrote the same
/// tree either way, but golangci-lint 2.16.0's json did not match. Each
/// expectation below is the 2.16.0 json's edit list, read back as text.
#[test]
fn modernize_fix_edits_are_split_and_ordered_like_upstream() {
    let bad = |p| modernize_fix_edits("bad.go", "example.com/modernize", p);
    // sortslice: rename the callee, delete `, func…` up to the `)`.
    assert_eq!(
        bad("sort.Slice can be modernized"),
        vec![vec![
            r#""" => "\"slices\"\n\t""#.to_string(),
            r#""sort.Slice" => "slices.Sort""#.to_string(),
            r#"", func(i, j int) bool { return s[i] < s[j] }" => """#.to_string(),
        ]]
    );
    // forvar: `refactor.DeleteStmt` takes the line.
    assert_eq!(
        bad("copying variable is unneeded"),
        vec![vec![r#""\t\tv := v\n" => """#.to_string()]]
    );
    // stringscutprefix: four edits, the arguments left in place.
    assert_eq!(
        bad("HasPrefix + TrimPrefix"),
        vec![vec![
            r#""" => "after, ok :=""#.to_string(),
            r#""strings.HasPrefix" => "strings.CutPrefix""#.to_string(),
            r#""" => "; ok ""#.to_string(),
            r#""strings.TrimPrefix(s, pre)" => "after""#.to_string(),
        ]]
    );
    // slicescontains: `return true`/`return false` is two edits, and the
    // import comes last (`append(edits, importEdits...)`).
    let contains = bad("Loop can be simplified using slices.Contains");
    assert_eq!(contains.len(), 1, "{contains:?}");
    assert_eq!(contains[0].len(), 3, "{contains:?}");
    assert!(contains[0][0].starts_with("\"for _, v := range s {"), "{contains:?}");
    assert!(contains[0][0].ends_with("\" => \"\""), "{contains:?}");
    assert_eq!(contains[0][1], r#""return false" => "return slices.Contains(s, needle)""#);
    assert_eq!(contains[0][2], r#""" => "\"slices\"\n\t""#);

    // minmax: `{pos, decl.End()}` — the newline after `}` stays.
    for edits in
        modernize_fix_edits("minmaxuser.go", "example.com/modernize/minmaxuser", "user-defined")
    {
        assert_eq!(edits.len(), 1, "{edits:?}");
        assert!(edits[0].contains("}\" => \"\""), "{edits:?}");
        assert!(!edits[0].contains("}\\n\" => "), "{edits:?}");
    }

    // waitgroupgo: `slices.Concat(DeleteStmt(add), DeleteStmt(done), …)`.
    let wg = modernize_fix_edits("waitgroupgo.go", "example.com/modernize/waitgroupgo", "Goroutine");
    assert!(!wg.is_empty());
    for edits in &wg {
        assert!(edits[0].contains("Add(1)"), "{edits:?}");
        assert!(edits[1].contains("Done()"), "{edits:?}");
        assert!(edits[2].starts_with("\"go \" => "), "{edits:?}");
    }

    // stringsbuilder: `var s string` still gets the `{init, spec.End()}`
    // deletion — an empty edit at the end of the type.
    let sb = modernize_fix_edits(
        "stringsbuilder.go",
        "example.com/modernize/stringsbuilder",
        "using string += string",
    );
    // (Edit 0 is the `import "strings"`.)
    assert_eq!(sb[0][1], r#"" string" => " strings.Builder""#, "{sb:?}");
    assert_eq!(sb[0][2], r#""" => """#, "{sb:?}");
}

/// gocritic's ruleguard rules over `strings.Index` and friends, file by file,
/// against the golden case `gocritic-wrapperfunc` (golangci-lint 2.16.0, which
/// is where these fixtures were measured):
///
/// * **`wrapperFunc`**: guff had the SplitN / Replace / Add / Truncate /
///   HandlerFunc arms only, and matched their `-1` / `0` by constant value
///   where gogrep matches a literal. The `strings.Map` / `bytes.Map`,
///   `draw.DrawMask`, `Index(…) >= 0` → `Contains` and the two `strings.Cut`
///   rules were missing, and long captures were never cut to `<...>`.
/// * **`offBy1`**: the two statement-pair rules
///   (`$i := strings.Index($s, $_); $_ = $s[:$i]`) were missing.
/// * **`preferFprint`** / **`preferStringWriter`**: `io.WriteString(w,
///   fmt.Sprint*(…))` had no fix, and both re-printed their captures where
///   ruleguard quotes the source (and cuts it to `<...>` past 95 bytes).
///
/// Every Suggest rule's fix replaces the whole match with the suggestion
/// itself, untruncated.
#[test]
fn gocritic_wrapper_func_and_off_by1_stmt_rules_match_golden() {
    let golden = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../compat/golden/cases/gocritic-wrapperfunc/expected.golden"),
    )
    .expect("golden case gocritic-wrapperfunc");
    let checkers = ["wrapperFunc: ", "offBy1: ", "preferFprint: ", "preferStringWriter: "];
    let mut total = 0;
    for file in [
        "wrapperfunc.go",
        "wrapperfunc_cut.go",
        "wrapperfunc_overlap.go",
        "offby1_stmts.go",
        "prefer_fprint.go",
        "prefer_fprint_overlap.go",
    ] {
        let mut want: Vec<(i64, i64, String)> = golden
            .lines()
            .map(|l| l.trim_end_matches('\r'))
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let mut parts = l.splitn(6, ':');
                let (f, line, col, _linter, _sev, text) =
                    (parts.next()?, parts.next()?, parts.next()?, parts.next()?, parts.next()?, parts.next()?);
                (f == file && checkers.iter().any(|c| text.starts_with(c)))
                    .then(|| (line.parse().unwrap(), col.parse().unwrap(), text.to_string()))
            })
            .collect();
        want.sort();
        assert!(!want.is_empty(), "{file}: golden has no keys for it");

        let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic/wrapperfunc", file);
        let fset = pkg.fset.clone().expect("fixture has a FileSet");
        let src = std::fs::read(support::testdata("gocritic").join(file)).unwrap();
        // The golden case runs `enable-all`; preferFprint and
        // preferStringWriter are experimental.
        let mut bag = guff_analysis::SettingsBag::new();
        bag.insert("gocritic", guff_style::GocriticOptions { enable_all: true, ..Default::default() });
        let diags: Vec<_> = support::run_analyzer_diagnostics_with_settings(
            gocritic(),
            &pkg,
            &guff_runner::RunnerOptions { settings: Arc::new(bag), ..Default::default() },
        )
        .into_iter()
        .filter(|d| checkers.iter().any(|c| d.message.starts_with(c)))
        .collect();
        let mut got: Vec<(i64, i64, String)> = diags
            .iter()
            .map(|d| {
                let p = fset.position(guff::position::Pos(d.pos as i64));
                (p.line, p.column, d.message.replace('\n', "\\n"))
            })
            .collect();
        got.sort();
        assert_eq!(got, want, "{file}");
        total += got.len();

        for d in &diags {
            // preferFprint's and preferStringWriter's Report rules carry a
            // Suggest too: the suggestion is the message's head.
            let reported = d.message.split_once(" should be preferred to the ").map(|(head, _)| {
                head.split_once(": ").map_or(head, |(_, s)| s)
            });
            let Some(suggestion) = d.message.split_once("suggestion: ").map(|(_, s)| s).or(reported) else {
                assert!(d.suggested_fixes.is_empty(), "{file}: Report-only rule has a fix: {}", d.message);
                continue;
            };
            assert_eq!(d.suggested_fixes.len(), 1, "{file}: {}", d.message);
            let edits = &d.suggested_fixes[0].text_edits;
            assert_eq!(edits.len(), 1, "{file}: {}", d.message);
            let new_text = &edits[0].new_text;
            match suggestion.split_once("<...>") {
                None => assert_eq!(new_text, suggestion, "{file}"),
                // One capture cut in the message; the fix keeps it whole.
                Some((head, tail)) => assert!(
                    new_text.len() > suggestion.len() && new_text.starts_with(head) && new_text.ends_with(tail),
                    "{file}: truncated message {suggestion:?} vs fix {new_text:?}"
                ),
            }
            // The fix starts where the finding is.
            assert_eq!(edits[0].pos, d.pos, "{file}: {}", d.message);
            let from = fset.position(guff::position::Pos(edits[0].pos as i64)).offset as usize;
            let to = fset.position(guff::position::Pos(edits[0].end as i64)).offset as usize;
            let replaced = std::str::from_utf8(&src[from..to]).unwrap();
            assert!(
                replaced.contains(".Index") || replaced.contains("Write"),
                "{file}: fix replaces {replaced:?} for {}",
                d.message
            );
        }
    }
    assert_eq!(total, 103, "wrapperFunc, offBy1, preferFprint and preferStringWriter keys across the six fixtures");
}

/// Every go-critic rules.go checker that interpolates a capture renders it the
/// way ruleguard's `renderMessage` does: `nodeText` (the source bytes as
/// written) and, in a message only, `truncateText` at go-critic's 100 — a
/// capture past 95 bytes keeps its first 47 and last 48 bytes around `<...>`.
/// guff re-printed most captures (`s + "x"` for `s+"x"`, `flag.Int("n", 0,
/// "u")` for `flag.Int("n",0,"u")`, constant values for regexpMust's pattern,
/// `f` for a function literal) and cut none of them.
///
/// The shapes fixture also pins matching edges found against golangci-lint
/// 2.16.0: `Type.Is("string")` and `Type.Is("[]$_")` see the recorded type
/// without unaliasing and reject untyped strings, literals compare by value,
/// gogrep does not look through parentheses, argOrder takes `[]byte("x")`
/// as constant, zeroByteRepeat has a named-constant rule, unslice takes
/// strings, and offBy1's `$x[len($x)]` wants a pure unnamed slice.
#[test]
fn gocritic_ruleguard_captures_match_golden() {
    let golden = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../compat/golden/cases/gocritic-ruleguard-capture/expected.golden"),
    )
    .expect("golden case gocritic-ruleguard-capture");
    let mut total = 0;
    let mut truncated = 0;
    for file in ["ruleguard_capture.go", "ruleguard_shapes.go", "ruleguard_nobody.go", "ruleguard_linedir.go"] {
        // A finding under the linedir fixture's `//line` is keyed by the name
        // the directive gives.
        let names: &[&str] = if file == "ruleguard_linedir.go" {
            &["ruleguard_linedir.go", "ruleguard_linedir_other.go"]
        } else {
            std::slice::from_ref(&file)
        };
        let mut want: Vec<(String, i64, i64, String)> = golden
            .lines()
            .map(|l| l.trim_end_matches('\r'))
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let mut parts = l.splitn(6, ':');
                let (f, line, col, _linter, _sev, text) =
                    (parts.next()?, parts.next()?, parts.next()?, parts.next()?, parts.next()?, parts.next()?);
                names
                    .contains(&f)
                    .then(|| (f.to_string(), line.parse().unwrap(), col.parse().unwrap(), text.to_string()))
            })
            .collect();
        want.sort();
        assert!(!want.is_empty(), "{file}: golden has no keys for it");

        let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic/rgcapture", file);
        let fset = pkg.fset.clone().expect("fixture has a FileSet");
        let mut bag = guff_analysis::SettingsBag::new();
        bag.insert("gocritic", guff_style::GocriticOptions { enable_all: true, ..Default::default() });
        let diags = support::run_analyzer_diagnostics_with_settings(
            gocritic(),
            &pkg,
            &guff_runner::RunnerOptions { settings: Arc::new(bag), ..Default::default() },
        );
        let mut got: Vec<(String, i64, i64, String)> = diags
            .iter()
            .map(|d| {
                let p = fset.position(guff::position::Pos(d.pos as i64));
                let name = std::path::Path::new(&p.filename).file_name().unwrap().to_string_lossy().into_owned();
                // golden.py's key escaping: `\` first, then the line breaks.
                (name, p.line, p.column, d.message.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r"))
            })
            .collect();
        got.sort();
        assert_eq!(got, want, "{file}");
        total += got.len();

        // A message capture is cut; the fix text of the same rule never is.
        for d in diags.iter().filter(|d| d.message.contains("<...>")) {
            truncated += 1;
            for fix in &d.suggested_fixes {
                for edit in &fix.text_edits {
                    assert!(!edit.new_text.contains("<...>"), "{file}: fix cut like the message: {}", d.message);
                }
            }
        }
    }
    assert_eq!(total, 105, "keys across the four fixtures");
    assert_eq!(truncated, 25, "messages with a capture cut to <...>");
}

/// `paramTypeCombine` over every parameter-type shape, against the golden case
/// `gocritic-param-type-combine` (golangci-lint 2.16.0). guff used to compare
/// the field types as hand-rendered strings with no case for slice, array,
/// map, chan, func, interface or struct types, so `a []byte, b []byte` was
/// never reported; the messages are go/printer's rendering of both function
/// types (parenthesized types unwrapped, a lone unnamed result bare, a
/// multi-line list kept as written, comments dropped).
#[test]
fn gocritic_param_type_combine_matches_golden() {
    let golden = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../compat/golden/cases/gocritic-param-type-combine/expected.golden"),
    )
    .expect("golden case gocritic-param-type-combine");
    let mut want: Vec<(i64, i64, String)> = golden
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .filter_map(|l| {
            let mut parts = l.splitn(6, ':');
            let (_f, line, col, _linter, _sev, text) =
                (parts.next()?, parts.next()?, parts.next()?, parts.next()?, parts.next()?, parts.next()?);
            Some((line.parse().unwrap(), col.parse().unwrap(), text.to_string()))
        })
        .collect();
    want.sort();
    assert_eq!(want.len(), 32, "golden keys");

    let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic/ptc", "param_type_combine.go");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut bag = guff_analysis::SettingsBag::new();
    bag.insert(
        "gocritic",
        guff_style::GocriticOptions {
            disable_all: true,
            enabled_checks: vec!["paramTypeCombine".into()],
            ..Default::default()
        },
    );
    let diags = support::run_analyzer_diagnostics_with_settings(
        gocritic(),
        &pkg,
        &guff_runner::RunnerOptions { settings: Arc::new(bag), ..Default::default() },
    );
    let mut got: Vec<(i64, i64, String)> = diags
        .iter()
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column, d.message.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r"))
        })
        .collect();
    got.sort();
    assert_eq!(got, want);
}

/// deferInLoop, sloppyReassign and typeUnparen against the golden case:
/// the walkers' reach and the go/printer rendering, comments included.
#[test]
fn gocritic_walkers_match_golden() {
    let golden = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../compat/golden/cases/gocritic-walkers/expected.golden"),
    )
    .expect("golden case gocritic-walkers");
    let mut total = 0;
    for name in ["walkers_defer.go", "walkers_sloppy.go", "walkers_unparen.go"] {
        let mut want: Vec<(i64, i64, String)> = golden
            .lines()
            .filter(|l| l.starts_with(&format!("{name}:")))
            .map(|l| {
                let p: Vec<&str> = l.splitn(6, ':').collect();
                (p[1].parse().unwrap(), p[2].parse().unwrap(), p[5].to_string())
            })
            .collect();
        want.sort();
        total += want.len();

        let pkg = support::typecheck_fixture("gocritic", "example.com/gocritic/walkers", name);
        let fset = pkg.fset.clone().expect("fixture has a FileSet");
        let mut bag = guff_analysis::SettingsBag::new();
        bag.insert(
            "gocritic",
            guff_style::GocriticOptions {
                disable_all: true,
                enabled_checks: vec![
                    "deferInLoop".into(),
                    "sloppyReassign".into(),
                    "typeUnparen".into(),
                ],
                ..Default::default()
            },
        );
        let diags = support::run_analyzer_diagnostics_with_settings(
            gocritic(),
            &pkg,
            &guff_runner::RunnerOptions { settings: Arc::new(bag), ..Default::default() },
        );
        let mut got: Vec<(i64, i64, String)> = diags
            .iter()
            .map(|d| {
                let p = fset.position(guff::position::Pos(d.pos as i64));
                (p.line, p.column, d.message.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r"))
            })
            .collect();
        got.sort();
        assert_eq!(got, want, "{name}");
    }
    assert_eq!(total, 173, "golden keys");
}

/// Every finding `checks` make on `name` against the golden `case`'s lines for
/// that file; returns how many there were.
fn assert_gocritic_matches_golden(case: &str, name: &str, checks: &[&str]) -> usize {
    let golden = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../compat/golden/cases/{case}/expected.golden")),
    )
    .expect("golden case");
    let mut want: Vec<(i64, i64, String)> = golden
        .lines()
        .filter(|l| l.starts_with(&format!("{name}:")))
        .map(|l| {
            let p: Vec<&str> = l.splitn(6, ':').collect();
            (p[1].parse().unwrap(), p[2].parse().unwrap(), p[5].to_string())
        })
        .collect();
    want.sort();

    let mut pkg = support::typecheck_fixture("gocritic", "example.com/gocritic/stmts", name);
    // go-critic is given the *host's* sizes, so the target's must not matter.
    Arc::make_mut(&mut pkg).types_sizes = guff_types::sizes_for("gc", "386");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut bag = guff_analysis::SettingsBag::new();
    bag.insert(
        "gocritic",
        guff_style::GocriticOptions {
            disable_all: true,
            enabled_checks: checks.iter().map(|c| c.to_string()).collect(),
            ..Default::default()
        },
    );
    let diags = support::run_analyzer_diagnostics_with_settings(
        gocritic(),
        &pkg,
        &guff_runner::RunnerOptions { settings: Arc::new(bag), ..Default::default() },
    );
    let mut got: Vec<(i64, i64, String)> = diags
        .iter()
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column, d.message.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r"))
        })
        .collect();
    got.sort();
    assert_eq!(got, want, "{name}");
    want.len()
}

/// The statement, local-definition and function walkers, `SizeOf` on generic
/// types (which used to panic) and the go/printer rendering.
#[test]
fn gocritic_stmt_residuals_match_golden() {
    let checks = [
        "builtinShadow",
        "evalOrder",
        "hugeParam",
        "initClause",
        "rangeExprCopy",
        "rangeValCopy",
        "returnAfterHttpError",
        "typeAssertChain",
        "typeSwitchVar",
        "unnecessaryDefer",
    ];
    let total: usize = ["stmt_defer.go", "stmt_misc.go", "stmt_shadow.go", "stmt_size.go"]
        .iter()
        .map(|f| assert_gocritic_matches_golden("gocritic-stmt-residuals", f, &checks))
        .sum();
    assert_eq!(total, 176, "golden keys");
}

/// Functions without a body: only paramTypeCombine looks at them.
#[test]
fn gocritic_bodyless_functions_match_golden() {
    let checks = [
        "builtinShadow",
        "captLocal",
        "hugeParam",
        "importShadow",
        "paramTypeCombine",
        "ptrToRefParam",
        "tooManyResultsChecker",
        "unnamedResult",
    ];
    let total = assert_gocritic_matches_golden("gocritic-bodyless", "bodyless.go", &checks);
    assert_eq!(total, 24, "golden keys");
}

/// What `analyzer` reports on one fixture as `(line, message)`, in the order it
/// reports it. Only messages containing `needle` are kept.
fn reported_in_order(
    analyzer: &'static guff_analysis::Analyzer,
    dir: &str,
    file: &str,
    settings: SettingsBag,
    needle: &str,
) -> Vec<(i64, String)> {
    let pkg = support::typecheck_fixture(dir, "example.com/order", file);
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let options = RunnerOptions { settings: Arc::new(settings), ..RunnerOptions::default() };
    support::run_analyzer_diagnostics_with_settings(analyzer, &pkg, &options)
        .into_iter()
        .filter(|d| d.message.contains(needle))
        .map(|d| (fset.position(guff::position::Pos(d.pos as i64)).line, d.message))
        .collect()
}

/// `uniq-by-line` and `max-same-issues` keep the findings reported first, so a
/// check that reports by ranging over a hash map keeps different ones on every
/// run. Upstream does range over a map in all of these; guff's order has to be
/// the same each time. With eight findings a random order passes once in 40,320
/// runs (G123 has five).
///
/// The part of the order upstream does fix is in the golden cases
/// `varnamelen-order` and `tagliatelle-order`.
#[test]
fn findings_come_in_source_order() {
    use guff_style::IfaceOptions;

    let none = SettingsBag::new;
    let iface_check = |name: &str| {
        let mut bag = SettingsBag::new();
        bag.insert(
            "iface",
            IfaceOptions {
                enable: vec![name.into()],
                unused_exclude: String::new(),
                unusedmethod_exclude: String::new(),
            },
        );
        bag
    };
    let cases = [
        (gosec(), "gosec", "g602_unfold.go", none(), "G602:", 9),
        (gosec(), "gosec", "g118.go", none(), "G118:", 8),
        (gosec(), "gosec", "g123.go", none(), "G123:", 5),
        (varnamelen(), "varnamelen", "order.go", none(), "variable name", 8),
        (testifylint(), "testifylint", "order.go", none(), "require-error", 8),
        (modernize(), "modernize", "atomictypes_order.go", none(), "may be simplified", 8),
        (zerologlint(), "zerologlint", "order.go", none(), "", 8),
        (clickhouselint(), "clickhouselint", "order.go", none(), "chrowserrcheck", 8),
        (clickhouselint(), "clickhouselint", "order.go", none(), "chbatch", 8),
        (iface(), "iface", "order.go", iface_check("identical"), "identical", 8),
        (iface(), "iface", "order.go", iface_check("unused"), "unused", 8),
        (iface(), "iface", "order.go", iface_check("unusedmethod"), "unusedmethod", 8),
        (exhaustruct_v5(), "exhaustruct/v5", "order.go", none(), "conflicting directive", 8),
    ];
    let mut unordered = Vec::new();
    for (analyzer, dir, file, settings, needle, count) in cases {
        let got = reported_in_order(analyzer, dir, file, settings, needle);
        assert_eq!(got.len(), count, "{dir}/{file} {needle}: {got:?}");
        let lines: Vec<i64> = got.iter().map(|(line, _)| *line).collect();
        if !lines.is_sorted() {
            unordered.push(format!("{dir}/{file} {needle}: {lines:?}"));
        }
    }
    assert!(unordered.is_empty(), "{unordered:#?}");
}

/// gocritic sorts its findings by line, so only those of one line can come in a
/// random order.
#[test]
fn gocritic_dup_import_orders_the_findings_of_one_line() {
    use guff_style::GocriticOptions;

    let mut bag = SettingsBag::new();
    bag.insert(
        "gocritic",
        GocriticOptions {
            enabled_checks: vec!["dupImport".into()],
            ..GocriticOptions::default()
        },
    );
    let options = RunnerOptions { settings: Arc::new(bag), ..RunnerOptions::default() };
    let pkg = support::typecheck_fixture("gocritic", "example.com/order", "dup_import_line.go");
    let got: Vec<u32> = support::run_analyzer_diagnostics_with_settings(gocritic(), &pkg, &options)
        .into_iter()
        .filter(|d| d.message.contains("package is imported"))
        .map(|d| d.pos)
        .collect();
    assert_eq!(got.len(), 10, "{got:?}");
    assert!(got.is_sorted(), "{got:?}");
}

/// Upstream looks for one name after the other, so two findings of one name are
/// never separated. The names come from a map there; sorted here.
#[test]
fn bidichk_goes_through_the_names_in_a_fixed_order() {
    let got = reported_in_order(bidichk(), "bidichk", "order.go", SettingsBag::new(), "");
    assert_eq!(got.len(), 9, "{got:?}");
    assert!(got.is_sorted_by_key(|(_, message)| message.clone()), "{got:?}");
}

/// All on one tag: `extended-rules` first, then `rules`, each by key.
#[test]
fn tagliatelle_takes_extended_rules_first_and_keys_in_order() {
    use guff_style::TagliatelleOptions;

    let rules = |keys: &[&str]| keys.iter().map(|k| (k.to_string(), "snake".to_string())).collect();
    let mut bag = SettingsBag::new();
    bag.insert(
        "tagliatelle",
        TagliatelleOptions {
            rules: rules(&["k0", "k1", "k2", "k3"]),
            extended_rules: rules(&["k4", "k5", "k6", "k7"]),
            ..TagliatelleOptions::default()
        },
    );
    let got = reported_in_order(tagliatelle(), "tagliatelle", "order.go", bag, "");
    let keys: Vec<&str> = got.iter().map(|(_, m)| m.split('(').next().unwrap()).collect();
    assert_eq!(keys, ["k4", "k5", "k6", "k7", "k0", "k1", "k2", "k3"], "{got:?}");
}
