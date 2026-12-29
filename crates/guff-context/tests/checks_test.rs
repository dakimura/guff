mod support;

use std::sync::Arc;

use guff_analysis::SettingsBag;
use guff_context::{bodyclose, contextcheck, fatcontext, noctx, sqlclosecheck, BodycloseOptions};
use guff_runner::RunnerOptions;

#[test]
fn noctx_flags_http_new_request() {
    let dir = support::testdata("noctx");
    let pkg = support::typecheck_pkg("example.com/noctx", &dir.join("bad.go"));
    let messages = support::run_analyzer(noctx(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("NewRequest") && m.contains("NewRequestWithContext")),
        "{messages:?}"
    );
}

#[test]
fn noctx_allows_new_request_with_context() {
    let dir = support::testdata("noctx");
    let pkg = support::typecheck_pkg("example.com/noctx/ok", &dir.join("ok.go"));
    assert!(
        support::run_analyzer(noctx(), &pkg).is_empty(),
        "{:?}",
        support::run_analyzer(noctx(), &pkg)
    );
}

#[test]
fn fatcontext_flags_nested_context_in_loop() {
    let dir = support::testdata("fatcontext");
    let pkg = support::typecheck_pkg("example.com/fatcontext", &dir.join("bad.go"));
    let messages = support::run_analyzer(fatcontext(), &pkg);
    assert_eq!(messages, vec!["nested context in loop"], "{messages:?}");
}

/// fatcontext v0.10.1's `getSuggestedFixes`: one edit over the whole
/// statement (`assignStmt.Pos()`..`End()`), its text a `go/printer` copy with
/// `Tok: token.DEFINE`. The texts are golangci-lint 2.16.0's json
/// `SuggestedFixes[].TextEdits[].NewText`, byte for byte; the edit range is
/// asserted against the statement's own source span.
#[test]
fn fatcontext_fix_reprints_the_whole_statement() {
    let dir = support::testdata("fatcontext");
    let path = dir.join("fix_render.go");
    let pkg = support::typecheck_pkg("example.com/fatcontext/fix", &path);
    let src = std::fs::read_to_string(&path).unwrap();
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, String, String, String)> = support::run_analyzer_diagnostics(fatcontext(), &pkg)
        .into_iter()
        .map(|d| {
            assert_eq!(d.suggested_fixes.len(), 1, "{d:?}");
            let fix = &d.suggested_fixes[0];
            assert_eq!(fix.text_edits.len(), 1, "{d:?}");
            let e = &fix.text_edits[0];
            assert_eq!((e.pos, e.end), (d.pos, d.end), "edit spans the statement");
            let base = fset.file(guff::position::Pos(d.pos as i64)).expect("file").base() as u32;
            let replaced = src[(e.pos - base) as usize..(e.end - base) as usize].to_string();
            (
                fset.position(guff::position::Pos(d.pos as i64)).line,
                fix.message.clone(),
                e.new_text.clone(),
                replaced,
            )
        })
        .collect();
    got.sort();
    let lines: Vec<(i64, &str, &str)> = got.iter().map(|(l, m, t, _)| (*l, m.as_str(), t.as_str())).collect();
    let m = "replace `=` with `:=`";
    assert_eq!(
        lines,
        vec![
            (13, m, "ctx := context.WithValue(ctx,\n\tfixKey{}, i)"),
            (20, m, "ctx := context.WithValue(ctx, fixKey{}, i)"),
            (26, m, "ctx := context.WithValue(\n\tctx,\n\tfixKey{},\n\ti,\n)"),
            (36, m, "ctx := (context.WithValue(ctx, fixKey{}, i))"),
            (42, m, "ctx := context.WithValue(ctx, fixKey{}, struct {\n\tA int\n}{i})"),
            (50, m, "ctx := context.WithValue(ctx,\n\tfixKey{}, 1)"),
        ],
    );
    // The replaced range is the statement itself, trailing comment excluded.
    assert_eq!(got[1].3, "ctx = context.WithValue(ctx /* c */, fixKey{}, i)");
}

#[test]
fn fatcontext_asks_whether_the_variable_was_declared_inside_the_node() {
    // `isWithinLoop` — the badly named predicate behind every category — is
    // asked with the node the report would be attributed to, and for an
    // assignment written in a plain function body that node is the `FuncDecl`.
    // A `context.Context` parameter's scope *is* the function body, so it lies
    // inside its own declaration and upstream leaves it alone. guff's span
    // helper had arms for `ForStmt`, `RangeStmt` and `FuncLit` and none for
    // `FuncDecl` — the node had been added to the body lookup for the
    // struct-pointer category and not here — so the predicate answered "not
    // within" for every one of them (prometheus, 14 findings).
    //
    // Twelve shapes: the eight that must stay silent are the assertion, and the
    // three that fire are what proves the predicate is still being asked.
    let dir = support::testdata("fatcontext");
    let pkg = support::typecheck_pkg("example.com/fatcontext/scope", &dir.join("scope.go"));
    let messages = support::run_analyzer(fatcontext(), &pkg);
    assert_eq!(
        messages,
        vec![
            // packageVarAtTopLevel
            "nested context in function literal",
            // paramInLoop, packageVarInLoop
            "nested context in loop",
            "nested context in loop",
        ],
        "{messages:?}"
    );
}

#[test]
fn fatcontext_allows_shadowing_define() {
    let dir = support::testdata("fatcontext");
    let pkg = support::typecheck_pkg("example.com/fatcontext/ok", &dir.join("ok.go"));
    assert!(
        support::run_analyzer(fatcontext(), &pkg).is_empty(),
        "{:?}",
        support::run_analyzer(fatcontext(), &pkg)
    );
}

#[test]
fn bodyclose_flags_missing_close() {
    let dir = support::testdata("bodyclose");
    let pkg = support::typecheck_pkg("example.com/bodyclose", &dir.join("bad.go"));
    let messages = support::run_analyzer(bodyclose(), &pkg);
    // An exact count, not `>= 5`: a floor passes while every shape but one
    // stops reporting, which is how the `//nolint:unparam` sibling defect in
    // unparam survived a green suite.
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.contains("response body must be closed"))
            .count(),
        BODYCLOSE_BAD_SHAPES,
        "{messages:?}"
    );
}

/// Every reporting shape in `testdata/bodyclose/bad.go` — the same keys
/// `compat/golden/cases/bodyclose` pins against golangci-lint. Raise it when
/// the fixture grows; a drop is a shape that stopped reporting.
///
/// Eleven of the twenty-five are the merge shapes: two stores to one variable
/// are two SSA values, and the second kills the first only when it dominates
/// it. The ones that merge instead reach a `*ssa.Phi` and a single close
/// settles them all — those live in `ok.go`.
///
/// Four are the shadow shapes (2026-09-06): a func literal declaring its own
/// `resp` is not a capture of the outer one. They are pinned per-shape in
/// `bodyclose_a_literal_declaring_the_name_is_not_a_capture` as well, so a
/// regression that silences them again cannot be papered over by lowering this
/// number.
const BODYCLOSE_BAD_SHAPES: usize = 25;

/// `isClosureCalled` counts an `*ssa.Call` or `*ssa.Defer` referrer of the
/// `MakeClosure` — never an `*ssa.Go`. With `called == false` every arm of
/// `calledInFunc` ends in `!called`, so a response a goroutine touches is open
/// whatever the closure does and whatever the caller writes afterwards.
///
/// Pinned as the set of report positions — every message here is the same
/// string, so a count holds for the wrong functions. Eight reports and seven
/// silent shapes in the first half: a called literal, a deferred one, a called
/// one that closes nothing, a literal passed as an argument (to `run` and to
/// `t.Cleanup`), one held in a local, and a goroutine that only sees the body.
/// vitess's `streamQuerylog` defers the close and then reads the body from a
/// goroutine — a real use-after-close that guff called handled.
///
/// The second half is the other side of the same rule: only the **first**
/// capture decides, and `go f(resp)` with no literal is skipped rather than
/// being a leak. dapr's `sserelay.go` defers a closing closure and *then*
/// reads the body from a goroutine; forcing every goroutine capture open
/// reported it, and six of the eight shapes added for it must stay silent.
#[test]
fn bodyclose_a_goroutine_closure_is_never_called() {
    let dir = support::testdata("bodyclose");
    let pkg = support::typecheck_pkg("example.com/bodyclose/goescape", &dir.join("goescape.go"));
    assert!(!pkg.ill_typed, "{:?}", pkg.errors);
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<i64> = support::run_analyzer_diagnostics(bodyclose(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("response body must be closed"))
        .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line)
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            29, 51, 64, 75, 89, 102, 112, 185, // the eight goroutine escapes
            257, // GoroutineBeforeDeferredClosure: the goroutine captured first
            277, // GoSinkAlone: `go goSink(resp)` skipped, nothing closes
        ],
        "DeferredClosureBeforeGoroutine (dapr) and the other five first-capture \
         shapes must stay silent: {got:?}"
    );
}

/// A response stored into a variable the closure does not own is settled by a
/// nested literal that *captures* it and is invoked — called, deferred, or
/// passed as an argument (`isClosureCalled` counts a `Call` or `Defer`
/// referrer of the `MakeClosure`, and `calledInFunc` then answers "not open").
/// It settles even when nothing closes the body, which is what datadog-agent's
/// ECS metadata client relies on. Eight shapes, five reports: the three silent
/// ones are the deferred capture with a close, the same without one, and the
/// capture called on the spot.
#[test]
fn bodyclose_a_captured_free_variable_is_settled_by_an_invoked_closure() {
    let dir = support::testdata("bodyclose");
    let pkg = support::typecheck_pkg("example.com/bodyclose/freevar", &dir.join("freevar.go"));
    assert!(!pkg.ill_typed, "{:?}", pkg.errors);
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<i64> = support::run_analyzer_diagnostics(bodyclose(), &pkg)
        .into_iter()
        .filter(|d| d.message.contains("response body must be closed"))
        .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line)
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            29,  // no capturing literal at all
            45,  // the closure is called directly
            60,  // the closure is never called
            74,  // nothing closes the body, no capture either
            128, // the capturing literal is never invoked
        ],
        "the deferred captures (with and without a close) and the immediately \
         called one must stay silent: {got:?}"
    );
}

/// A func literal that declares its own `resp` does not capture the outer one.
///
/// Upstream reaches a closure through an `*ssa.MakeClosure` over a *free
/// variable*, so a variable the literal declares is a different object that
/// merely shares a name. guff matched on the name alone, so any literal
/// anywhere in the same function declaring `resp` / `r` silenced the response
/// — boundary's `internal/cmd/commands/server` lost all sixteen of its
/// bodyclose findings that way, every one of them written as
/// `c.Do(func() *http.Request { r, err := http.NewRequest(...); return r }())`.
///
/// The fixture holds six shapes: four that must report (the literal returns the
/// shadowing name, returns a copy of it, shadows from an unrelated literal, and
/// shadows in a plain block) and two that must stay silent (a literal using the
/// outer response, and a shadowing literal followed by a capturing one). Both
/// halves matter: a fix that simply stopped settling on literals would clear
/// the four and break the two.
/// Upstream skips a function whole when one of its results *is* a
/// `*net/http.Response`:
///
/// ```go
/// FuncLoop:
/// for _, f := range funcs {
///     // skip if the function is just referenced
///     for i := 0; i < f.Signature.Results().Len(); i++ {
///         if f.Signature.Results().At(i).Type().String() == r.resTyp.String() {
///             continue FuncLoop
///         }
///     }
/// ```
///
/// `resTyp` is `*net/http.Response` and the comparison is on the resolved type.
/// guff answered it on the syntax — "a result whose type is spelled `Response`"
/// — and so skipped every function returning any type of that name from any
/// package. boundary's `internal/clientcache/internal/client` returns
/// `(*api.Response, error)` from `Get` and `Post`, and lost the leak in both.
///
/// Eight shapes. Four must report: a result type named `Response` from another
/// package, the same body with a result type named anything else, a *local*
/// type named `Response`, and an `http.Response` returned **by value** (upstream
/// compares against the pointer). Four must stay silent, and they are the half
/// that keeps the skip itself honest — upstream drops an unrelated leak in a
/// function that returns a response, and scans every result position, the second
/// and the named ones included. A fix that deleted the skip rather than
/// correcting its predicate would light all four.
#[test]
fn bodyclose_skips_a_function_by_result_type_not_by_result_name() {
    let dir = support::testdata("bodyclose");
    let pkg = support::typecheck_pkg(
        "example.com/bodyclose/resultskip",
        &dir.join("resultskip.go"),
    );
    assert!(!pkg.ill_typed, "{:?}", pkg.errors);
    let messages = support::run_analyzer(bodyclose(), &pkg);
    assert_eq!(
        messages.len(),
        4,
        "four leaks report, four handovers stay silent: {messages:?}"
    );
}

/// Two responses under one name are two responses.
///
/// This walk is an AST walk, so the only handle it has on `resp.Body.Close()`
/// is the name — and it merged every binding of that name that no branch
/// killed, on the grounds that sibling arms reach one `ssa.Phi`. That is true
/// of one variable assigned twice. It is not true of two `:=`, which are two
/// `Alloc`s upstream with no path carrying both, so no `Phi` ever joins them
/// and a close on the second says nothing about the first.
///
/// beats' `authenticator_test.go` binds one `resp` from `rt.RoundTrip` and
/// another from `client.Get` in two `if` bodies of one `t.Run` closure and
/// closes only the second; the first leak was silent, and only the
/// `//nolint:bodyclose` sitting on it — reported unused — showed it.
///
/// Asserted as the set of report positions. Every message in this file is the
/// same string, so a count is true of any subset of the same size and says
/// nothing about *which* binding reported; four of the fourteen functions must
/// produce nothing at all, which no count can express. Both halves matter: the
/// last four are one variable really assigned twice — an `if`/`else`, a `:=`
/// then `=`, and a loop — which upstream does join, so a fix that simply
/// stopped merging would light all of them. Measured against golangci-lint
/// 2.12.2 (bodyclose v0.1.0) on this same file.
#[test]
fn bodyclose_two_bindings_of_one_name_are_two_responses() {
    let dir = support::testdata("bodyclose");
    let pkg = support::typecheck_pkg("example.com/bodyclose/siblings", &dir.join("siblings.go"));
    assert!(!pkg.ill_typed, "{:?}", pkg.errors);
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64)> = support::run_analyzer_diagnostics(bodyclose(), &pkg)
        .into_iter()
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column)
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (25, 24),  // siblingFirstOpen: the binding with no close
            (48, 24),  // siblingSecondOpen: the same pair, order swapped
            (57, 22),  // siblingBothOpen: both
            (61, 22),
            (82, 22),  // ifElseDistinct: the `if` arm; the `else` arm closes
            (94, 23),  // siblingInLoop: the pair inside a loop body
            (107, 21), // blockShadowOuterOpen: the outer one
            (120, 22), // blockShadowInnerOpen: the inner one
            (127, 21), // varShadow: a shadowing `var` is a binding too
            (139, 22), // reusedForNonResponse: the name reused for a string
        ],
        "siblingBothClosed, oneVarIfElse, oneVarRedefined and oneVarInLoop \
         must stay silent: {got:?}"
    );
}

#[test]
fn bodyclose_a_literal_declaring_the_name_is_not_a_capture() {
    let dir = support::testdata("bodyclose");
    let pkg = support::typecheck_pkg("example.com/bodyclose/shadow", &dir.join("shadow.go"));
    assert!(!pkg.ill_typed, "{:?}", pkg.errors);
    let messages = support::run_analyzer(bodyclose(), &pkg);
    assert_eq!(
        messages.len(),
        4,
        "four leaks report, two closers stay silent: {messages:?}"
    );
}

/// A `CallExpr` the AST spells but go/ssa does not.
///
/// Upstream matches `*ssa.Call` instructions, so it is never offered a
/// conversion — `(*http.ResponseWriter)(nil)` lowers to a `ChangeType`, not a
/// call — and a call whose result has its `Body` closed in the same expression
/// is settled by the referrer walk, which finds the `FieldAddr` for `Body` and
/// the `Close` on it.
///
/// guff reported four things here that upstream does not. Note the two
/// conversions: keying the fix on the *name* `ResponseWriter` — the shape
/// boundary happens to write — would leave `(*http.Response)(nil)` reporting,
/// and that one looks correct at a glance.
///
/// Two shapes must survive: a *second* call in the same chain is a second
/// value, still unclosed, and an ordinary leak keeps the file from passing by
/// being silent.
#[test]
fn bodyclose_ignores_conversions_and_calls_closed_in_place() {
    let dir = support::testdata("bodyclose");
    let pkg = support::typecheck_pkg("example.com/bodyclose/inplace", &dir.join("inplace.go"));
    assert!(!pkg.ill_typed, "{:?}", pkg.errors);
    let messages = support::run_analyzer(bodyclose(), &pkg);
    assert_eq!(
        messages.len(),
        2,
        "two leaks report, two conversions and one in-place close stay silent: {messages:?}"
    );
}

/// bodyclose's `isCloseCall` `*ssa.ChangeInterface` arm.
///
/// `defer closing(resp.Body, tag)` converts the body to `io.Closer`, and
/// upstream walks *that* value's referrers for a `*ssa.Defer` whose callee
/// contains a call to `(io.Closer).Close`. beats writes it in
/// `libbeat/esleg/eslegclient/connection.go:512`, and guff reported the
/// response as leaked.
///
/// The four that still report are what keeps the arm from swallowing
/// everything: a non-deferred call (the referrer is a `Call`, not a `Defer`,
/// and upstream reports it too — measured), an `io.ReadCloser` parameter and an
/// `any` parameter (no conversion to `io.Closer` happens), and a callee that
/// takes an `io.Closer` and does not close it.
#[test]
fn bodyclose_settles_a_body_deferred_to_an_io_closer() {
    let dir = support::testdata("bodyclose");
    let pkg = support::typecheck_pkg("example.com/bodyclose/closerarg", &dir.join("closerarg.go"));
    assert!(!pkg.ill_typed, "{:?}", pkg.errors);
    let messages = support::run_analyzer(bodyclose(), &pkg);
    assert_eq!(
        messages.len(),
        4,
        "three deferred closers stay silent, four shapes still report: {messages:?}"
    );
}

/// `isHeadCall` (bodyclose 8bb60b19bea4, golangci-lint 2.16.0): a call whose
/// static callee is `net/http.Head` or `(*net/http.Client).Head` is not a
/// response source. The callee's *function* name decides, so the method
/// value (`Head$bound`) and method expression (`Head$thunk`) wrappers still
/// report, as do a non-Client `Head` and this package's own `Head` — all
/// measured against 2.16.0, which reports exactly these lines.
#[test]
fn bodyclose_exempts_only_net_http_head_callees() {
    let dir = support::testdata("bodyclose");
    let pkg = support::typecheck_pkg("example.com/bodyclose/head", &dir.join("head.go"));
    assert!(!pkg.ill_typed, "{:?}", pkg.errors);
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<i64> = support::run_analyzer_diagnostics(bodyclose(), &pkg)
        .into_iter()
        .map(|d| fset.position(guff::position::Pos(d.pos as i64)).line)
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            23, // method value `c.Head` (`Head$bound`)
            32, // method expression `(*http.Client).Head` (`Head$thunk`)
            49, // `Head` of a type that is not http.Client
            57, // this package's own `Head`
            75, // the `http.Get` after an exempt `http.Head`
        ]
    );
}

#[test]
fn bodyclose_skips_packages_without_a_direct_net_http_import() {
    // Upstream's first act is
    // `analysisutil.LookupFromImports(pass.Pkg.Imports(), "net/http", "Response")`,
    // and `Imports()` is the package's *direct* imports. A package that only
    // reaches `*http.Response` through a dependency is not checked at all —
    // scaleway-cli's `internal/gotty`, which dials with `gorilla/websocket`.
    let dir = support::testdata("bodyclose");
    let pkg = support::typecheck_pkg("example.com/bodyclose/nohttp", &dir.join("nohttp.go"));
    assert!(!pkg.ill_typed, "{:?}", pkg.errors);
    let messages = support::run_analyzer(bodyclose(), &pkg);
    assert!(
        messages.is_empty(),
        "no direct net/http import: upstream checks nothing here: {messages:?}"
    );
}

#[test]
fn bodyclose_follows_the_referrers_of_the_response() {
    // Upstream decides with `isopen`, a walk over the response value's SSA
    // referrers. Six of its branches had no counterpart in guff's AST port:
    //
    //   * `getReqCall` accepts *any* call whose result mentions
    //     `*http.Response`, so a helper of this package is a candidate too, and
    //     a result nobody binds has no referrers — reported. guff only ever
    //     tracked assignments (connect-go, four times).
    //   * a store into a global is skipped outright ("referrers for globals are
    //     always nil"), and guff reported it.
    //   * a store into a field is settled by a close reached through that field.
    //   * a capture by a func literal is settled however the literal uses the
    //     body — `defer func() { io.Copy(io.Discard, resp.Body) }()` included,
    //     which guff read as a leak (connect-go's `bench_test.go`).
    //   * handing the response to a callee settles it only when that callee
    //     closes; guff treated every argument position as handing over
    //     ownership, which silenced `d.validateResponse(response)`.
    //
    // The six silent shapes are the assertion here; the four that fire are what
    // keeps the walk from simply going quiet.
    let dir = support::testdata("bodyclose");
    let pkg = support::typecheck_pkg("example.com/bodyclose/referrers", &dir.join("referrers.go"));
    let messages = support::run_analyzer(bodyclose(), &pkg);
    assert_eq!(messages.len(), 4, "{messages:?}");
    assert!(
        messages
            .iter()
            .all(|m| m == "response body must be closed"),
        "{messages:?}"
    );
}

/// A response stored into a **struct field** is settled by *any* closed body in
/// the same **basic block** — whichever response that body belongs to.
///
/// Upstream reaches the shape through `*ssa.Store` -> `*ssa.FieldAddr` and then
/// scans `f.Block().Instrs` for a `Body` load with a `Close` among its
/// referrers, without ever checking that the body it found is the one it is
/// deciding about. teleport's `lib/cloud/azure/errors_test.go` closes exactly
/// one body and carries the comment "The bodyclose linter trips if we don't
/// explicitly close the body, even though it's a no-op in this case"; that one
/// close settles all five of the responses the file builds, and guff reported
/// every one of them.
///
/// guff diverged in **both** directions, which is why the fixture holds both
/// halves. It over-reported every closed field store, and it *dropped*
/// `h.F = build()` entirely — an assignment to a field selector bound no name,
/// so no table ever held it and nothing reported it even with no close in
/// sight (line 273 below, the only miss in the group).
///
/// Asserted as the set of `(line, column)` positions: every message in this
/// file is the same string, so a count is true of any subset of the same size,
/// and eighteen of the shapes must produce *nothing*. Measured against
/// golangci-lint 2.12.2 (bodyclose v0.0.0-20260129054331) over 34 shapes, of
/// which these fifteen fire.
#[test]
fn bodyclose_settles_a_field_store_from_anywhere_in_its_block() {
    let dir = support::testdata("bodyclose");
    let pkg =
        support::typecheck_pkg("example.com/bodyclose/fieldblock", &dir.join("fieldblock.go"));
    assert!(!pkg.ill_typed, "{:?}", pkg.errors);
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64)> = support::run_analyzer_diagnostics(bodyclose(), &pkg)
        .into_iter()
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column)
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (182, 30), // FbOneNotClosed: nothing in the block closes anything
            (188, 31), // FbTwoNoneClosed
            (189, 31),
            (196, 31), // FbClosedInBranch: the close is in the `if`, its own block
            (197, 31),
            (207, 31), // FbSliceElemClosed: an IndexAddr is not a FieldAddr
            (213, 45), // FbMapValueClosed: nor is a MapUpdate
            (220, 31), // FbInLoopNotClosed
            (227, 31), // FbStoreInline: never bound, never closed
            (235, 30), // FbCloseAfterBranch: the store's block ends at the `if`
            (244, 30), // FbCloseAfterLoop
            (254, 30), // FbCloseAfterAndAnd: `&&` branches too
            (261, 30), // FbCloseInSwitchCase: a `case` body is its own block
            (273, 18), // FbFieldAssignNotClosed: the shape guff used to drop
            (282, 15), // FbTwoLocalsOneClosed: a plain local stays value-tracked
        ],
        "{got:?}"
    );
}

#[test]
fn bodyclose_allows_closed_and_returned() {
    let dir = support::testdata("bodyclose");
    let pkg = support::typecheck_pkg("example.com/bodyclose/ok", &dir.join("ok.go"));
    assert!(
        support::run_analyzer(bodyclose(), &pkg).is_empty(),
        "{:?}",
        support::run_analyzer(bodyclose(), &pkg)
    );
}

#[test]
fn bodyclose_check_consumption_requires_read() {
    let dir = support::testdata("bodyclose");
    let pkg = support::typecheck_pkg("example.com/bodyclose/settings", &dir.join("settings.go"));

    assert!(
        support::run_analyzer(bodyclose(), &pkg).is_empty(),
        "default should allow close-only: {:?}",
        support::run_analyzer(bodyclose(), &pkg)
    );

    let mut bag = SettingsBag::new();
    bag.insert(
        "bodyclose",
        BodycloseOptions {
            check_consumption: true,
        },
    );
    let messages = support::run_analyzer_with_settings(
        bodyclose(),
        &pkg,
        &RunnerOptions {
            settings: Arc::new(bag),
            ..RunnerOptions::default()
        },
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("response body must be closed and consumed")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .filter(|m| m.contains("closed and consumed"))
            .count()
            == 1,
        "only closedOnly should fail: {messages:?}"
    );
}

/// Reads the **isolate** fixture, which is also the golden case's source, so
/// the two gates cannot measure different files. The crate had its own
/// forty-six-line copy of `bad.go` that no compat tier ever ran, and the only
/// assertion on it was `>= 3` — a floor no defect can fail.
#[test]
fn sqlclosecheck_flags_missing_and_non_defer() {
    let pkg = support::typecheck_with_stubs_from(
        "example.com/sqlclosecheck",
        &support::isolate_fixture("sqlclosecheck", "bad.go"),
        &support::testdata("sqlclosecheck"),
    );
    let messages = support::run_analyzer(sqlclosecheck(), &pkg);
    let not_closed = messages
        .iter()
        .filter(|m| m.contains("Rows/Stmt/NamedStmt was not closed"))
        .count();
    let use_defer = messages
        .iter()
        .filter(|m| m.contains("Close should use defer"))
        .count();
    // Counted. Four of the not-closed are store destinations that are *not*
    // an `*ssa.FieldAddr` — a slice element, a map entry, a pointer
    // indirection, and a plain copy to another local, which is reported once
    // and not twice because only an `*ssa.Call` starts a value. The four
    // `FieldAddr` shapes beside them draw nothing.
    assert_eq!((not_closed, use_defer), (SQLCLOSE_NOT_CLOSED, 1), "{messages:?}");
}

/// Every "was not closed" shape in `compat/isolate/fixtures/sqlclosecheck/bad.go`
/// — the same keys `compat/golden/cases/sqlclosecheck` pins against
/// golangci-lint. A drop is a shape that stopped reporting.
///
/// 6 → 11 with vitess's five: the blank destination (`_, err := db.Query(…)`),
/// the two `return`s under a `defer`, and the slice and map literals beside the
/// struct literals that settle. The bare `db.Query(…)` statement, the
/// defer-free `return` and the three struct-literal shapes are silent and are
/// in the same file, so a gate that stopped distinguishing them would move this
/// number too.
const SQLCLOSE_NOT_CLOSED: usize = 11;

#[test]
fn sqlclosecheck_settles_a_phi_and_a_close_inside_a_returned_literal() {
    // Upstream decides on the SSA value: two assignments in the arms of an
    // `if` meet in one φ, and one close settles every edge into it. This port
    // tracks a name in a statement list, so the second assignment orphaned the
    // first and reported it — syncthing's `PrefixKV`, twice over. A
    // *sequential* reassignment is not that shape: the first really does lose
    // its rows, and upstream reports it even though a close follows the second.
    //
    // The close itself only counted when it sat in a `defer func(){ … }()` at
    // the site; `PrefixKV` hands the closure back instead. A capture on its own
    // settles nothing here, which is where this differs from bodyclose.
    let pkg = support::typecheck_with_stubs_from(
        "example.com/sqlclosecheck/branches",
        &support::isolate_fixture("sqlclosecheck", "branches.go"),
        &support::testdata("sqlclosecheck"),
    );
    let messages = support::run_analyzer(sqlclosecheck(), &pkg);
    // Two never-closed arms, the first of the sequential pair, and the capture
    // that never closes. `BranchesClosedAfter` and `ClosedInReturnedClosure`
    // are the two that must stay silent.
    assert_eq!(messages.len(), 4, "{messages:?}");
    assert!(
        messages
            .iter()
            .all(|m| m == "Rows/Stmt/NamedStmt was not closed"),
        "{messages:?}"
    );
}

#[test]
fn sqlclosecheck_allows_defer_return_and_pass() {
    let dir = support::testdata("sqlclosecheck");
    let pkg = support::typecheck_pkg("example.com/sqlclosecheck/ok", &dir.join("ok.go"));
    assert!(
        support::run_analyzer(sqlclosecheck(), &pkg).is_empty(),
        "{:?}",
        support::run_analyzer(sqlclosecheck(), &pkg)
    );
}

#[test]
fn contextcheck_flags_non_inherited_and_missing_ctx() {
    let dir = support::testdata("contextcheck");
    let pkg = support::typecheck_pkg("example.com/contextcheck", &dir.join("bad.go"));
    let messages = support::run_analyzer(contextcheck(), &pkg);
    // `badAssign` builds a context and never passes it anywhere, which is not a
    // finding — counting instead of `any(contains(..))` is what keeps that
    // third function measured.
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert_eq!(
        messages.iter().filter(|m| m.contains("Non-inherited new context")).count(),
        1,
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| *m == "Function `inner` should pass the context parameter"),
        "{messages:?}"
    );
}

#[test]
fn contextcheck_stops_at_a_replaced_context() {
    // Upstream's `collectCtxRef` returns `ok = false` the moment it reports a
    // non-inherited context, and `checkFuncWithCtx` then returns: a function
    // that threw its own context away is asked nothing more, so the callee
    // chains it would otherwise be told about stay silent. guff kept going and
    // invented them (scaleway-cli `core/bootstrap.go:252`, where line 205 is
    // `ctx = context.Background() //nolint: contextcheck`).
    //
    // Seven shapes, and which of the two diagnostics each one produces is the
    // point: a *store* or a *phi* silences the chain, a bare call on a
    // replaced register does not.
    let dir = support::testdata("contextcheck_reassign");
    let pkg = support::typecheck_pkg(
        "example.com/contextcheck_reassign",
        &dir.join("reassign.go"),
    );
    let messages = support::run_analyzer(contextcheck(), &pkg);
    assert_eq!(messages.len(), 7, "{messages:?}");
    let chain = "Function `helper` should pass the context parameter";
    let fresh = "Non-inherited new context, use function like `context.WithXXX` instead";
    // NoReassign, ReassignPlain, ReassignInherited.
    assert_eq!(messages.iter().filter(|m| *m == chain).count(), 3, "{messages:?}");
    // ReassignPlain's own call, then Phi / Captured / Loop.
    assert_eq!(messages.iter().filter(|m| *m == fresh).count(), 4, "{messages:?}");
}

#[test]
fn contextcheck_skips_bound_method_values() {
    // `install(c.Complete)` builds go/ssa's `$bound` closure target, a function
    // distinct from the method, and `RelString` keeps the suffix. contextcheck
    // leans on that: the suffixed key has no verdict, so a method handed to a
    // library never drags its own chain into the caller. guff built the fact
    // key from the method *object* alone, dropped the suffix, and reported.
    // The method expression (`$thunk`) is the same story; only the direct call
    // is a finding.
    let dir = support::testdata("contextcheck_boundmethod");
    let pkg = support::typecheck_pkg(
        "example.com/contextcheck_boundmethod",
        &dir.join("bound.go"),
    );
    let messages = support::run_analyzer(contextcheck(), &pkg);
    assert_eq!(
        messages,
        vec!["Function `Complete->autoComplete` should pass the context parameter"],
        "{messages:?}"
    );
}

#[test]
fn contextcheck_reads_its_own_nolint_doc_directive() {
    // This is upstream's `docFlag`, not golangci-lint's `//nolint` processor:
    // a skipped function records no verdict at all, so its *callers* fall
    // silent too — somewhere the processor would never have reached. Five
    // shapes pin the regexp `^//\s?nolint:` and the `contextcheck` substring:
    // no space and one space skip, another linter's directive, a space before
    // the colon, and a plain doc comment do not.
    let dir = support::testdata("contextcheck_docflag");
    let pkg = support::typecheck_pkg(
        "example.com/contextcheck_docflag",
        &dir.join("docflag.go"),
    );
    let messages = support::run_analyzer(contextcheck(), &pkg);
    assert_eq!(messages.len(), 3, "{messages:?}");
    for name in ["notSkippedOtherLinter", "notSkippedSpacedColon", "plainDoc"] {
        let want = format!("Function `{name}` should pass the context parameter");
        assert!(messages.iter().any(|m| *m == want), "{want}: {messages:?}");
    }
}

#[test]
fn contextcheck_req_has_ctx_directive_makes_an_entry() {
    // `// @contextcheck(req_has_ctx)` promotes any function taking an
    // `*http.Request` to a handler, without the canonical two-parameter shape.
    // Without it the same function is an ordinary no-context callee, and the
    // finding moves to its caller.
    let dir = support::testdata("contextcheck_reqctx");
    let pkg =
        support::typecheck_pkg("example.com/contextcheck_reqctx", &dir.join("reqctx.go"));
    let messages = support::run_analyzer(contextcheck(), &pkg);
    assert_eq!(messages.len(), 3, "{messages:?}");
    let handler = "Non-inherited new context, use function like `context.WithXXX` or `r.Context` instead";
    // TaggedHandler (directive) and CanonicalHandler (shape).
    assert_eq!(messages.iter().filter(|m| *m == handler).count(), 2, "{messages:?}");
    assert!(
        messages
            .iter()
            .any(|m| m == "Function `PlainRequest` should pass the context parameter"),
        "{messages:?}"
    );
}

#[test]
fn contextcheck_ignores_a_fresh_context_that_goes_nowhere() {
    // `context.Background()` returns a context, so upstream classifies the call
    // as ctx-*out* and skips it outright — building one and dropping it is not
    // a finding. guff carried an extra guard that matched the callee by name
    // and condemned the function; only the closure that actually captures the
    // context is reported.
    let dir = support::testdata("contextcheck_background");
    let pkg = support::typecheck_pkg(
        "example.com/contextcheck_background",
        &dir.join("background.go"),
    );
    let messages = support::run_analyzer(contextcheck(), &pkg);
    assert_eq!(
        messages,
        vec!["Function `bgToClosure` should pass the context parameter"],
        "{messages:?}"
    );
}

#[test]
fn contextcheck_flags_closure_chain_like_helm() {
    // Mirrors helm's GetNewReplicaSet -> RsListFromClient -> $closure(Background)
    // pattern: a no-ctx helper builds a closure that passes context.Background
    // into a ctx-taking API; callers with ctx must be told to pass it down.
    let dir = support::testdata("contextcheck_closure");
    let pkg = support::typecheck_pkg(
        "example.com/contextcheck_closure",
        &dir.join("closure.go"),
    );
    let messages = support::run_analyzer(contextcheck(), &pkg);
    assert!(
        messages
            .iter()
            .any(|m| m.contains("should pass the context parameter")),
        "{messages:?}"
    );
}

#[test]
fn contextcheck_ignores_noncapturing_closure_return() {
    // The same chain as the test above with the capture removed, which is the
    // whole difference: with no free variables go/ssa returns the bare
    // `*ssa.Function` and emits no `MakeClosure`, and upstream's `getCtxType`
    // answers only for calls and closures — a `return fn` is not followed, so
    // neither tool reports here. guff used to follow it, which cost a finding
    // nothing upstream produces on every non-capturing literal handed back
    // from a helper.
    let dir = support::testdata("contextcheck_nocapture");
    let pkg = support::typecheck_pkg(
        "example.com/contextcheck_nocapture",
        &dir.join("nocapture.go"),
    );
    let messages = support::run_analyzer(contextcheck(), &pkg);
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn contextcheck_flags_capturing_closures_in_a_ctx_function() {
    // A func literal that captures anything becomes a `MakeClosure`, and
    // go/ssa emits that instruction with no position — so the only way a
    // diagnostic on it can land anywhere is the callee's own position.
    // Five literals here, one per way of reaching one: defer, go, immediate
    // call, assignment, and the non-capturing form that keeps its call's
    // position instead.
    let dir = support::testdata("contextcheck");
    let pkg = support::typecheck_pkg(
        "example.com/contextcheck_closures",
        &dir.join("closures.go"),
    );
    let messages = support::run_analyzer(contextcheck(), &pkg);
    assert_eq!(messages.len(), 5, "{messages:?}");
    for name in ["deferred", "spawned", "immediate", "assigned", "nocapture"] {
        let want = format!("Function `{name}$1->helper` should pass the context parameter");
        assert!(messages.iter().any(|m| *m == want), "{want}: {messages:?}");
    }
}

#[test]
fn contextcheck_accepts_http_request_context() {
    // `(*http.Request).Context` is a concrete method, so SSA emits a static
    // call with no interface method. Matching only on the invoke-mode method
    // made guff flag every canonical http.HandlerFunc body.
    let dir = support::testdata("contextcheck_httphandler");
    let pkg = support::typecheck_pkg("example.com/contextcheck/http/ok", &dir.join("ok.go"));
    let messages = support::run_analyzer(contextcheck(), &pkg);
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn contextcheck_still_flags_background_in_http_handler() {
    let dir = support::testdata("contextcheck_httphandler");
    let pkg = support::typecheck_pkg("example.com/contextcheck/http/bad", &dir.join("bad.go"));
    let messages = support::run_analyzer(contextcheck(), &pkg);
    assert!(
        messages.iter().any(|m| m.contains("Non-inherited new context")),
        "context.Background() in a handler is still a finding: {messages:?}"
    );
}

#[test]
fn contextcheck_allows_inherited_context() {
    let dir = support::testdata("contextcheck");
    let pkg = support::typecheck_pkg("example.com/contextcheck/ok", &dir.join("ok.go"));
    assert!(
        support::run_analyzer(contextcheck(), &pkg).is_empty(),
        "{:?}",
        support::run_analyzer(contextcheck(), &pkg)
    );
}

/// A closure is filed under its parent's name, not under `"run$1"`.
///
/// `(*ssa.Function).RelString(nil)` — the key for both the entry memo and the
/// exported fact — qualifies an anonymous function by its parent:
///
/// ```text
/// if f.parent != nil {
///     parent := f.parent.RelString(from)
///     for i, anon := range f.parent.AnonFuncs {
///         if anon == f { return fmt.Sprintf("%s$%d", parent, 1+i) }
///     }
///     return f.name // should never happen
/// }
/// ```
///
/// guff returned the bare `Function.name`, so **every `run` method in a package
/// shared one key**. The fixture has three, and only the first captures a
/// context: with a shared key the other two inherited `EntryWithCtx` and guff
/// reported all three. k6's `internal/cmd` has five `run` methods, and that is
/// how `(*cmdCloudRun).run`'s closure came to report a chain upstream never
/// reaches (`cloud_run.go:151`).
#[test]
fn contextcheck_keys_a_closure_by_its_parent() {
    let dir = support::testdata("contextcheck_anonkey");
    let pkg = support::typecheck_pkg(
        "example.com/contextcheck_anonkey",
        &dir.join("anonkey.go"),
    );
    let messages = support::run_analyzer(contextcheck(), &pkg);
    // One: the closure of the method that has a context to pass down.
    assert_eq!(
        messages,
        vec!["Function `chainTop->chainMiddle->chainBottom` should pass the context parameter"],
        "{messages:?}"
    );
}

/// The stores of a replaced context sit in a set, upstream too. Golangci's
/// limits keep what is reported first, so guff's order has to be the same on
/// every run.
#[test]
fn contextcheck_reports_replaced_contexts_in_source_order() {
    let dir = support::testdata("contextcheck");
    let pkg = support::typecheck_pkg("example.com/contextcheck/order", &dir.join("order.go"));
    let got = support::run_analyzer_diagnostics(contextcheck(), &pkg);
    assert_eq!(got.len(), 8, "{got:?}");
    assert!(got.is_sorted_by_key(|d| d.pos), "{got:?}");
}
