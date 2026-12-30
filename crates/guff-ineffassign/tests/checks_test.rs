mod support;

use guff_ineffassign::analyzer;

#[test]
fn ineffassign_does_not_track_a_dot_imported_variable() {
    // Upstream keys its variable table on `*ast.Object`, which the parser fills
    // in — so an identifier it cannot resolve within the file has a nil `Obj`
    // and is never tracked at all. A dot-imported name is exactly that. guff
    // resolved identifiers through the type checker, which does know the name,
    // and reported an assignment to another package's variable as an
    // ineffectual assignment to a local (velero's `ReportData`, reached through
    // `. "github.com/vmware-tanzu/velero/test"`).
    //
    // The local that shadows the same name is the control: it still reports, so
    // the fix is "not this object", not "not this name".
    let dir = support::testdata("dotimport");
    let pkg = support::typecheck_with_deps(
        "example.com/ineffassign/dotimport/user",
        &dir.join("user/user.go"),
        &[(
            "example.com/ineffassign/dotimport/shared",
            &dir.join("shared/shared.go"),
        )],
    );
    let messages = support::run_analyzer(guff_ineffassign::analyzer(), &pkg);
    assert_eq!(
        messages,
        vec!["ineffectual assignment to Shared"],
        "{messages:?}"
    );
}

#[test]
fn ineffassign_flags_if_branch_dead_store() {
    let dir = support::testdata("basic");
    let pkg = support::typecheck_pkg("example.com/ineffassign/if_bad", &dir.join("if_bad.go"));
    let messages = support::run_analyzer(analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("ineffectual assignment"));
}

#[test]
fn ineffassign_flags_dead_assignment() {
    let dir = support::testdata("basic");
    let pkg = support::typecheck_pkg("example.com/ineffassign/basic", &dir.join("bad.go"));
    let messages = support::run_analyzer(analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("ineffectual assignment"));
}

#[test]
fn ineffassign_allows_used_assignment() {
    let dir = support::testdata("basic");
    let pkg = support::typecheck_pkg("example.com/ineffassign/basic/ok", &dir.join("ok.go"));
    assert!(support::run_analyzer(analyzer(), &pkg).is_empty());
}

#[test]
fn ineffassign_allows_uses_inside_composite_literals() {
    // Locals used by-address / as element / as map key inside composite
    // literals are live; none of these assignments are ineffectual. Regression
    // for the missing CompositeLit/KeyValueExpr traversal in walk_expr that
    // caused false positives (e.g. prometheus config.go `retention`).
    let dir = support::testdata("basic");
    let pkg = support::typecheck_pkg(
        "example.com/ineffassign/composite",
        &dir.join("composite_ok.go"),
    );
    assert!(
        support::run_analyzer(analyzer(), &pkg).is_empty(),
        "{:?}",
        support::run_analyzer(analyzer(), &pkg)
    );
}

/// A composite-literal key that happens to spell a local variable.
///
/// gordonklaus/ineffassign has no `CompositeLit`/`KeyValueExpr` case, so its
/// walk reaches the key as a plain expression and resolves it through
/// `id.Obj` — go/parser's lexical scopes, which cannot tell `T{v: x}` (a field
/// name) from `map[K]V{v: x}` (a read of `v`) and so bind the key to the local.
/// The assignment is therefore *used* upstream. Following go/types instead
/// reports it, which is what guff did on grafana's
/// `pkg/storage/unified/resource/storage_backend.go:247` — a false positive
/// that only became visible once that package stopped being ill-typed.
#[test]
fn ineffassign_treats_a_field_key_spelled_like_a_local_as_a_use() {
    let dir = support::testdata("basic");
    let pkg = support::typecheck_pkg(
        "example.com/ineffassign/composite",
        &dir.join("composite_ok.go"),
    );
    assert!(
        support::run_analyzer(analyzer(), &pkg).is_empty(),
        "{:?}",
        support::run_analyzer(analyzer(), &pkg)
    );
}

/// The other side of it: a key that does not spell the local leaves the
/// assignment dead, so guff must still report it. Without this, "resolve the
/// key in scope" could degrade into "never report an assignment made near a
/// composite literal" and no test would notice.
#[test]
fn ineffassign_still_flags_a_dead_store_when_the_key_names_another_field() {
    let dir = support::testdata("basic");
    let pkg = support::typecheck_pkg(
        "example.com/ineffassign/compositekey",
        &dir.join("composite_key_bad.go"),
    );
    let messages = support::run_analyzer(analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("ineffectual assignment to lookback"));
}

#[test]
fn ineffassign_flags_switch_fallthrough_dead_store() {
    let dir = support::testdata("basic");
    let pkg = support::typecheck_pkg("example.com/ineffassign/switch", &dir.join("switch_bad.go"));
    let messages = support::run_analyzer(analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("ineffectual assignment"));
}

#[test]
fn ineffassign_flags_named_return_dead_store() {
    let dir = support::testdata("basic");
    let pkg =
        support::typecheck_pkg("example.com/ineffassign/named", &dir.join("named_return_bad.go"));
    let messages = support::run_analyzer(analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("ineffectual assignment"));
}

#[test]
fn ineffassign_allows_naked_named_return() {
    // `ls = …; return` with named result `ls` is not ineffectual.
    let dir = support::testdata("basic");
    let pkg = support::typecheck_pkg(
        "example.com/ineffassign/named_ok",
        &dir.join("named_return_ok.go"),
    );
    assert!(
        support::run_analyzer(analyzer(), &pkg).is_empty(),
        "{:?}",
        support::run_analyzer(analyzer(), &pkg)
    );
}

#[test]
fn ineffassign_allows_named_result_assign_in_defer() {
    // Assignment to a named result from a deferred closure must not be flagged
    // (closure capture escapes the outer var).
    let dir = support::testdata("basic");
    let pkg = support::typecheck_pkg(
        "example.com/ineffassign/defer_named",
        &dir.join("defer_named_ok.go"),
    );
    assert!(
        support::run_analyzer(analyzer(), &pkg).is_empty(),
        "{:?}",
        support::run_analyzer(analyzer(), &pkg)
    );
}

#[test]
fn ineffassign_allows_assignment_used_after_goto() {
    // `pos = …; goto chomp` where chomp uses `pos` must not be flagged.
    // Regression for containerd pkg/filters/scanner.go.
    let dir = support::testdata("basic");
    let pkg = support::typecheck_pkg("example.com/ineffassign/goto", &dir.join("goto_ok.go"));
    assert!(
        support::run_analyzer(analyzer(), &pkg).is_empty(),
        "{:?}",
        support::run_analyzer(analyzer(), &pkg)
    );
}

#[test]
fn ineffassign_allows_goto_edges_across_a_func_literal() {
    // A func literal walked between a label and a `goto` must not take the
    // label's destination with it: all seven shapes are silent in
    // gordonklaus/ineffassign. nats-server jetstream_cluster.go:10730.
    let dir = support::testdata("basic");
    let pkg = support::typecheck_pkg(
        "example.com/ineffassign/gotofunclit",
        &dir.join("goto_funclit_ok.go"),
    );
    let messages = support::run_analyzer(analyzer(), &pkg);
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn ineffassign_still_flags_dead_stores_near_a_func_literal() {
    let dir = support::testdata("basic");
    let pkg = support::typecheck_pkg(
        "example.com/ineffassign/gotofunclitbad",
        &dir.join("goto_funclit_bad.go"),
    );
    let messages = support::run_analyzer(analyzer(), &pkg);
    assert_eq!(messages.len(), 4, "{messages:?}");
}

#[test]
fn ineffassign_skips_generated_files() {
    let dir = support::testdata("basic");
    let pkg = support::typecheck_pkg(
        "example.com/ineffassign/generated",
        &dir.join("generated_ok.go"),
    );
    assert!(support::run_analyzer(analyzer(), &pkg).is_empty());
}

#[test]
fn ineffassign_allows_zero_init_define_overwritten() {
    let dir = support::testdata("basic");
    let pkg = support::typecheck_pkg(
        "example.com/ineffassign/zeroinit",
        &dir.join("zero_init_ok.go"),
    );
    let messages = support::run_analyzer(analyzer(), &pkg);
    assert!(
        messages.is_empty(),
        "expected no findings for zero-init := overwritten before use, got {messages:?}"
    );
}

/// Every line of `file` holding one of `dead` is reported and none holding one
/// of `live` is. The golden case `ineffassign-walk` checks the full sets.
fn assert_walk(file: &str, dead: &[&str], live: &[&str]) {
    let path = support::testdata("walk").join(file);
    let src = std::fs::read_to_string(&path).unwrap();
    let lines: Vec<&str> = src.lines().collect();
    let pkg = support::typecheck_pkg("example.com/ineffassign/walk", &path);
    assert!(!pkg.ill_typed, "{:?}", pkg.errors);
    let reported = support::run_analyzer_lines(analyzer(), &pkg);
    let at = |needle: &str| {
        let hits: Vec<usize> = (0..lines.len()).filter(|i| lines[*i].contains(needle)).collect();
        assert_eq!(hits.len(), 1, "{needle:?} must name one line of {file}");
        hits[0] + 1
    };
    for d in dead {
        assert!(reported.contains(&at(d)), "not reported: {d}\n{reported:?}");
    }
    for l in live {
        assert!(!reported.contains(&at(l)), "reported: {l}\n{reported:?}");
    }
}

#[test]
fn ineffassign_walks_range_targets_as_expressions() {
    assert_walk(
        "ranges.go",
        &["for (k) = range xs", "x = i // flagged", "for m[k], v = range seq"],
        &[
            "k = 2 // not flagged",
            "i, j = 3, 4",
            "i = 0 // not flagged",
            "s = rec{2}",
            "p = new(int)",
            "n = 1 // not flagged",
        ],
    );
}

#[test]
fn ineffassign_tracks_one_type_switch_variable_for_all_clauses() {
    assert_walk(
        "typeswitch.go",
        &[
            "// flagged: every clause overwrites x first",
            "// flagged: its own object",
            "// flagged: the inner x",
            "x = 3 // flagged",
        ],
        &[
            "// not flagged: x escaped into the closure",
            "// not flagged: the same object",
            "// not flagged: &x above is the same object",
            "// not flagged: x escapes in the next clause",
            "// not flagged: x.Error lets x escape",
        ],
    );
}

#[test]
fn ineffassign_walks_the_types_and_statements_upstream_walks() {
    assert_walk(
        "types.go",
        &[
            "// flagged: a deferred call is not a call here",
            "// flagged: no pointer in the type",
            "// flagged: a var's declared type is not walked",
            "// flagged: constant declarations are not walked",
            "// flagged: nor are type declarations",
            "// flagged: overwritten in the same block",
            "// flagged: a key is only looked up among the names declared so far",
        ],
        &[
            "// not flagged: the go statement's call may panic",
            "// not flagged: the literal's type uses a",
            "// not flagged: the walk meets *elem as a dereference",
            "// not flagged: a escapes into the literal",
            "// not flagged: it has escaped by the time it is checked",
            "// not flagged: it already escaped",
            "// not flagged: go/parser binds the field key to it",
            "// not flagged: the field key binds to it inside the closure",
        ],
    );
}
