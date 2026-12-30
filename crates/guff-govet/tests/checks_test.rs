mod support;

use guff_govet::{
    appends_analyzer, assign_analyzer, atomic_analyzer, bools_analyzer, buildtag_analyzer,
    cgocall_analyzer, composites_analyzer, copylocks_analyzer, defers_analyzer,
    directive_analyzer, errorsas_analyzer, framepointer_analyzer, httpresponse_analyzer,
    hostport_analyzer, ifaceassert_analyzer, inline_analyzer, loopclosure_analyzer, lostcancel_analyzer,
    nilfunc_analyzer, nilness_analyzer, printf_analyzer, shift_analyzer, sigchanyzer_analyzer, slog_analyzer,
    stdmethods_analyzer, stringintconv_analyzer, structtag_analyzer, tests_analyzer,
    fieldalignment_analyzer, timeformat_analyzer, unmarshal_analyzer, unreachable_analyzer,
    unsafeptr_analyzer,
    testinggoroutine_analyzer, unusedresult_analyzer, waitgroup_analyzer,
};
use guff_types::Config;

/// `fieldalignment` reports at the `struct` keyword — `node.Pos()` of an
/// `*ast.StructType` — which is neither the type name nor the `{`, and the
/// message carries no hint of where it landed. So this pins `(line, column)`
/// as well as the message, and pins the **count**: thirty-two struct types are
/// written in the fixture and sixteen of them are reported. The sixteen
/// silent ones are the point of the other half of the file — an analyzer that
/// reported every struct would still pass an `any(contains(…))` assertion.
#[test]
fn fieldalignment_reports_size_and_pointer_bytes_at_the_struct_keyword() {
    let dir = support::testdata("fieldalignment");
    let pkg = support::typecheck_pkg("example.com/govet/fieldalignment", &dir.join("bad.go"));
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64, String)> = support::run_analyzer_diagnostics(
        fieldalignment_analyzer(),
        &pkg,
    )
    .into_iter()
    .map(|d| {
        let p = fset.position(guff::position::Pos(d.pos as i64));
        (p.line, p.column, d.message)
    })
    .collect();
    got.sort();

    // x/tools v0.50 (golangci-lint 2.14.0) names the struct ("struct" when it
    // is not a type declaration's right-hand side) and accounts in allocator
    // size classes; v0.44 said `struct of size N could be M` and `struct with N
    // pointer bytes could be M`. The last two rows reach the two branches no
    // other shape does: the same size class (no waste clause) and past 32 KiB.
    let row = |line: i64, col: i64, msg: &str| (line, col, msg.to_string());
    assert_eq!(
        got,
        vec![
            row(16, 24, "sizeBoolInt64Bool has size 24 but the optimal size is 16 leading to a waste of 8 bytes (33%)"),
            row(23, 20, "sizeWithArray has size 40 (allocator size class 48) but the optimal size is 32 leading to a waste of 16 bytes (33%)"),
            row(30, 19, "sizeWithTags has size 24 but the optimal size is 16 leading to a waste of 8 bytes (33%)"),
            row(36, 22, "sizeWithComplex has size 32 but the optimal size is 24 leading to a waste of 8 bytes (25%)"),
            row(45, 4, "struct has size 24 but the optimal size is 16 leading to a waste of 8 bytes (33%)"),
            row(55, 23, "ptrsUint32String has 16 leading bytes of pointer data but optimal value is 8"),
            row(61, 20, "ptrsStringPtr has 24 leading bytes of pointer data but optimal value is 16"),
            row(66, 21, "ptrsArrayOfPtr has 24 leading bytes of pointer data but optimal value is 16"),
            row(74, 20, "ptrsInterface has size 32 but the optimal size is 24 leading to a waste of 8 bytes (25%)"),
            row(80, 14, "ptrsAny has 24 leading bytes of pointer data but optimal value is 16"),
            row(85, 16, "ptrsSlice has 16 leading bytes of pointer data but optimal value is 8"),
            row(90, 22, "ptrsMapChanFunc has 32 leading bytes of pointer data but optimal value is 24"),
            row(97, 17, "ptrsString has 16 leading bytes of pointer data but optimal value is 8"),
            row(105, 25, "ptrsGeneric has 24 leading bytes of pointer data but optimal value is 16"),
            row(193, 20, "sameSizeClass has size 64 but the optimal size is 56 (allocator size class 64)"),
            row(200, 25, "pastSmallAllocator has size 40024 (uses global allocator) but the optimal size is 40016 leading to a waste of 8 bytes (0%)"),
        ],
        "fieldalignment findings"
    );
}

/// The same fixture for a 32-bit target. Upstream reads `pass.TypesSizes`
/// (`types.SizesFor("gc", GOARCH)`), so `GOARCH=386` (and `arm`, which
/// golangci-lint 2.15.0 answers identically) halves every pointer and lets an
/// `int64` sit on a 4-byte boundary: all sixteen rows change. guff used to
/// compute with amd64's sizes whatever the target. Rows measured with
/// golangci-lint 2.15.0, `GOOS=linux GOARCH=386`, cache cleaned.
#[test]
fn fieldalignment_uses_the_target_arch_sizes() {
    let dir = support::testdata("fieldalignment");
    let mut pkg = support::typecheck_pkg("example.com/govet/fieldalignment", &dir.join("bad.go"));
    std::sync::Arc::make_mut(&mut pkg).types_sizes = guff_types::sizes_for("gc", "386");
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64, String)> = support::run_analyzer_diagnostics(
        fieldalignment_analyzer(),
        &pkg,
    )
    .into_iter()
    .map(|d| {
        let p = fset.position(guff::position::Pos(d.pos as i64));
        (p.line, p.column, d.message)
    })
    .collect();
    got.sort();
    let row = |line: i64, col: i64, msg: &str| (line, col, msg.to_string());
    assert_eq!(
        got,
        vec![
            row(16, 24, "sizeBoolInt64Bool has size 16 but the optimal size is 12 (allocator size class 16)"),
            row(23, 20, "sizeWithArray has size 32 but the optimal size is 28 (allocator size class 32)"),
            row(30, 19, "sizeWithTags has size 16 but the optimal size is 12 (allocator size class 16)"),
            row(36, 22, "sizeWithComplex has size 24 but the optimal size is 20 (allocator size class 24)"),
            row(45, 4, "struct has size 16 but the optimal size is 12 (allocator size class 16)"),
            row(55, 23, "ptrsUint32String has 8 leading bytes of pointer data but optimal value is 4"),
            row(61, 20, "ptrsStringPtr has 12 leading bytes of pointer data but optimal value is 8"),
            row(66, 21, "ptrsArrayOfPtr has 12 leading bytes of pointer data but optimal value is 8"),
            row(74, 20, "ptrsInterface has size 16 but the optimal size is 12 (allocator size class 16)"),
            row(80, 14, "ptrsAny has 12 leading bytes of pointer data but optimal value is 8"),
            row(85, 16, "ptrsSlice has 8 leading bytes of pointer data but optimal value is 4"),
            row(90, 22, "ptrsMapChanFunc has 16 leading bytes of pointer data but optimal value is 12"),
            row(97, 17, "ptrsString has 8 leading bytes of pointer data but optimal value is 4"),
            row(105, 25, "ptrsGeneric has 12 leading bytes of pointer data but optimal value is 8"),
            row(193, 20, "sameSizeClass has size 56 (allocator size class 64) but the optimal size is 52 (allocator size class 64)"),
            row(200, 25, "pastSmallAllocator has size 40016 (uses global allocator) but the optimal size is 40012 leading to a waste of 4 bytes (0%)"),
        ],
        "fieldalignment findings on 386"
    );
}

#[test]
fn copylocks_flags_value_param() {
    let dir = support::testdata("copylocks");
    let stub = dir.join("stub/sync/mutex.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/copylocks",
        &dir.join("bad.go"),
        &[("sync", &stub)],
    );
    let messages = support::run_analyzer(copylocks_analyzer(), &pkg);
    assert!(!messages.is_empty(), "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("lock")));
    assert!(
        messages.iter().any(|m| m.contains("return copies lock")),
        "{messages:?}"
    );
}

/// `unsafe.Sizeof` and friends do not evaluate their operand.
///
/// Upstream asks the *object*: `pass.TypesInfo.Uses[id].(*types.Builtin)`, then
/// switches on `fun.Name()` — which is `Sizeof`, never `unsafe.Sizeof`.
/// Matching the qualified spelling left those three entries dead and made
/// `unsafe.Sizeof(*lc)` on a struct holding a lock a finding (VictoriaMetrics
/// `lib/promutil/labelscompressor.go:26`). `copyDeref` is the control: the same
/// dereference, actually copied.
///
/// Measured against golangci-lint 2.12.2 on all five shapes.
#[test]
fn copylocks_ignores_sizeof_family() {
    let dir = support::testdata("copylocks");
    let stub = dir.join("stub/sync/mutex.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/copylocks/sizeof",
        &dir.join("sizeof.go"),
        &[("sync", &stub)],
    );
    let messages = support::run_analyzer(copylocks_analyzer(), &pkg);
    assert_eq!(
        messages,
        vec!["return copies lock value: withMutex contains sync.Mutex"],
        "only copyDeref copies: {messages:?}"
    );
}

/// What counts as a lock, how its path reads, and which expressions copy one.
/// The full set of forms is golden case `govet-copylocks-shapes`; the two type
/// errors here cannot be (golangci-lint reports nothing else for the package).
#[test]
fn copylocks_finds_locks_the_way_upstream_does() {
    let dir = support::testdata("copylocks");
    let stub = dir.join("stub/sync/mutex.go");
    let pkg = support::typecheck_with_deps(
        "copylocks",
        &dir.join("shapes_unit.go"),
        &[("sync", &stub)],
    );
    let messages = support::run_analyzer(copylocks_analyzer(), &pkg);
    assert_eq!(
        messages,
        vec![
            "array passes lock by value: S contains sync.Mutex",
            "terms passes lock by value: A contains S contains sync.Mutex",
            "terms passes lock by value: B contains ~struct{m sync.Mutex} contains sync.Mutex",
            "approx passes lock by value: M contains ~sync.Mutex",
            "assignment copies lock value to xs[0]: S contains sync.Mutex",
            "assignment copies lock value to *dst: S contains sync.Mutex",
            "assignment copies lock value to v: (S, bool) contains S contains sync.Mutex",
            "range var m[\"k\"] copies lock: S contains sync.Mutex",
        ],
        "{messages:#?}"
    );
}

#[test]
fn copylocks_allows_pointer_param() {
    let dir = support::testdata("copylocks");
    let stub = dir.join("stub/sync/mutex.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/copylocks/ok",
        &dir.join("ok.go"),
        &[("sync", &stub)],
    );
    assert!(support::run_analyzer(copylocks_analyzer(), &pkg).is_empty());
}

#[test]
fn printf_flags_unknown_verb() {
    let dir = support::testdata("printf");
    let stub = dir.join("stub/fmt/print.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/printf",
        &dir.join("bad.go"),
        &[("fmt", &stub)],
    );
    let messages = support::run_analyzer(printf_analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("unknown verb"));
}

#[test]
fn printf_names_the_callee_in_full_and_has_a_no_directives_branch() {
    // Two defects, both visible on one shape. A format string with no `%` in it
    // is upstream's own branch, before any parsing: it reports the leftover
    // arguments at the **first argument after the format**, with its own
    // wording. guff fell through to the arity check — a different message at a
    // different position, so the two tools disagreed on a shape they both meant
    // to report (velero's `p.log.Errorf("error parsing operation ID's
    // StartedTime", …)`).
    //
    // And the name is `types.Func.FullName()`, so a method carries its
    // receiver. guff used package-path-plus-name, which for a method is
    // `logrus.Errorf` — a name Go never prints, and one that collides with the
    // package-level function of the same name. The table is keyed on those full
    // names, and picking up upstream's entries brought `Logf` with it, which
    // guff's short-name heuristic never had.
    let dir = support::testdata("printf");
    let fmt_stub = dir.join("stub/fmt/print.go");
    let log_stub = dir.join("stub/log/log.go");
    let testing_stub = dir.join("stub/testing/testing.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/printf/noverbs",
        &dir.join("noverbs_unit.go"),
        &[
            ("fmt", &fmt_stub),
            ("log", &log_stub),
            ("testing", &testing_stub),
        ],
    );
    let messages = support::run_analyzer(printf_analyzer(), &pkg);
    assert_eq!(
        messages,
        vec![
            "fmt.Printf call has arguments but no formatting directives",
            "fmt.Errorf call has arguments but no formatting directives",
            "fmt.Sprintf call has arguments but no formatting directives",
            "fmt.Printf call has arguments but no formatting directives",
            "fmt.Printf call needs 1 arg but has 2 args",
            "(*log.Logger).Printf call has arguments but no formatting directives",
            "(*testing.common).Errorf call has arguments but no formatting directives",
            "(*testing.common).Logf call has arguments but no formatting directives",
            "(*testing.common).Fatalf call has arguments but no formatting directives",
        ],
        "{messages:?}"
    );
}

#[test]
fn printf_deduces_wrappers_instead_of_guessing_from_the_name() {
    // guff decided a call was printf-like by looking at the callee's base name
    // (`Printf`/`Sprintf`/`Fprintf`/`Errorf`/`Fatalf`/`Panicf`). Upstream never
    // does that: outside its allowlist a function is printf-like only if its
    // body forwards `args...` to something that already is. A two-package
    // reproducer put the two tools' answers side by side and they were
    // *disjoint* — six findings against three, nothing in common. The three
    // guff had were methods whose names end in `f` and whose bodies forward
    // nothing; the six it lacked were real wrappers it could not name.
    //
    // Every shape below was measured against golangci-lint 2.12.2 first. The
    // list is exhaustive and ordered by position, so a shape that stops firing
    // fails here rather than quietly leaving the grid.
    //
    // The package-level names come out bare here (`wrapf`, not
    // `example.com/govet/printf/wrappers.wrapf`): this harness type-checks a
    // single file without stamping the import path onto the package, and the
    // end-to-end runs above print the qualified form. Only the *shape* of each
    // name matters below — which object was blamed, and whether it carries a
    // receiver.
    let dir = support::testdata("printf");
    let fmt_stub = dir.join("stub/fmt/print.go");
    let testing_stub = dir.join("stub/testing/testing.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/printf/wrappers",
        &dir.join("wrappers.go"),
        &[("fmt", &fmt_stub), ("testing", &testing_stub)],
    );
    let messages = support::run_analyzer(printf_analyzer(), &pkg);
    assert_eq!(
        messages,
        vec![
            // a wrapper deduced from its body; `fmt.Printf` is not KindErrorf
            "wrapf does not support error-wrapping directive %w",
            // forwarding without `...`, named by the callee's kind
            "missing ... in args forwarded to printf-like function",
            // an unknown verb reached through the wrapper
            "wrapf format %z has unknown verb z",
            // a function literal is named by the variable that holds it
            "litf format %z has unknown verb z",
            // and the kind travels back along a chain of wrappers
            "hop1 format %z has unknown verb z",
            // `(*testing.common).Errorf` is KindPrintf, so `%w` is a diagnostic
            "(*testing.common).Errorf does not support error-wrapping directive %w",
            // an unformatted wrapper says "print-like"
            "missing ... in args forwarded to print-like function",
            "sprintfWrapper format %z has unknown verb z",
            // a literal assigned to a struct field is named by the field
            "logf format %z has unknown verb z",
        ],
        "{messages:?}"
    );
}

#[test]
fn printf_does_not_see_a_wrapper_declared_in_another_package() {
    // The one shape in the wrapper grid where the two tools disagree, pinned so
    // that it is a recorded gap rather than a surprise. Upstream exports an
    // `isWrapper` object fact from `sub` and reports `format %z has unknown
    // verb z` on the call; guff analyses only the packages being linted and
    // `printf` advertises no facts, so it stays silent. Measured against
    // golangci-lint 2.12.2 on a two-package module.
    let dir = support::testdata("printf");
    let fmt_stub = dir.join("stub/fmt/print.go");
    let sub_stub = dir.join("stub/sub/sub.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/printf/imported",
        &dir.join("wrappers_imported.go"),
        &[
            ("fmt", &fmt_stub),
            ("example.com/govet/printf/sub", &sub_stub),
        ],
    );
    assert_eq!(support::run_analyzer(printf_analyzer(), &pkg), Vec::<String>::new());
}

#[test]
fn printf_allows_valid_format() {
    let dir = support::testdata("printf");
    let stub = dir.join("stub/fmt/print.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/printf/ok",
        &dir.join("ok.go"),
        &[("fmt", &stub)],
    );
    assert!(support::run_analyzer(printf_analyzer(), &pkg).is_empty());
}

#[test]
fn printf_flags_wrong_arg_type() {
    let dir = support::testdata("printf");
    let stub = dir.join("stub/fmt/print.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/printf/wrongtype",
        &dir.join("wrongtype.go"),
        &[("fmt", &stub)],
    );
    let messages = support::run_analyzer(printf_analyzer(), &pkg);
    assert_eq!(messages.len(), 3, "{messages:?}");
    assert!(messages.iter().all(|m| m.contains("wrong type")));
    assert!(messages.iter().any(|m| m.contains("%d") && m.contains("string")));
    assert!(messages.iter().any(|m| m.contains("%s") && m.contains("int")));
    assert!(messages.iter().any(|m| m.contains("%t") && m.contains("int")));
}

#[test]
fn printf_flags_arg_count() {
    let dir = support::testdata("printf");
    let stub = dir.join("stub/fmt/print.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/printf/argcount",
        &dir.join("argcount.go"),
        &[("fmt", &stub)],
    );
    let messages = support::run_analyzer(printf_analyzer(), &pkg);
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("reads arg #2, but call has 1 arg")));
    assert!(messages.iter().any(|m| m.contains("needs 1 arg but has 2 args")));
}

/// An explicit index binds to the position that absorbs it, each `*` operand
/// must be an int, a malformed directive is the only thing reported for its
/// format string, and only the first mistake in a format string is reported.
#[test]
fn printf_binds_indexes_to_stars_and_verbs() {
    let dir = support::testdata("printf");
    let stub = dir.join("stub/fmt/print.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/printf/indexes",
        &dir.join("indexes.go"),
        &[("fmt", &stub)],
    );
    let messages = support::run_analyzer(printf_analyzer(), &pkg);
    assert_eq!(messages.len(), 16, "{messages:?}");
    // rclone's line: the width is argument 2, the string argument 1, so
    // nothing is wrong with it — only the `%d` twin below is reported.
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.contains("%[2]*[1]"))
            .collect::<Vec<_>>(),
        vec![&"fmt.Printf format %[2]*[1]d has arg str of wrong type string".to_string()],
        "{messages:?}"
    );
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.contains("as argument of *"))
            .count(),
        4,
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.ends_with("format has invalid argument index [999999999999]")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.ends_with("format %[3d b %s is missing closing ]")),
        "{messages:?}"
    );
}

#[test]
fn printf_allows_stringer_and_composites() {
    let dir = support::testdata("printf");
    let stub = dir.join("stub/fmt/print.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/printf/ok2",
        &dir.join("ok2.go"),
        &[("fmt", &stub)],
    );
    assert!(support::run_analyzer(printf_analyzer(), &pkg).is_empty(), "{:?}", support::run_analyzer(printf_analyzer(), &pkg));
}

#[test]
fn assign_flags_self_assignment() {
    let dir = support::testdata("assign");
    let pkg = support::typecheck_pkg("example.com/govet/assign", &dir.join("bad.go"));
    let messages = support::run_analyzer(assign_analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("self-assignment"));
}

#[test]
fn assign_allows_distinct_assignment() {
    let dir = support::testdata("assign");
    let pkg = support::typecheck_pkg("example.com/govet/assign/ok", &dir.join("ok.go"));
    assert!(support::run_analyzer(assign_analyzer(), &pkg).is_empty());
}

#[test]
fn shift_flags_oversized_shift() {
    let dir = support::testdata("shift");
    let pkg = support::typecheck_pkg("example.com/govet/shift", &dir.join("bad.go"));
    let messages = support::run_analyzer(shift_analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("too small for shift"));
}

#[test]
fn shift_allows_small_shift() {
    let dir = support::testdata("shift");
    let pkg = support::typecheck_pkg("example.com/govet/shift/ok", &dir.join("ok.go"));
    assert!(support::run_analyzer(shift_analyzer(), &pkg).is_empty());
}

/// Every line marked `// want` reports, and no other: `want 8` / `want may be 8`
/// also pins the width in the message, and `want two` a line with two reports.
fn check_shift_marks(file: &str, total: usize) {
    let path = support::testdata("shift").join(file);
    let src = std::fs::read_to_string(&path).expect("read fixture");
    let pkg = support::typecheck_pkg("example.com/govet/shift/marks", &path);
    let fset = pkg.fset.clone().expect("fset");
    let mut got: Vec<(usize, String)> = support::run_analyzer_diagnostics(shift_analyzer(), &pkg)
        .into_iter()
        .map(|d| (fset.position(guff::position::Pos(d.pos as i64)).line as usize, d.message.to_string()))
        .collect();
    got.sort();
    assert_eq!(got.len(), total, "{file}: {got:#?}");
    for (i, text) in src.lines().enumerate() {
        let here: Vec<&str> =
            got.iter().filter(|(l, _)| *l == i + 1).map(|(_, m)| m.as_str()).collect();
        let want = text.split_once("// want").map(|(_, w)| w.trim());
        let count = match want {
            None => 0,
            Some("two") => 2,
            Some(_) => 1,
        };
        assert_eq!(here.len(), count, "{file}:{}: {here:?}", i + 1);
        if let Some(w) = want.filter(|w| w.ends_with(|c: char| c.is_ascii_digit())) {
            assert!(here[0].contains(&format!("({w} bits)")), "{file}:{}: {here:?}", i + 1);
        }
    }
}

#[test]
fn shift_measures_type_sets_and_float_counts() {
    check_shift_marks("typeset.go", 28);
}

#[test]
fn shift_skips_dead_branches() {
    check_shift_marks("dead.go", 29);
}

#[test]
fn stringintconv_flags_int_to_string() {
    let dir = support::testdata("stringintconv");
    let pkg = support::typecheck_pkg("example.com/govet/stringintconv", &dir.join("bad.go"));
    let messages = support::run_analyzer(stringintconv_analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("one rune"));
}

/// x/tools v0.52 `intconv.Check` reports through type parameters and names
/// each side with `describe`: a type parameter's term `string (in
/// MaybeString)`, a named term `String (string, in NamedString)`, a constant
/// converted to a type parameter at its default type. Counted per message —
/// the five `NotString` conversions and the byte/rune arguments stay silent.
#[test]
fn stringintconv_reports_through_type_parameters() {
    let dir = support::testdata("upstream-x-tools-v0.52/stringintconv/typeparams");
    let pkg = support::typecheck_pkg("example.com/govet/stringintconv/typeparams", &dir.join("typeparams.go"));
    let mut messages = support::run_analyzer(stringintconv_analyzer(), &pkg);
    messages.sort();
    let tail = "yields a string of one rune, not a string of digits";
    let mut want: Vec<String> = [
        "conversion from int to string (in MaybeString)",
        "conversion from Int (int) to string (in MaybeString)",
        "conversion from uintptr to string (in MaybeString)",
        "conversion from int to string (in MaybeString)",
        "conversion from int to string (in AllString)",
        "conversion from int to String (string, in NamedString)",
        "conversion from int (in MaybeString) to string",
        "conversion from int (in MaybeString) to string (in MaybeString)",
    ]
    .iter()
    .map(|m| format!("{m} {tail}"))
    .collect();
    want.sort();
    assert_eq!(messages, want);
}

/// The v0.52 fixes, per shape: `rune(x)` only when it is exact (a constant
/// that fits int32, or a type at most 32 bits wide), else `%c` — and nothing
/// at all for a type parameter, an untyped constant, or a type with a value
/// method. `%d` needs a method-free, non-generic pair. Measured against
/// golangci-lint 2.15.0 (golden case govet-stringintconv-v052).
#[test]
fn stringintconv_fixes_follow_intconv_v052() {
    let dir = support::testdata("stringintconv_shapes");
    let dep = dir.join("dep/dep.go");
    let fmt_stub = support::testdata("printf/stub/fmt/print.go");
    let deps = [
        ("example.com/govet/stringintconv/shapes/dep", dep.as_path()),
        ("fmt", fmt_stub.as_path()),
    ];
    let mut got = Vec::new();
    for file in ["narrow.go", "ptronly.go", "alias.go", "wideconst.go"] {
        let pkg = support::typecheck_with_deps(
            "example.com/govet/stringintconv/shapes",
            &dir.join(file),
            &deps,
        );
        let mut diags = support::run_analyzer_diagnostics(stringintconv_analyzer(), &pkg);
        diags.sort_by_key(|d| d.pos);
        for d in diags {
            let source = d.message.split(" to ").next().unwrap().to_string();
            let fixes: Vec<String> =
                d.suggested_fixes.iter().map(|f| f.message.clone()).collect();
            got.push((file, source, fixes.join(" | ")));
        }
    }
    let rune = "Convert a single rune to a string";
    let c = "Convert single rune to string (preserves behavior)";
    let d = "Format number as decimal (changes behavior)";
    let want = [
        ("narrow.go", "conversion from small (uint16)", rune.to_string()),
        ("narrow.go", "conversion from G (int)", String::new()),
        ("narrow.go", "conversion from uint16", format!("{rune} | {d}")),
        ("narrow.go", "conversion from Num (int16)", format!("{rune} | {d}")),
        ("narrow.go", "conversion from untyped int", format!("{rune} | {d}")),
        ("narrow.go", "conversion from untyped int", format!("{rune} | {d}")),
        ("narrow.go", "conversion from untyped int", String::new()),
        ("narrow.go", "conversion from int64", format!("{rune} | {d}")),
        ("ptronly.go", "conversion from ptrOnly (int64)", format!("{c} | {d}")),
        ("alias.go", "conversion from rn (int64)", format!("{c} | {d}")),
        ("wideconst.go", "conversion from int64", format!("{c} | {d}")),
    ];
    let want: Vec<_> = want
        .into_iter()
        .map(|(f, s, x)| (f, s.to_string(), x))
        .collect();
    assert_eq!(got, want);
}

#[test]
fn stringintconv_allows_rune_conversion() {
    let dir = support::testdata("stringintconv");
    let pkg = support::typecheck_pkg("example.com/govet/stringintconv/ok", &dir.join("ok.go"));
    assert!(support::run_analyzer(stringintconv_analyzer(), &pkg).is_empty());
}

#[test]
fn inline_flags_reflect_ptr() {
    let dir = support::testdata("inline");
    let stub = dir.join("stub/reflect/reflect.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/inline",
        &dir.join("bad.go"),
        &[("reflect", &stub)],
    );
    let messages = support::run_analyzer(inline_analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(messages[0], "Constant reflect.Ptr should be inlined");
}

#[test]
fn inline_allows_reflect_pointer() {
    let dir = support::testdata("inline");
    let stub = dir.join("stub/reflect/reflect.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/inline/ok",
        &dir.join("ok.go"),
        &[("reflect", &stub)],
    );
    assert!(support::run_analyzer(inline_analyzer(), &pkg).is_empty());
}

/// The x/exp `//go:fix inline` table is a claim about a *version*, so when the
/// dependency's source is vendored the declaration decides instead.
///
/// The directives entered x/exp around 2025-02-10. lazygit v0.64.1 vendors
/// `v0.0.0-20240719175910`, whose `slices`/`maps` carry none, and guff invented
/// fourteen findings there; consul and vault are on 2025-08 x/exp and match
/// upstream on nine. Both fixtures below vendor a `maps.Clone` — one with the
/// directive, one without — and nothing else about them differs.
#[test]
fn inline_exp_gate_reads_the_vendored_declaration() {
    for (fixture, want) in [("inline_exp_vendor_old", 0), ("inline_exp_vendor_new", 1)] {
        let dir = support::testdata(fixture);
        let stub = dir.join("vendor/golang.org/x/exp/maps/maps.go");
        let pkg = support::typecheck_with_deps(
            "example.com/govet/inlineexpvendor",
            &dir.join("bad.go"),
            &[("golang.org/x/exp/maps", &stub)],
        );
        let messages = support::run_analyzer(inline_analyzer(), &pkg);
        assert_eq!(
            messages.len(),
            want,
            "{fixture}: expected {want} finding(s), got {messages:?}"
        );
        if want == 1 {
            assert_eq!(
                messages[0],
                "cannot inline: type parameter inference is not yet supported"
            );
        }
    }
}

/// A generic `//go:fix inline` function declared in a **sibling package** of
/// the same module.
///
/// The old note said `//go:fix` discovery stops at the package boundary
/// because upstream carries it in a fact. That is true of the *alias* and
/// *const* arms, which need the declaration's right-hand side; this diagnostic
/// needs only the name and the directive, and the imported package's source is
/// on disk. vitess declares `ptr.Of` and calls it from sixteen places.
///
/// Counted, not `any(contains(…))`: all four messages are identical, and four
/// more calls in the same file must stay silent — a spelled-out type argument,
/// a fully instantiated two-parameter call, a non-generic callee and an
/// unmarked one.
#[test]
fn inline_reads_a_sibling_packages_gofix_directive() {
    let dir = support::testdata("inline_gofix_local");
    let dep = dir.join("ptr/ptr.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/inlinegofixlocal",
        &dir.join("bad.go"),
        &[("example.com/govet/inlinegofixlocal/ptr", &dep)],
    );
    let messages = support::run_analyzer(inline_analyzer(), &pkg);
    assert_eq!(
        messages,
        vec![
            "cannot inline: type parameter inference is not yet supported";
            4
        ],
        "{messages:?}"
    );
}

/// `//go:fix` and `inline` separated by a tab, two spaces, or a mixed run.
///
/// x/tools v0.52 reads the directive with `go/ast.ParseDirective`, which splits
/// on any `unicode.IsSpace` run, so all of these are directives. guff's parser
/// agreed, but each source re-read was screened by the literal `go:fix inline`
/// first and the file never reached it: 0 findings where upstream has 5.
/// Counted per message: the local and the dependency arm of both the const and
/// the alias, the dependency generic func, and `//go:fixinline` (no separator,
/// not a directive) staying silent — six would mean the screen became the test.
#[test]
fn inline_accepts_any_whitespace_after_go_fix() {
    let dir = support::testdata("inline_tab_directive");
    let dep = dir.join("dep/dep.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/inlinetab",
        &dir.join("bad.go"),
        &[("example.com/govet/inlinetab/dep", &dep)],
    );
    let mut messages = support::run_analyzer(inline_analyzer(), &pkg);
    messages.sort();
    assert_eq!(
        messages,
        vec![
            "Constant Legacy should be inlined",
            "Constant dep.Old should be inlined",
            "Type alias Alias should be inlined",
            "Type alias dep.A should be inlined",
            "cannot inline: type parameter inference is not yet supported",
        ],
        "{messages:?}"
    );
}

/// …and when there is no vendor directory, `go list` is asked instead.
///
/// The vendor-only gate above left a hole that `adopt go-ethereum` walked into:
/// go-ethereum v1.17.5 does not vendor and pins x/exp at
/// `v0.0.0-20230626212559` — before the directives — so the table still decided
/// and `maps.Copy` was reported by guff alone. consul and vault do not vendor
/// either but are on 2025-05 / 2025-08 x/exp, so the lookup has to keep saying
/// *yes* there: both directions are below.
///
/// Each fixture is a module with a filesystem `replace` onto a sibling
/// directory, so `go list -f {{.Dir}}` answers offline. A host without `go`
/// falls back to the table and would see 1/1 rather than 0/1, which is why the
/// test declares the dependency (CI runs the ignored tests with Go installed).
#[test]
#[ignore = "requires go on PATH; run with cargo test -p guff-govet -- --ignored"]
fn inline_exp_gate_reads_the_module_cache_declaration() {
    // Skipping is only ever right on a contributor's machine. On CI — which
    // installs Go and runs the ignored tests — a silent skip would be one of
    // the "green but measuring nothing" shapes, so fail there instead.
    if !guff_packages::go_available() {
        assert!(
            std::env::var_os("CI").is_none(),
            "go is not on PATH, but CI installs it: this test measured nothing"
        );
        eprintln!("skipping: go not found on PATH");
        return;
    }
    for (fixture, want) in [("inline_exp_modcache_old", 0), ("inline_exp_modcache_new", 1)] {
        let dir = support::testdata(fixture);
        let stub = dir.join("exp/maps/maps.go");
        let mut pkg = support::typecheck_with_deps(
            "example.com/govet/inlineexpmodcache",
            &dir.join("bad.go"),
            &[("golang.org/x/exp/maps", &stub)],
        );
        // The directory the load found, then `go list` when it found none.
        for asked in ["load", "go list"] {
            let messages = support::run_analyzer(inline_analyzer(), &pkg);
            assert_eq!(
                messages.len(),
                want,
                "{fixture} ({asked}): expected {want} finding(s), got {messages:?}"
            );
            support::forget_dep_dir(&mut pkg, "golang.org/x/exp/maps");
        }
    }
}

#[test]
fn inline_flags_exp_maps_clone_type_param_gap() {
    let dir = support::testdata("inline_exp");
    let stub = dir.join("stub/golang.org/x/exp/maps/maps.go");
    let mut pkg = support::typecheck_with_deps(
        "example.com/govet/inline_exp",
        &dir.join("bad.go"),
        &[("golang.org/x/exp/maps", &stub)],
    );
    // No source to read and no module to ask: the table answers.
    support::forget_dep_dir(&mut pkg, "golang.org/x/exp/maps");
    let messages = support::run_analyzer(inline_analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(
        messages[0],
        "cannot inline: type parameter inference is not yet supported"
    );
}

#[test]
fn inline_flags_local_go_fix_const() {
    let dir = support::testdata("inline_local");
    let pkg = support::typecheck_pkg("example.com/govet/inline_local", &dir.join("bad.go"));
    let messages = support::run_analyzer(inline_analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(messages[0], "Constant Legacy should be inlined");
}

#[test]
fn inline_allows_preferred_const() {
    let dir = support::testdata("inline_local");
    let pkg = support::typecheck_pkg("example.com/govet/inline_local/ok", &dir.join("ok.go"));
    assert!(support::run_analyzer(inline_analyzer(), &pkg).is_empty());
}

/// A use of a type alias marked `//go:fix inline` is reported, and the fix
/// replaces it with the alias's right-hand side.
///
/// The exact set matters here: the fixture also holds four shapes that must
/// stay silent — an alias with no directive, a `type A B` definition (not an
/// alias), a use of that definition, and the alias declaration's own name.
/// The grouped-declaration spec proves the directive is read per spec and not
/// only per declaration, and the generic alias proves the right-hand side is
/// rendered *instantiated* with the type arguments at the use
/// (`Pair[string, int]` → `map[string]int`), which is also why the message
/// carries them. Measured against golangci-lint 2.12.2 with
/// `govet.enable: [inline]`: four findings, and this is the list.
#[test]
fn inline_flags_go_fix_type_aliases() {
    let dir = support::testdata("inline_alias");
    let stub = dir.join("stub/cmp/cmp.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/inline_alias",
        &dir.join("bad.go"),
        &[("cmp", &stub)],
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let got: Vec<(i64, i64, String)> =
        support::run_analyzer_diagnostics(inline_analyzer(), &pkg)
            .into_iter()
            .map(|d| {
                let p = fset.position(guff::position::Pos(d.pos as i64));
                (p.line, p.column, d.message)
            })
            .collect();
    let at = |line: i64, col: i64, msg: &str| (line, col, msg.to_string());
    assert_eq!(
        got,
        vec![
            at(39, 15, "Type alias Ord should be inlined"),
            at(41, 19, "Type alias Grouped should be inlined"),
            at(45, 16, "Type alias Pair[string, int] should be inlined"),
            at(50, 17, "Type alias Ord should be inlined"),
        ],
    );
}

/// Every call site in `inline_ioutil/bad.go`, as (line, column, name), in the
/// order the analyzer reports them.
///
/// The two arms report the *same* 16 sites and differ only in position and
/// wording, so one table drives both tests: `Pos: call.Pos()` for "should be
/// inlined" (the `(` for a parenthesized callee, line 42), `call.Lparen` for
/// the version error. Measured against golangci-lint 2.12.2 on this fixture,
/// both columns, on 2026-09-21.
const IOUTIL_CALL_SITES: &[(i64, i64, i64, &str)] = &[
    // (line, Pos column, Lparen column, callee)
    (13, 9, 23, "TempDir"),    // expression position, six wrappers
    (14, 9, 24, "ReadFile"),
    (15, 6, 22, "WriteFile"),
    (16, 9, 23, "ReadAll"),
    (17, 6, 22, "NopCloser"),
    (18, 9, 24, "TempFile"),
    (24, 2, 18, "WriteFile"),  // statement position, results discarded
    (28, 8, 24, "WriteFile"),  // defer
    (32, 5, 21, "WriteFile"),  // go
    (37, 9, 25, "NopCloser"),  // nested in another call's arguments
    (42, 9, 26, "ReadFile"),   // parenthesized callee
    (46, 41, 56, "ReadFile"),  // inside a closure
    (50, 25, 41, "NopCloser"), // inside a composite literal
    (56, 9, 21, "ReadFile"),   // aliased import, still rendered `ioutil.`
    (61, 9, 17, "ReadFile"),   // dot import, no selector at all
    (69, 9, 24, "ReadFile"),   // caller shadows the forwarded-to package
];

fn ioutil_diagnostics(caller: &str) -> Vec<(i64, i64, String)> {
    let dir = support::testdata("inline_ioutil");
    let stub = dir.join("stub/io/ioutil/ioutil.go");
    let pkg = support::with_go_version(
        support::typecheck_with_deps(
            "example.com/govet/inline_ioutil",
            &dir.join("bad.go"),
            &[("io/ioutil", &stub)],
        ),
        caller,
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    support::run_analyzer_diagnostics(inline_analyzer(), &pkg)
        .into_iter()
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column, d.message)
        })
        .collect()
}

#[test]
fn inline_flags_ioutil_go_version_mismatch() {
    // The callee side of this comparison is the Go that built the pinned
    // golangci-lint (`UPSTREAM_BUILD_GO`), and `version_compare` only reads
    // major.minor. Derive a caller one minor below it so the mismatch holds
    // whatever that version is.
    let toolchain = guff_analysis::code::toolchain_go_version();
    let caller = one_minor_below(&toolchain);
    let want: Vec<(i64, i64, String)> = IOUTIL_CALL_SITES
        .iter()
        .map(|&(line, _, lparen, name)| {
            (
                line,
                lparen,
                format!(
                    "cannot inline call to ioutil.{name} (declared using {toolchain}) \
                     into a file using go{caller}"
                ),
            )
        })
        .collect();
    // Every site, not "at least one": an earlier revision skipped the three
    // statement-position calls (lines 24/28/32) and an `any(starts_with(…))`
    // would have passed anyway. None of them draws "should be inlined" — in an
    // older file the two arms are complementary.
    assert_eq!(ioutil_diagnostics(&caller), want);
}

/// Upstream gates on `versions.Before(caller, callee)`, so a caller at the
/// toolchain's own version is *not* a mismatch. Without this the check could
/// start firing on every `io/ioutil` call and nothing in the suite would say so.
#[test]
fn inline_flags_ioutil_calls_at_the_toolchain_version() {
    let want: Vec<(i64, i64, String)> = IOUTIL_CALL_SITES
        .iter()
        .map(|&(line, pos, _, name)| {
            (line, pos, format!("Call of ioutil.{name} should be inlined"))
        })
        .collect();
    // 16 sites and nothing else: the shapes that must stay silent are in the
    // same fixture (`ioutil.ReadDir`, which carries no directive; `ReadFile`
    // and `Discard` as values; a call through a variable), so a rule that
    // reported a use rather than a call would show up as an extra row here.
    assert_eq!(
        ioutil_diagnostics(&guff_analysis::code::toolchain_go_version()),
        want
    );
}

/// `go1.26.5` -> `1.25.0`. Panics rather than guessing: every Go this crate
/// builds under is well past 1.0, so a version that will not parse means the
/// toolchain probe itself broke, which is worth failing loudly.
fn one_minor_below(toolchain: &str) -> String {
    let v = toolchain.strip_prefix("go").unwrap_or(toolchain);
    let mut parts = v.split('.');
    let major: u32 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("unparsable toolchain version {toolchain:?}"));
    let minor: u32 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("unparsable toolchain version {toolchain:?}"));
    assert!(minor >= 1, "toolchain {toolchain:?} has no earlier minor");
    format!("{major}.{}.0", minor - 1)
}

#[test]
fn errorsas_flags_non_pointer_target() {
    let dir = support::testdata("errorsas");
    let pkg = support::typecheck_pkg("example.com/govet/errorsas", &dir.join("bad.go"));
    let messages = support::run_analyzer(errorsas_analyzer(), &pkg);
    assert!(!messages.is_empty(), "{messages:?}");
    assert!(messages[0].contains("errors.As"));
}

#[test]
fn errorsas_allows_pointer_target() {
    let dir = support::testdata("errorsas");
    let pkg = support::typecheck_pkg("example.com/govet/errorsas/ok", &dir.join("ok.go"));
    assert!(support::run_analyzer(errorsas_analyzer(), &pkg).is_empty());
}

/// A target whose underlying type is the empty interface is always allowed.
///
/// Upstream: `types.Identical(t.Underlying(), anyType)` — "a target of any is
/// always allowed, since it often indicates a value forwarded from another
/// source". `any` is an alias for `interface{}`, so the test is structural and
/// a *named* empty interface passes too. guff compared the printed name
/// against "any", which never matched (the underlying prints as
/// `interface{}`), so every `func As(err error, target any) bool { return
/// errors.As(err, target) }` wrapper was a finding — thanos has one.
#[test]
fn errorsas_allows_any_target() {
    let dir = support::testdata("errorsas");
    let pkg = support::typecheck_pkg("example.com/govet/errorsas/ok", &dir.join("ok.go"));
    let messages = support::run_analyzer(errorsas_analyzer(), &pkg);
    assert!(
        messages.is_empty(),
        "any / interface{{}} / a named empty interface are all allowed: {messages:?}"
    );
}

#[test]
fn errorsas_allows_concrete_error_pointer() {
    let dir = support::testdata("errorsas");
    let pkg = support::typecheck_pkg(
        "example.com/govet/errorsas/concrete_ok",
        &dir.join("concrete_ok.go"),
    );
    assert!(support::run_analyzer(errorsas_analyzer(), &pkg).is_empty());
}

#[test]
fn errorsas_flags_non_pointer_concrete_error() {
    let dir = support::testdata("errorsas");
    let pkg = support::typecheck_pkg(
        "example.com/govet/errorsas/concrete_bad",
        &dir.join("concrete_bad.go"),
    );
    let messages = support::run_analyzer(errorsas_analyzer(), &pkg);
    assert!(!messages.is_empty(), "{messages:?}");
    assert!(messages[0].contains("errors.As"));
}

#[test]
fn defers_flags_undelayed_since() {
    let dir = support::testdata("defers");
    let time_stub = dir.join("stub/time/time.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/defers",
        &dir.join("bad.go"),
        &[("time", &time_stub)],
    );
    let messages = support::run_analyzer(defers_analyzer(), &pkg);
    assert!(!messages.is_empty(), "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("time.Since")));
}

#[test]
fn defers_allows_guarded_since() {
    let dir = support::testdata("defers");
    let time_stub = dir.join("stub/time/time.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/defers/ok",
        &dir.join("ok.go"),
        &[("time", &time_stub)],
    );
    assert!(support::run_analyzer(defers_analyzer(), &pkg).is_empty());
}

#[test]
fn atomic_flags_direct_assignment() {
    let dir = support::testdata("atomic");
    let atomic_stub = dir.join("stub/sync/atomic/atomic.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/atomic",
        &dir.join("bad.go"),
        &[("sync/atomic", &atomic_stub)],
    );
    let messages = support::run_analyzer(atomic_analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("atomic value"));
}

#[test]
fn atomic_allows_discarded_result() {
    let dir = support::testdata("atomic");
    let atomic_stub = dir.join("stub/sync/atomic/atomic.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/atomic/ok",
        &dir.join("ok.go"),
        &[("sync/atomic", &atomic_stub)],
    );
    assert!(support::run_analyzer(atomic_analyzer(), &pkg).is_empty());
}

#[test]
fn unusedresult_flags_fmt_errorf() {
    let dir = support::testdata("unusedresult");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/unusedresult",
        &dir.join("bad.go"),
        &unusedresult_stub_refs(&unusedresult_stubs(&dir)),
    );
    let messages = support::run_analyzer(unusedresult_analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("errors.New"));
}

/// The stdlib packages the two `unusedresult` fixtures import, as stubs. The
/// analyzer keys on the callee's **package path**, so the check needs packages
/// with paths rather than bare identifiers — the very thing the defect was
/// about.
fn unusedresult_stubs(dir: &std::path::Path) -> Vec<(&'static str, std::path::PathBuf)> {
    ["errors", "fmt", "maps", "slices", "sort"]
        .into_iter()
        .map(|p| (p, dir.join("stub").join(p).join(format!("{p}.go"))))
        .collect()
}

fn unusedresult_stub_refs<'a>(
    stubs: &'a [(&'static str, std::path::PathBuf)],
) -> Vec<(&'static str, &'a std::path::Path)> {
    stubs.iter().map(|(p, path)| (*p, path.as_path())).collect()
}

#[test]
fn unusedresult_matches_the_package_path_and_the_string_methods() {
    // Upstream resolves the callee and keys on `{fn.Pkg().Path(), fn.Name()}`.
    // guff matched the identifier written before the dot, so
    // `github.com/pkg/errors.New` read as `errors.New` and was reported, while
    // the real one imported under a name was not (velero, both halves).
    //
    // Its table also held ten entries where upstream's list holds sixty — the
    // `fmt.Append*`, `maps.*` and `slices.*` families were missing entirely —
    // and there was no *method* branch at all: `Error` and `String`, and only
    // when the signature is identical to `func() string`.
    let dir = support::testdata("unusedresult");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/unusedresult",
        &dir.join("wider.go"),
        &unusedresult_stub_refs(&unusedresult_stubs(&dir)),
    );
    let messages = support::run_analyzer(unusedresult_analyzer(), &pkg);
    // Nine package-level calls and three methods; `Describe`, `Errorf(1)` and
    // the call through a func-typed variable say nothing.
    assert_eq!(messages.len(), 12, "{messages:?}");
    for want in [
        "result of errors.New call not used",
        "result of fmt.Append call not used",
        "result of fmt.Appendf call not used",
        "result of fmt.Appendln call not used",
        "result of maps.Keys call not used",
        "result of maps.Clone call not used",
        "result of slices.Clone call not used",
        "result of slices.Contains call not used",
        "result of sort.Reverse call not used",
        // The receiver is written with a nil qualifier — the package path, which
        // the golden case shows in full as
        // `(example.com/govet/unusedresult/wider.stringer)`; this harness
        // type-checks one file with no module path, so the name stands alone.
        "result of (stringer).String call not used",
        "result of (stringer).Error call not used",
        "result of (error).Error call not used",
    ] {
        assert!(messages.iter().any(|m| m == want), "{want}: {messages:?}");
    }
}

#[test]
fn bools_flags_redundant_or() {
    let dir = support::testdata("bools");
    let pkg = support::typecheck_pkg("example.com/govet/bools", &dir.join("bad.go"));
    let messages = support::run_analyzer(bools_analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("redundant"));
}

#[test]
fn bools_distinct_selectors_not_redundant() {
    // `c.a == 0 && c.b == 0` compares different fields and must not be flagged;
    // `c.a == 0 && c.a == 0` (same field) still must be. Regression for the
    // selector-operand `_` collapse that produced spurious "redundant and".
    let dir = support::testdata("bools_sel");
    let pkg = support::typecheck_pkg("example.com/govet/boolssel", &dir.join("main.go"));
    let messages = support::run_analyzer(bools_analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "expected only the identical-field case: {messages:?}");
    assert!(messages[0].contains("redundant"), "{messages:?}");
}

#[test]
fn structtag_flags_unexported_json() {
    let dir = support::testdata("structtag");
    let pkg = support::typecheck_pkg("example.com/govet/structtag", &dir.join("bad.go"));
    let messages = support::run_analyzer(structtag_analyzer(), &pkg);
    // The whole set is pinned by `structtag_renders_tags_the_way_fmt_does`;
    // what follows says why each of these four rows is the way it is.
    assert!(messages.iter().any(|m| m.contains("not exported")), "{messages:?}");
    // Tag options are not part of the name, so `a,omitempty` collides with `a`.
    assert!(
        messages
            .iter()
            .any(|m| m.contains(r#"struct field A2 repeats json tag "a" also at bad.go:10"#)),
        "{messages:?}"
    );
    // XML attributes are their own namespace, and the key says so.
    assert!(
        messages.iter().any(
            |m| m.contains(r#"struct field Kind2 repeats xml attribute tag "kind" also at bad.go:"#)
        ),
        "{messages:?}"
    );
    // `XMLName` is exempt: nothing reported for XMLNameIsExempt.
    assert!(
        !messages.iter().any(|m| m.contains("ticketing-milestone")),
        "{messages:?}"
    );
}

/// Every `structtag` finding on the fixture, as (line, message).
///
/// Upstream renders the tag it could not parse with `%#q` and the repeated
/// encoding name with `%q`, and both used to come out of Rust's `{:?}`, which
/// agrees with Go on plain ASCII and on nothing else. Underneath them the tag
/// value itself was unquoted by hand — "drop the backslash, keep the next
/// character" — which is right for `\"` and `\\` and wrong for every other
/// escape, so `"bson:\t_id"` was read as `bson:t_id`.
///
/// Pinned whole rather than with `any(contains(…))`: a wrong rendering is still
/// a message that contains "not compatible with reflect.StructTag.Get".
#[test]
fn structtag_renders_tags_the_way_fmt_does() {
    let dir = support::testdata("structtag");
    let pkg = support::typecheck_pkg("example.com/govet/structtag", &dir.join("bad.go"));
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let got: Vec<(i64, String)> = support::run_analyzer_diagnostics(structtag_analyzer(), &pkg)
        .into_iter()
        .map(|d| {
            (
                fset.position(guff::position::Pos(d.pos as i64)).line,
                d.message,
            )
        })
        .collect();
    let at = |line: i64, msg: &str| (line, msg.to_string());
    let bad_syntax = "not compatible with reflect.StructTag.Get: bad syntax for struct tag value";
    assert_eq!(
        got,
        vec![
            at(4, "struct field x has json tag but is not exported"),
            at(11, r#"struct field A2 repeats json tag "a" also at bad.go:10"#),
            at(
                24,
                r#"struct field Kind2 repeats xml attribute tag "kind" also at bad.go:23"#
            ),
            at(39, "struct field hidden has json tag but is not exported"),
            // `%#q` takes the backquote arm: plain, with a space, with a tab,
            // with a double quote, with a multibyte rune, and with a backslash
            // that a backquoted *literal* kept verbatim.
            at(52, &format!("struct field tag `bson:_id` {bad_syntax}")),
            at(53, &format!("struct field tag `bson: _id` {bad_syntax}")),
            at(54, &format!("struct field tag `bson:\t_id` {bad_syntax}")),
            at(55, &format!("struct field tag `bson:\"_id` {bad_syntax}")),
            at(56, &format!("struct field tag `bson:_idé` {bad_syntax}")),
            at(59, &format!(r"struct field tag `bson:\_id` {bad_syntax}")),
            // …and falls back to `strconv.Quote` for a backquote, a control
            // character, U+007F and a BOM. Each of these also proves the value:
            // the old unquoting turned `\n` into the letter `n`.
            at(63, &format!("struct field tag \"bson:`_id\" {bad_syntax}")),
            at(64, &format!(r#"struct field tag "bson:\n_id" {bad_syntax}"#)),
            at(65, &format!(r#"struct field tag "bson:\x7f_id" {bad_syntax}"#)),
            at(
                66,
                &format!(r#"struct field tag "bson:\ufeff_id" {bad_syntax}"#)
            ),
            // The repeats arm is plain `%q` — no backquote form even when the
            // value could take one.
            at(
                73,
                r#"struct field Apostrophe2 repeats json tag "dup'x" also at bad.go:72"#
            ),
            at(
                75,
                "struct field Backquote2 repeats json tag \"dup`y\" also at bad.go:74"
            ),
            at(
                77,
                r#"struct field Del2 repeats json tag "dup\x7fz" also at bad.go:76"#
            ),
            at(
                79,
                r#"struct field Tab2 repeats json tag "dup\tw" also at bad.go:78"#
            ),
        ],
    );
}

#[test]
fn structtag_allows_embedded_json_tag() {
    let dir = support::testdata("structtag");
    let pkg = support::typecheck_pkg("example.com/govet/structtag/ok", &dir.join("ok.go"));
    let messages = support::run_analyzer(structtag_analyzer(), &pkg);
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn composites_flags_unkeyed_imported_struct() {
    let dir = support::testdata("composites");
    let stub = dir.join("stub/other/config.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/composites",
        &dir.join("bad.go"),
        &[("example.com/govet/composites/other", &stub)],
    );
    let messages = support::run_analyzer(composites_analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("unkeyed fields"));
}

#[test]
fn composites_allows_keyed_imported_struct() {
    let dir = support::testdata("composites");
    let stub = dir.join("stub/other/config.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/composites/ok",
        &dir.join("ok.go"),
        &[("example.com/govet/composites/other", &stub)],
    );
    assert!(support::run_analyzer(composites_analyzer(), &pkg).is_empty());
}

#[test]
fn hostport_flags_sprintf_address_formats() {
    let dir = support::testdata("hostport");
    let net_stub = dir.join("stub/net/net.go");
    let fmt_stub = dir.join("stub/fmt/fmt.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/hostport",
        &dir.join("bad.go"),
        &[("net", &net_stub), ("fmt", &fmt_stub)],
    );
    let messages = support::run_analyzer(hostport_analyzer(), &pkg);
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(messages
        .iter()
        .any(|m| m.contains(r#"address format "%s:%d" does not work with IPv6"#)));
    // The variable form names the dial's line; the direct form does not.
    assert!(messages.iter().any(|m| m.contains("passed to net.Dial at L")));
}

#[test]
fn hostport_allows_joinhostport_and_undialed_formats() {
    let dir = support::testdata("hostport");
    let net_stub = dir.join("stub/net/net.go");
    let fmt_stub = dir.join("stub/fmt/fmt.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/hostport/ok",
        &dir.join("ok.go"),
        &[("net", &net_stub), ("fmt", &fmt_stub)],
    );
    assert!(support::run_analyzer(hostport_analyzer(), &pkg).is_empty());
}

#[test]
fn appends_flags_append_with_no_values() {
    let dir = support::testdata("appends");
    let pkg = support::typecheck_pkg("example.com/govet/appends", &dir.join("bad.go"));
    let messages = support::run_analyzer(appends_analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("append with no values"));
}

#[test]
fn appends_allows_values_spread_and_a_shadowed_builtin() {
    let dir = support::testdata("appends");
    let pkg = support::typecheck_pkg("example.com/govet/appends/ok", &dir.join("ok.go"));
    assert!(
        support::run_analyzer(appends_analyzer(), &pkg).is_empty(),
        "a local named `append` is not the builtin"
    );
}

#[test]
fn waitgroup_flags_add_inside_the_goroutine() {
    let dir = support::testdata("waitgroup");
    let stub = dir.join("stub/sync/sync.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/waitgroup",
        &dir.join("bad.go"),
        &[("sync", &stub)],
    );
    let messages = support::run_analyzer(waitgroup_analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("WaitGroup.Add called from inside new goroutine"));
}

#[test]
fn waitgroup_wants_add_as_the_goroutines_first_statement() {
    let dir = support::testdata("waitgroup");
    let stub = dir.join("stub/sync/sync.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/waitgroup/ok",
        &dir.join("ok.go"),
        &[("sync", &stub)],
    );
    assert!(
        support::run_analyzer(waitgroup_analyzer(), &pkg).is_empty(),
        "upstream matches a fixed stack shape whose ExprStmt is Block.List[0]"
    );
}

#[test]
fn nilfunc_flags_func_nil_comparison() {
    let dir = support::testdata("nilfunc");
    let pkg = support::typecheck_pkg("example.com/govet/nilfunc", &dir.join("bad.go"));
    let messages = support::run_analyzer(nilfunc_analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("comparison of function"));
}

#[test]
fn nilfunc_allows_pointer_nil_comparison() {
    let dir = support::testdata("nilfunc");
    let pkg = support::typecheck_pkg("example.com/govet/nilfunc/ok", &dir.join("ok.go"));
    assert!(support::run_analyzer(nilfunc_analyzer(), &pkg).is_empty());
}

/// `nilness` is the only SSA-based analyzer in `guff-govet`, and every one of
/// its report categories is a distinct instruction shape, so this pins the
/// **exact set** of (line, column, message) triples. The columns matter as
/// much as the messages: three of the shapes here (`*p`, `<-c`, and the
/// implicit `&s[i]` of a `for range`) only report at the right column because
/// guff-ssa now carries the source position through `emitLoad`, the unary
/// operator, and `rangeIndexed` — before that they were reported at the wrong
/// place, or (position 0) not at all.
///
/// The fixture also holds nine shapes that must stay silent — a static method
/// call on a nil receiver, `len` and index reads of a nil map/slice/chan, a
/// zero-valued struct passed to `panic`, a reloaded struct field, the pruned
/// arm of a tautology, and a `MakeInterface` of an unconstrained type parameter. Measured against
/// golangci-lint 2.12.2 with `govet.enable: [nilness]`: 28 findings, and this
/// list is that output — plus 218, a comma-ok assertion to an interface,
/// which x/tools v0.53's isNillable (golangci-lint 2.16.0) treats as nil.
#[test]
fn nilness_reports_every_category_at_upstreams_position() {
    let dir = support::testdata("nilness");
    let pkg = support::typecheck_pkg("example.com/govet/nilness", &dir.join("bad.go"));
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64, String)> =
        support::run_analyzer_diagnostics(nilness_analyzer(), &pkg)
            .into_iter()
            .map(|d| {
                let p = fset.position(guff::position::Pos(d.pos as i64));
                (p.line, p.column, d.message)
            })
            .collect();
    got.sort();

    let at = |line: i64, col: i64, msg: &str| (line, col, msg.to_string());
    assert_eq!(
        got,
        vec![
            at(20, 7, "tautological condition: nil == nil"),
            at(27, 7, "tautological condition: non-nil != nil"),
            at(34, 7, "impossible condition: non-nil == nil"),
            at(41, 8, "impossible condition: nil != nil"),
            at(49, 8, "tautological condition: nil == nil"),
            at(59, 7, "impossible condition: non-nil == nil"),
            at(66, 7, "impossible condition: non-nil == nil"),
            at(75, 12, "nil dereference in field selection"),
            at(82, 10, "nil dereference in load"),
            at(89, 3, "nil dereference in store"),
            at(95, 4, "nil dereference in map update"),
            at(101, 3, "range over nil map"),
            at(109, 3, "receive from nil channel"),
            at(115, 5, "send to nil channel"),
            at(121, 11, "index of nil slice"),
            at(128, 21, "range of nil slice"),
            at(136, 11, "nil dereference in array index operation"),
            at(143, 21, "nil dereference in array index operation"),
            at(151, 11, "nil dereference in slice operation"),
            at(158, 12, "nil dereference in type assertion"),
            at(165, 6, "nil dereference in dynamic method call"),
            at(171, 4, "nil dereference in dynamic function call"),
            at(177, 3, "nil dereference in dynamic function call"),
            at(178, 3, "nil dereference in dynamic function call"),
            at(195, 7, "panic with nil value"),
            at(209, 12, "nil dereference in field selection"),
            at(218, 6, "nil dereference in dynamic method call"),
            at(232, 6, "nil dereference in dynamic method call"),
            at(278, 7, "impossible condition: non-nil == nil"),
        ],
    );
}

/// The IR does not contain the statements after a call that cannot return.
/// `buildssa` hands go/ssa the `ctrlflow` no-return predicate, `emitCall` puts
/// a `Panic` behind such a call and starts an unreachable block, and
/// `deleteUnreachableBlocks` removes the rest — so by the time any analyzer
/// runs, the join block below has a single live predecessor and `err` is
/// provably nil in it.
///
/// nilness is the visible consequence, so it is what this asserts. The fixture
/// also holds the two shapes that must stay silent: the same code with a call
/// that *does* return (an implementation that cut after every call would still
/// pass without it), and a use after a branch that aborts, which is still
/// reachable. Measured against golangci-lint 2.12.2: one finding, and this is
/// it.
#[test]
fn nilness_sees_the_ir_cut_after_a_call_that_cannot_return() {
    let dir = support::testdata("nilness");
    let stub = dir.join("stub/log/log.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/nilness/noreturn",
        &dir.join("noreturn.go"),
        &[("log", &stub)],
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let got: Vec<(i64, i64, String)> =
        support::run_analyzer_diagnostics(nilness_analyzer(), &pkg)
            .into_iter()
            .map(|d| {
                let p = fset.position(guff::position::Pos(d.pos as i64));
                (p.line, p.column, d.message)
            })
            .collect();
    assert_eq!(
        got,
        vec![(22, 9, "impossible condition: nil != nil".to_string())],
    );
}

/// x/tools v0.50 skips a function declared `//go:cgo_unsafe_args` — and the
/// closures inside it — because cgo's magic is invisible to SSA. f21/f22 are
/// upstream's own testdata; f23 is the same body without the directive.
#[test]
fn nilness_skips_cgo_unsafe_args_functions() {
    let dir = support::testdata("nilness");
    let pkg = support::typecheck_pkg(
        "example.com/govet/nilness/cgo",
        &dir.join("cgo_unsafe_args.go"),
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let got: Vec<(i64, String)> = support::run_analyzer_diagnostics(nilness_analyzer(), &pkg)
        .into_iter()
        .map(|d| (fset.position(guff::position::Pos(d.pos as i64)).line, d.message))
        .collect();
    assert_eq!(
        got,
        vec![(27, "nil dereference in load".to_string())],
    );
}

#[test]
fn unreachable_flags_code_after_return() {
    let dir = support::testdata("unreachable");
    let pkg = support::typecheck_pkg("example.com/govet/unreachable", &dir.join("bad.go"));
    let messages = support::run_analyzer(unreachable_analyzer(), &pkg);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("unreachable code"));
}

#[test]
fn unreachable_allows_conditional_return() {
    let dir = support::testdata("unreachable");
    let pkg = support::typecheck_pkg("example.com/govet/unreachable/ok", &dir.join("ok.go"));
    assert!(support::run_analyzer(unreachable_analyzer(), &pkg).is_empty());
}

#[test]
fn buildtag_flags_misplaced_directive() {
    let dir = support::testdata("buildtag");
    let pkg = support::typecheck_pkg("example.com/govet/buildtag", &dir.join("bad.go"));
    let messages = support::run_analyzer(buildtag_analyzer(), &pkg);
    assert!(!messages.is_empty(), "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("go:build")));
}

#[test]
fn buildtag_allows_header_directive() {
    let dir = support::testdata("buildtag");
    let pkg = support::typecheck_pkg("example.com/govet/buildtag/ok", &dir.join("ok.go"));
    assert!(support::run_analyzer(buildtag_analyzer(), &pkg).is_empty());
}

#[test]
fn directive_flags_debug_in_library() {
    let dir = support::testdata("directive");
    let pkg = support::typecheck_pkg("example.com/govet/directive", &dir.join("bad.go"));
    let messages = support::run_analyzer(directive_analyzer(), &pkg);
    assert!(!messages.is_empty(), "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("go:debug")));
}

#[test]
fn directive_allows_main_package() {
    let dir = support::testdata("directive");
    let pkg = support::typecheck_pkg("example.com/govet/directive/ok", &dir.join("ok.go"));
    assert!(support::run_analyzer(directive_analyzer(), &pkg).is_empty());
}

#[test]
fn cgocall_flags_chan_argument() {
    let dir = support::testdata("cgocall");
    let pkg = support::typecheck_with_config(
        "example.com/govet/cgocall",
        &dir.join("bad.go"),
        &[],
        Config {
            fake_import_c: true,
            ..Config::default()
        },
    );
    let messages = support::run_analyzer(cgocall_analyzer(), &pkg);
    assert!(!messages.is_empty(), "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("pointer")));
}

#[test]
fn cgocall_allows_scalar_argument() {
    let dir = support::testdata("cgocall");
    let pkg = support::typecheck_with_config(
        "example.com/govet/cgocall/ok",
        &dir.join("ok.go"),
        &[],
        Config {
            fake_import_c: true,
            ..Config::default()
        },
    );
    assert!(support::run_analyzer(cgocall_analyzer(), &pkg).is_empty());
}

#[test]
fn ifaceassert_flags_impossible_assertion() {
    let dir = support::testdata("ifaceassert");
    let pkg = support::typecheck_pkg("example.com/govet/ifaceassert", &dir.join("bad.go"));
    let messages = support::run_analyzer(ifaceassert_analyzer(), &pkg);
    assert!(!messages.is_empty(), "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("impossible type assertion")));
}

#[test]
fn ifaceassert_allows_compatible_interfaces() {
    let dir = support::testdata("ifaceassert");
    let pkg = support::typecheck_pkg("example.com/govet/ifaceassert/ok", &dir.join("ok.go"));
    assert!(support::run_analyzer(ifaceassert_analyzer(), &pkg).is_empty());
}

/// A free type parameter means there is no conclusion to draw.
///
/// `assertableTo` opens with `if free.Has(V) || free.Has(T) { return nil }`
/// (x/tools v0.44.0, `passes/ifaceassert/ifaceassert.go`), so an interface
/// instantiated with the enclosing function's own type parameters is never
/// compared against anything. `Concrete` is the other half: instantiate both
/// sides and nothing is free, so the real conflict is still reported.
///
/// Measured against golangci-lint 2.12.2 on all three shapes.
#[test]
fn ifaceassert_skips_free_type_parameters() {
    let dir = support::testdata("ifaceassert");
    let pkg = support::typecheck_pkg(
        "example.com/govet/ifaceassert/generic",
        &dir.join("generic.go"),
    );
    let mut messages = support::run_analyzer(ifaceassert_analyzer(), &pkg);
    messages.sort();
    assert_eq!(
        messages.len(),
        2,
        "only Concrete and NestedConcrete are findings: {messages:?}"
    );
    assert!(
        messages[0].contains("Merge[int, string]") && messages[0].contains("Merge[string, int]"),
        "{messages:?}"
    );
    assert!(
        messages[1].contains("map[string][]int"),
        "{messages:?}"
    );
}

#[test]
fn loopclosure_flags_captured_loop_var() {
    let dir = support::testdata("loopclosure");
    // loopclosure only reports before Go 1.22 (per-iteration loop variables).
    // Pin the module version so the check does not depend on whatever Go
    // toolchain happens to be installed.
    let pkg = support::with_go_version(
        support::typecheck_pkg("example.com/govet/loopclosure", &dir.join("bad.go")),
        "1.21",
    );
    let messages = support::run_analyzer(loopclosure_analyzer(), &pkg);
    assert!(!messages.is_empty(), "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("loop variable")));
}

/// Upstream's `reportCaptured` is `ast.Inspect` over the whole statement, so a
/// loop variable is found wherever it is used inside the literal. guff used to
/// walk a hand-picked subset (statement bodies and a few expression kinds) and
/// missed 11 of these 24: conditions, switch tags, `var` declarations, composite
/// literals, a labeled statement, `i++`, a send and an `if` init.
#[test]
fn loopclosure_walks_every_nested_statement_kind() {
    let dir = support::testdata("loopclosure");
    let pkg = support::with_go_version(
        support::typecheck_pkg("example.com/govet/loopclosure/nested", &dir.join("nested.go")),
        "1.21",
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64, String)> =
        support::run_analyzer_diagnostics(loopclosure_analyzer(), &pkg)
            .into_iter()
            .map(|d| {
                let p = fset.position(guff::position::Pos(d.pos as i64));
                (p.line, p.column, d.message)
            })
            .collect();
    got.sort();

    // `go vet -loopclosure` (x/tools v0.52) on the same file, in a go1.21
    // module: 24 findings.
    let row = |line: i64, col: i64, var: &str| {
        (line, col, format!("loop variable {var} captured by func literal"))
    };
    assert_eq!(
        got,
        vec![
            row(8, 7, "v"),   // if condition
            row(9, 9, "i"),
            row(10, 14, "v"), // else-if condition
            row(11, 10, "v"),
            row(13, 11, "i"),
            row(15, 20, "v"), // for condition
            row(16, 13, "i"),
            row(19, 12, "i"),
            row(21, 11, "v"), // switch tag
            row(23, 9, "i"),
            row(25, 16, "v"), // var declaration
            row(28, 9, "v"),
            row(32, 9, "i"),
            row(35, 10, "v"),
            row(37, 11, "i"), // go call argument
            row(38, 14, "v"), // defer call argument
            row(39, 40, "i"), // nested literal
            row(44, 9, "v"),
            row(46, 24, "i"), // composite literal
            row(55, 8, "i"),  // labeled statement
            row(56, 4, "i"),  // i++
            row(57, 10, "v"), // send
            row(58, 12, "v"), // if init
            row(60, 12, "i"), // var declaration
        ]
    );
}

/// Which statement is "last" (recursively through if / else-if / else, loops,
/// switches and select), the bare-node assertions upstream makes on the literal
/// and the range key, an assignment `post`, and `t.Run` subtests after
/// `t.Parallel()` — `go vet -loopclosure` (x/tools v0.52) gives exactly these.
#[test]
fn loopclosure_last_statements_and_parallel_subtests() {
    let dir = support::testdata("loopclosure");
    let pkg = support::with_go_version(
        support::typecheck_with_deps(
            "example.com/govet/loopclosure/last",
            &dir.join("last.go"),
            &[("testing", &dir.join("stub/testing/testing.go"))],
        ),
        "1.21",
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64, String)> =
        support::run_analyzer_diagnostics(loopclosure_analyzer(), &pkg)
            .into_iter()
            .map(|d| {
                let p = fset.position(guff::position::Pos(d.pos as i64));
                (p.line, p.column, d.message)
            })
            .collect();
    got.sort();
    let row = |line: i64, col: i64, var: &str| {
        (line, col, format!("loop variable {var} captured by func literal"))
    };
    assert_eq!(
        got,
        vec![
            row(12, 20, "i"), // if
            row(14, 20, "i"), // else if
            row(16, 23, "i"), // second else if (was skipped)
            row(18, 20, "i"), // else
            row(23, 20, "i"), // nested range under for
            row(29, 20, "i"),
            row(32, 20, "v"),
            row(38, 23, "i"), // type switch
            row(44, 20, "i"), // select
            row(64, 19, "p"), // assignment post
            row(73, 8, "v"),  // after t.Parallel()
            row(84, 8, "i"),
        ]
    );
}

/// A `//go:build go1.22` file in a go1.21 module is not checked, an untagged
/// one is. This harness type-checks one file per package, so it cannot show
/// the gate is per *file* (`FileUsesGoVersion` reads `TypesInfo.FileVersions`)
/// rather than per package — the old any-file-below-1.22 gate passes this test
/// too. The golden case `govet-loopclosure` pins that half: `last/` holds
/// `last.go` and `later.go` in one package and only `last.go` is reported.
/// (golangci-lint also drops the whole analyzer when `run.go` is 1.22 or later;
/// that lives in guff-lint's settings.)
#[test]
fn loopclosure_gates_on_the_file_version() {
    let dir = support::testdata("loopclosure");
    let later = support::with_go_version(
        support::typecheck_pkg("example.com/govet/loopclosure/last", &dir.join("later.go")),
        "1.21",
    );
    assert!(support::run_analyzer(loopclosure_analyzer(), &later).is_empty());
    let bad = support::with_go_version(
        support::typecheck_pkg("example.com/govet/loopclosure", &dir.join("bad.go")),
        "1.21",
    );
    assert_eq!(support::run_analyzer(loopclosure_analyzer(), &bad).len(), 1);
}

#[test]
fn loopclosure_allows_shadowed_loop_var() {
    let dir = support::testdata("loopclosure");
    let pkg = support::typecheck_pkg("example.com/govet/loopclosure/ok", &dir.join("ok.go"));
    assert!(support::run_analyzer(loopclosure_analyzer(), &pkg).is_empty());
}

#[test]
fn sigchanyzer_flags_unbuffered_notify() {
    let dir = support::testdata("sigchanyzer");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/sigchanyzer",
        &dir.join("bad.go"),
        &[
            ("os/signal", &dir.join("stub/os/signal/signal.go")),
            ("os", &dir.join("stub/os/os.go")),
        ],
    );
    let messages = support::run_analyzer(sigchanyzer_analyzer(), &pkg);
    assert!(!messages.is_empty(), "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("signal.Notify")));
}

/// `signal.Notify(make(chan os.Signal), ...)` is the one shape upstream
/// exempts (golang/go#45043); the condition used to be inverted, so this was
/// the only shape guff reported.
#[test]
fn sigchanyzer_allows_inline_make() {
    let dir = support::testdata("sigchanyzer");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/sigchanyzer/inlinemake",
        &dir.join("inline_make.go"),
        &[
            ("os/signal", &dir.join("stub/os/signal/signal.go")),
            ("os", &dir.join("stub/os/os.go")),
        ],
    );
    assert!(support::run_analyzer(sigchanyzer_analyzer(), &pkg).is_empty());
}

#[test]
fn sigchanyzer_allows_buffered_channel() {
    let dir = support::testdata("sigchanyzer");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/sigchanyzer/ok",
        &dir.join("ok.go"),
        &[
            ("os/signal", &dir.join("stub/os/signal/signal.go")),
            ("os", &dir.join("stub/os/os.go")),
        ],
    );
    assert!(support::run_analyzer(sigchanyzer_analyzer(), &pkg).is_empty());
}

#[test]
fn slog_flags_missing_value() {
    let dir = support::testdata("slog");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/slog",
        &dir.join("bad.go"),
        &[("log/slog", &dir.join("stub/log/slog/slog.go"))],
    );
    let messages = support::run_analyzer(slog_analyzer(), &pkg);
    assert!(!messages.is_empty(), "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("slog")));
}

#[test]
fn slog_allows_balanced_pairs() {
    let dir = support::testdata("slog");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/slog/ok",
        &dir.join("ok.go"),
        &[("log/slog", &dir.join("stub/log/slog/slog.go"))],
    );
    assert!(support::run_analyzer(slog_analyzer(), &pkg).is_empty());
}

#[test]
fn slog_allows_attr_helpers() {
    // slog.Any / slog.String return slog.Attr; must not be flagged as a missing
    // key/value (regression for is_type_named checking underlying()).
    let dir = support::testdata("slog");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/slog/attr_ok",
        &dir.join("attr_ok.go"),
        &[("log/slog", &dir.join("stub/log/slog/slog.go"))],
    );
    assert!(
        support::run_analyzer(slog_analyzer(), &pkg).is_empty(),
        "{:?}",
        support::run_analyzer(slog_analyzer(), &pkg)
    );
}

#[test]
fn stdmethods_flags_bad_unwrap() {
    let dir = support::testdata("stdmethods");
    let pkg = support::typecheck_pkg("example.com/govet/stdmethods", &dir.join("bad.go"));
    let messages = support::run_analyzer(stdmethods_analyzer(), &pkg);
    assert!(!messages.is_empty(), "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("Unwrap")));
    // Non-error receivers / interface Unwrap() T must not be flagged (x/tools parity).
    assert_eq!(
        messages.iter().filter(|m| m.contains("Unwrap")).count(),
        1,
        "expected only MyError.Unwrap FP, got {messages:?}"
    );
}

#[test]
fn stdmethods_allows_correct_unwrap() {
    let dir = support::testdata("stdmethods");
    let pkg = support::typecheck_pkg("example.com/govet/stdmethods/ok", &dir.join("ok.go"));
    assert!(support::run_analyzer(stdmethods_analyzer(), &pkg).is_empty());
}

/// Two different report positions live in one analyzer, and the messages do
/// not say which is which: `checkExampleName` uses `pass.Reportf(fn.Pos(), …)`
/// — the `func` keyword — while `checkTest`'s malformed-name finding uses
/// `pass.ReportRangef(fn.Name, …)` and lands on the identifier. guff used the
/// identifier for both. The hunt tier does not compare columns, so on
/// go-ethereum the wrong column read as a *match*; only the golden tier and
/// this test look at it. So pin `(line, column)` and the **count**.
#[test]
fn tests_reports_example_signature_at_the_func_keyword() {
    let dir = support::testdata("tests");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/tests",
        &dir.join("bad_test.go"),
        &[("testing", &dir.join("stub/testing/testing.go"))],
    );
    let fset = pkg.fset.clone().expect("fixture has a FileSet");
    let mut got: Vec<(i64, i64, String)> = support::run_analyzer_diagnostics(tests_analyzer(), &pkg)
        .into_iter()
        .map(|d| {
            let p = fset.position(guff::position::Pos(d.pos as i64));
            (p.line, p.column, d.message)
        })
        .collect();
    got.sort();

    assert_eq!(
        got,
        vec![
            // `ReportRangef(fn.Name, …)`: column 6, the identifier.
            (
                5,
                6,
                "Testbad has malformed name: first letter after 'Test' must not be lowercase"
                    .to_string(),
            ),
            // `Reportf(fn.Pos(), …)`: column 1, the `func` keyword.
            (18, 1, "Example should return nothing".to_string()),
            (20, 1, "Example_suffix should be niladic".to_string()),
        ],
        "tests findings"
    );
}

/// Upstream's `run` skips each file whose own name does not end in `_test.go`.
/// guff asked whether *any* file in the package was a test file, so an ordinary
/// file sitting next to a test got the Example rules applied to it —
/// go-ethereum's `metrics/internal/sampledata.go` declares
/// `func ExampleMetrics() metrics.Registry` and is not a test file at all.
///
/// The fixture holds the same two shapes as `bad_test.go`, so this is the
/// control for the test above: reported there, silent here.
#[test]
fn tests_ignores_a_file_that_is_not_a_test_file() {
    let dir = support::testdata("tests_nontest");
    let pkg = support::typecheck_pkg("example.com/govet/tests_nontest", &dir.join("example.go"));
    let messages = support::run_analyzer(tests_analyzer(), &pkg);
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn tests_allows_valid_name() {
    let dir = support::testdata("tests");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/tests/ok",
        &dir.join("ok_test.go"),
        &[("testing", &dir.join("stub/testing/testing.go"))],
    );
    assert!(support::run_analyzer(tests_analyzer(), &pkg).is_empty());
}

#[test]
fn timeformat_flags_bad_layout() {
    let dir = support::testdata("timeformat");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/timeformat",
        &dir.join("bad.go"),
        &[("time", &dir.join("stub/time/time.go"))],
    );
    let messages = support::run_analyzer(timeformat_analyzer(), &pkg);
    assert!(!messages.is_empty(), "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("2006-02-01")));
}

#[test]
fn timeformat_allows_good_layout() {
    let dir = support::testdata("timeformat");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/timeformat/ok",
        &dir.join("ok.go"),
        &[("time", &dir.join("stub/time/time.go"))],
    );
    assert!(support::run_analyzer(timeformat_analyzer(), &pkg).is_empty());
}

#[test]
fn unmarshal_flags_non_pointer() {
    let dir = support::testdata("unmarshal");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/unmarshal",
        &dir.join("bad.go"),
        &[("encoding/json", &dir.join("stub/encoding/json/json.go"))],
    );
    let messages = support::run_analyzer(unmarshal_analyzer(), &pkg);
    assert!(!messages.is_empty(), "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("non-pointer")));
}

#[test]
fn unmarshal_allows_pointer() {
    let dir = support::testdata("unmarshal");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/unmarshal/ok",
        &dir.join("ok.go"),
        &[("encoding/json", &dir.join("stub/encoding/json/json.go"))],
    );
    assert!(support::run_analyzer(unmarshal_analyzer(), &pkg).is_empty());
}

#[test]
fn unsafeptr_flags_slice_header() {
    let dir = support::testdata("unsafeptr");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/unsafeptr",
        &dir.join("bad.go"),
        &[("reflect", &dir.join("stub/reflect/reflect.go"))],
    );
    let messages = support::run_analyzer(unsafeptr_analyzer(), &pkg);
    assert!(!messages.is_empty(), "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("unsafe.Pointer")));
}

#[test]
fn unsafeptr_allows_safe_code() {
    let dir = support::testdata("unsafeptr");
    let pkg = support::typecheck_pkg("example.com/govet/unsafeptr/ok", &dir.join("ok.go"));
    assert!(support::run_analyzer(unsafeptr_analyzer(), &pkg).is_empty());
}

#[test]
fn httpresponse_flags_defer_before_error_check() {
    let dir = support::testdata("httpresponse");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/httpresponse",
        &dir.join("bad.go"),
        &[("net/http", &dir.join("stub/net/http/http.go"))],
    );
    let messages = support::run_analyzer(httpresponse_analyzer(), &pkg);
    // Six, not one: the package-level call, the two http.Client methods, the
    // two blocks nested in a loop and a func literal, and the selector whose
    // root is `h`. Anything less means the walk stopped somewhere.
    assert_eq!(messages.len(), 6, "{messages:?}");
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.as_str() == "using resp before checking for errors")
            .count(),
        5,
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m == "using h before checking for errors"),
        "{messages:?}"
    );
}

#[test]
fn httpresponse_allows_checked_error() {
    let dir = support::testdata("httpresponse");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/httpresponse/ok",
        &dir.join("ok.go"),
        &[("net/http", &dir.join("stub/net/http/http.go"))],
    );
    assert!(support::run_analyzer(httpresponse_analyzer(), &pkg).is_empty());
}

#[test]
fn lostcancel_flags_discarded_cancel() {
    let dir = support::testdata("lostcancel");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/lostcancel",
        &dir.join("bad.go"),
        &[
            ("context", &dir.join("stub/context/context.go")),
            ("time", &dir.join("stub/time/time.go")),
        ],
    );
    let messages = support::run_analyzer(lostcancel_analyzer(), &pkg);
    assert!(
        messages.iter().filter(|m| m.contains("discarded")).count() >= 2,
        "expected discarded-cancel in FuncDecl and FuncLit, got {messages:?}"
    );}

/// The path shapes in `paths.go`. Positions and wording are pinned against
/// golangci-lint by `compat/golden/cases/govet`; this test guards the
/// shape of the answer (which functions, how many reports, whose name is in the
/// message) without needing golangci-lint on PATH.
#[test]
fn lostcancel_reports_uncovered_paths() {
    let dir = support::testdata("lostcancel");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/lostcancel/paths",
        &dir.join("paths.go"),
        &[
            ("context", &dir.join("stub/context/context.go")),
            ("time", &dir.join("stub/time/time.go")),
        ],
    );
    let messages = support::run_analyzer(lostcancel_analyzer(), &pkg);

    let not_all_paths = messages
        .iter()
        .filter(|m| m.ends_with("function is not used on all paths (possible context leak)"))
        .count();
    let reachable_return = messages
        .iter()
        .filter(|m| m.starts_with("this return statement may be reached without using the "))
        .count();
    let discarded = messages.iter().filter(|m| m.contains("discarded")).count();

    // 12 `leak*` functions report a pair, `leakDiscarded` reports once.
    assert_eq!(not_all_paths, 12, "{messages:#?}");
    assert_eq!(reachable_return, 12, "{messages:#?}");
    assert_eq!(discarded, 1, "{messages:#?}");
    assert_eq!(messages.len(), 25, "{messages:#?}");

    // The variable's own name goes into both messages, not a literal "cancel".
    assert!(
        messages
            .iter()
            .any(|m| m == "the kill function is not used on all paths (possible context leak)"),
        "{messages:#?}"
    );
    assert!(
        messages.iter().any(|m| m
            .starts_with("this return statement may be reached without using the kill var defined on line ")),
        "{messages:#?}"
    );
}

/// go/cfg treats **each `ValueSpec` as its own statement**, so a cancel handed
/// to a sibling spec of the same `var (…)` group is inside the remainder of the
/// defining block that upstream scans for a use.
///
/// The search here walks the statement list, where the group is one element,
/// and starts after it — so flipt's
/// `var ( ctx, cancel = context.WithCancel(…); store = &Store{shutdown: cancel} )`
/// looked like a cancel that is never used. `ok.go` carries it at one and two
/// specs' distance, plus the separate-statement spelling that always worked;
/// `lostcancel_allows_deferred_cancel` requires the file to stay empty, and
/// this names why those three functions are in it.
#[test]
fn lostcancel_sees_a_use_in_a_sibling_var_spec() {
    let dir = support::testdata("lostcancel");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/lostcancel/ok",
        &dir.join("ok.go"),
        &[
            ("context", &dir.join("stub/context/context.go")),
            ("time", &dir.join("stub/time/time.go")),
        ],
    );
    let messages = support::run_analyzer(lostcancel_analyzer(), &pkg);
    assert!(messages.is_empty(), "{messages:?}");
    let src = std::fs::read_to_string(dir.join("ok.go")).expect("fixture readable");
    for needle in ["siblingSpecUsesCancel", "twoSpecsLater", "separateStatements"] {
        assert!(src.contains(needle), "ok.go lost {needle}");
    }
}

#[test]
fn lostcancel_allows_deferred_cancel() {
    let dir = support::testdata("lostcancel");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/lostcancel/ok",
        &dir.join("ok.go"),
        &[
            ("context", &dir.join("stub/context/context.go")),
            ("time", &dir.join("stub/time/time.go")),
        ],
    );
    assert!(support::run_analyzer(lostcancel_analyzer(), &pkg).is_empty());
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod framepointer_tests {
    use std::path::PathBuf;

    use super::*;

    fn asm_fixture(name: &str) -> PathBuf {
        support::testdata("framepointer").join(name)
    }

    #[test]
    #[cfg(target_arch = "aarch64")]
    fn framepointer_flags_clobber_arm64() {
        let dir = support::testdata("framepointer");
        let pkg = support::typecheck_with_other_files(
            "example.com/govet/framepointer",
            &dir.join("asm.go"),
            &[asm_fixture("bad_arm64.s")],
            &[],
        );
        let messages = support::run_analyzer(framepointer_analyzer(), &pkg);
        assert_eq!(messages.len(), 2, "{messages:?}");
        assert!(
            messages
                .iter()
                .all(|m| m.contains("frame pointer is clobbered before saving"))
        );
    }

    #[test]
    #[cfg(target_arch = "aarch64")]
    fn framepointer_allows_saved_fp_arm64() {
        let dir = support::testdata("framepointer");
        let pkg = support::typecheck_with_other_files(
            "example.com/govet/framepointer/ok",
            &dir.join("asm.go"),
            &[asm_fixture("ok_arm64.s")],
            &[],
        );
        assert!(support::run_analyzer(framepointer_analyzer(), &pkg).is_empty());
    }

    #[test]
    #[cfg(target_arch = "x86_64")]
    fn framepointer_flags_clobber_amd64() {
        let dir = support::testdata("framepointer");
        let pkg = support::typecheck_with_other_files(
            "example.com/govet/framepointer",
            &dir.join("asm.go"),
            &[asm_fixture("bad_amd64.s")],
            &[],
        );
        let messages = support::run_analyzer(framepointer_analyzer(), &pkg);
        assert_eq!(messages.len(), 2, "{messages:?}");
        assert!(
            messages
                .iter()
                .all(|m| m.contains("frame pointer is clobbered before saving"))
        );
    }

    #[test]
    #[cfg(target_arch = "x86_64")]
    fn framepointer_allows_saved_fp_amd64() {
        let dir = support::testdata("framepointer");
        let pkg = support::typecheck_with_other_files(
            "example.com/govet/framepointer/ok",
            &dir.join("asm.go"),
            &[asm_fixture("ok_amd64.s")],
            &[],
        );
        assert!(support::run_analyzer(framepointer_analyzer(), &pkg).is_empty());
    }
}

#[test]
fn testinggoroutine_flags_forbidden_calls_from_goroutines() {
    let dir = support::testdata("testinggoroutine");
    let stub = dir.join("stub/testing/testing.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/testinggoroutine",
        &dir.join("bad_test.go"),
        &[("testing", &stub)],
    );
    let messages = support::run_analyzer(testinggoroutine_analyzer(), &pkg);
    // Every shape of region: the go statement itself, a literal, a variable
    // holding a literal, a function of this package, and (*testing.B).
    assert_eq!(messages.len(), 8, "{messages:?}");
    assert!(messages
        .iter()
        .any(|m| m.contains("call to (*testing.T).Fatal from a non-test goroutine")));
    // The identifier that reached the region is named, and so is the method.
    assert!(messages
        .iter()
        .any(|m| m.contains("(fn calls (*testing.T).FailNow)")));
    assert!(messages
        .iter()
        .any(|m| m.contains("(helper calls (*testing.T).Fatal)")));
    assert!(messages
        .iter()
        .any(|m| m.contains("call to (*testing.B).Fatal")));
}

#[test]
fn testinggoroutine_leaves_the_tests_own_goroutine_alone() {
    let dir = support::testdata("testinggoroutine");
    let stub = dir.join("stub/testing/testing.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/testinggoroutine/ok",
        &dir.join("ok_test.go"),
        &[("testing", &stub)],
    );
    // Includes the two shapes that are easy to get wrong: Errorf (no Goexit)
    // inside a goroutine, and a t.Fatal inside a subtest nested in one — the
    // subtest region claims it, so upstream says nothing.
    let messages = support::run_analyzer(testinggoroutine_analyzer(), &pkg);
    assert!(messages.is_empty(), "{messages:?}");
}

/// The two rules that decide whether printf looks at an operand at all.
///
/// **`isFormatter`.** A value that might format itself makes every other check
/// meaningless, so upstream skips the operand — verb *and* type. Its test is
/// generous: any interface that is not a type parameter counts, because the
/// dynamic value could implement `fmt.Formatter`. That is the whole reason
/// `t.Fatalf("err %r", err)` is silent while `fmt.Sprintf("s %y", s)` is
/// reported, and guff had been reporting both.
///
/// `%w` is exempt from the test — every `%w` operand is an interface, so
/// applying it there would delete the error-wrapping diagnostics outright.
///
/// **Byte arrays.** `[N]byte` prints like a string for the string verbs, "same
/// as slice" upstream — and **byte only**: `[]rune` under `%s` is a finding,
/// because `fmt` prints it as a list of int32.
#[test]
fn printf_skips_operands_that_might_format_themselves() {
    let dir = support::testdata("printf");
    let stub = dir.join("stub/fmt/print.go");
    let pkg = support::typecheck_with_deps(
        "example.com/govet/printf/formatter",
        &dir.join("formatter.go"),
        &[("fmt", &stub)],
    );
    let mut messages = support::run_analyzer(printf_analyzer(), &pkg);
    messages.sort();

    // Exactly the five `// fires` functions. The eight silent ones are what
    // this pins: four operands that might be formatters, three byte-array or
    // byte-slice shapes, and the `%w` that really is wrapping.
    assert_eq!(
        messages,
        vec![
            "fmt.Sprintf does not support error-wrapping directive %w".to_string(),
            "fmt.Sprintf format %s has arg a of wrong type [3]int".to_string(),
            "fmt.Sprintf format %s has arg r of wrong type []rune".to_string(),
            "fmt.Sprintf format %y has unknown verb y".to_string(),
            "fmt.Sprintf format %y has unknown verb y".to_string(),
        ],
        "{messages:?}"
    );
}
