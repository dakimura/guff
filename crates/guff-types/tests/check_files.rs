//! Tests for the `check_files` driver (chunk 32) — type-checking a whole
//! (small) package end-to-end. This is the first proof that the checker runs
//! collect → package_objects → process_delayed over real source.

use guff::parser::{parse_file, Mode};
use guff::position::FileSet;

use guff_types::arena::ObjectData;
use guff_types::scope::lookup as scope_lookup;
use guff_types::{Checker, Config, TypeKind};

fn parse(src: &str) -> guff::ast::File {
    let fset = FileSet::new();
    parse_file(&fset, "test.go", src.as_bytes(), Mode::NONE).expect("parse should succeed")
}

fn check_src(src: &str) -> Checker {
    let mut check = Checker::new(Config::default());
    check.check_files(vec![parse(src)]);
    check
}

#[test]
fn small_package_checks_without_errors() {
    let check = check_src(
        "package p\n\
         type T int\n\
         const c = 5\n\
         var x int = c\n\
         var y = x + 1\n\
         func f(a int) int { return a }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );

    let pkg_scope = check.packages.get(check.pkg).scope();
    let lk = |n: &str| scope_lookup(&check.scopes, pkg_scope, n).expect(n);

    // T is a named type over int.
    let t = lk("T");
    assert!(matches!(check.objects.get(t), ObjectData::TypeName(_)));

    // c is a constant; x and y are typed variables; f is a func.
    assert!(matches!(check.objects.get(lk("c")), ObjectData::Const(_)));
    let x = lk("x");
    assert_eq!(
        x.typ(&check.objects).unwrap().kind(&check.types),
        TypeKind::Basic
    );
    let f = lk("f");
    assert_eq!(
        f.typ(&check.objects).unwrap().kind(&check.types),
        TypeKind::Signature
    );

    // The package is marked complete with its name set from the clause.
    assert_eq!(check.packages.get(check.pkg).name(), "p");
    assert!(check.packages.get(check.pkg).complete());
}

#[test]
fn forward_references_resolve() {
    // y refers to x (declared later); types collected before checking.
    let check = check_src("package p\nvar y = x\nvar x = 3\n");
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn method_attached_during_check() {
    let check = check_src("package p\ntype T int\nfunc (t T) M() int { return 0 }\n");
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
    let pkg_scope = check.packages.get(check.pkg).scope();
    let t = scope_lookup(&check.scopes, pkg_scope, "T").unwrap();
    let tt = t.typ(&check.objects).unwrap();
    assert_eq!(
        guff_types::named::named_num_methods(&check.types, tt),
        1
    );
}

#[test]
fn type_error_is_reported() {
    // int8 cannot hold 1000.
    let check = check_src("package p\nconst c int8 = 1000\n");
    assert!(!check.errors.is_empty(), "expected an overflow error");
}

#[test]
fn function_body_is_checked() {
    // The body is checked via func_decl → later → func_body (chunk 30e). A
    // clean body (params/locals/return) yields no errors.
    let check = check_src(
        "package p\n\
         func f(a int, b int) int {\n\
         c := a + b\n\
         if c > 0 { c = c - 1 }\n\
         return c\n\
         }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn function_body_type_error_is_reported() {
    // Returning a string from an int-returning function is a type error,
    // surfaced only because the body is now checked.
    let check = check_src("package p\nfunc f() int { return \"x\" }\n");
    assert!(!check.errors.is_empty(), "expected a return type error");
}

#[test]
fn function_literal_is_checked() {
    // A func literal assigned to a variable: its signature is built and its
    // body checked (chunk 31a). The body refers to the literal's parameter.
    let check = check_src("package p\nvar g = func(a int) int { return a + 1 }\n");
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn function_literal_body_type_error_is_reported() {
    let check = check_src("package p\nvar g = func() int { return \"x\" }\n");
    assert!(
        !check.errors.is_empty(),
        "expected a return type error in func literal"
    );
}

#[test]
fn function_body_uses_package_level_names() {
    // The body refers to a package-level var declared after the function.
    let check = check_src("package p\nfunc f() int { return g }\nvar g int = 3\n");
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn generic_function_body_references_type_param() {
    // func Id[T any](x T) T { var y T = x; return y } — the body refers to the
    // type parameter T, which must be in scope during body checking (chunk 35c).
    let check = check_src("package p\nfunc Id[T any](x T) T { var y T = x; return y }\n");
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn generic_call_inference_end_to_end() {
    // Calling a generic function infers its type argument; the result type
    // flows into a typed var declaration (chunk 35d).
    let check = check_src(
        "package p\nfunc Id[T any](x T) T { return x }\nvar a int = 5\nvar r int = Id(a)\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn generic_call_inference_result_type_mismatch_is_reported() {
    // Id(a) infers T=int, so its result int cannot initialize a string var.
    let check = check_src(
        "package p\nfunc Id[T any](x T) T { return x }\nvar a int = 5\nvar r string = Id(a)\n",
    );
    assert!(
        !check.errors.is_empty(),
        "assigning inferred int result to string must error"
    );
}

#[test]
fn generic_method_declaration_end_to_end() {
    // A generic type with a method whose receiver declares the type parameter,
    // and whose body references it (chunk 35e).
    let check = check_src(
        "package p\ntype Box[T any] struct { v T }\nfunc (b Box[T]) Get() T { return b.v }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

// ---------------------------------------------------------------------------
// chunk 36 — declared and not used (usage)

fn has_unused(check: &Checker) -> bool {
    check
        .errors
        .iter()
        .any(|e| e.code == guff_types_errors::Code::UnusedVar)
}

#[test]
fn unused_local_var_is_reported() {
    let check = check_src("package p\nfunc f() { var x int }\n");
    assert!(
        has_unused(&check),
        "expected 'declared and not used', got: {:?}",
        check.errors
    );
}

#[test]
fn used_local_var_is_ok() {
    let check = check_src("package p\nfunc f() int { var x int = 1; return x }\n");
    assert!(
        !has_unused(&check),
        "used var must not be flagged: {:?}",
        check.errors
    );
}

#[test]
fn unused_short_var_decl_is_reported() {
    let check = check_src("package p\nfunc f() { x := 1 }\n");
    assert!(
        has_unused(&check),
        "expected unused for `x := 1`, got: {:?}",
        check.errors
    );
}

#[test]
fn unused_params_and_results_are_not_reported() {
    // Parameters (and named results) are exempt from the usage check.
    let check = check_src("package p\nfunc f(a int, b int) (r int) { return }\n");
    assert!(
        !has_unused(&check),
        "params/results must not be flagged: {:?}",
        check.errors
    );
}

#[test]
fn unused_var_in_nested_block_is_reported() {
    let check = check_src("package p\nfunc f() { { var y int; _ = 0 } }\n");
    assert!(
        has_unused(&check),
        "expected unused in nested block, got: {:?}",
        check.errors
    );
}

#[test]
fn blank_assignment_uses_the_var() {
    // `_ = x` counts as a use of x.
    let check = check_src("package p\nfunc f() { var x int; _ = x }\n");
    assert!(
        !has_unused(&check),
        "`_ = x` must count as a use: {:?}",
        check.errors
    );
}

// ---------------------------------------------------------------------------
// chunk 37 — missing return (isTerminating)

fn has_missing_return(check: &Checker) -> bool {
    check
        .errors
        .iter()
        .any(|e| e.code == guff_types_errors::Code::MissingReturn)
}

#[test]
fn missing_return_in_function_with_results() {
    let check = check_src("package p\nfunc f() int { }\n");
    assert!(
        has_missing_return(&check),
        "expected MissingReturn, got: {:?}",
        check.errors
    );
}

/// go1.27.1 go/types (and the compiler) put it on the closing brace:
/// `func f() int {⏎}` → `2:1: missing return` (issue #332 measured `4:1`).
#[test]
fn missing_return_is_at_the_closing_brace() {
    let src = "package p\nfunc f() int {\n}\nfunc g() int { if true { return 1 } }\n";
    let fset = FileSet::new();
    let file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    let got: Vec<String> = check
        .errors
        .iter()
        .filter(|e| e.code == guff_types_errors::Code::MissingReturn)
        .map(|e| {
            let p = fset.position(guff::position::Pos(e.pos as i64));
            format!("{}:{}: {}", p.line, p.column, e.msg)
        })
        .collect();
    assert_eq!(got, ["3:1: missing return", "4:37: missing return"]);
}

#[test]
fn trailing_return_is_terminating() {
    let check = check_src("package p\nfunc f() int { return 1 }\n");
    assert!(
        !has_missing_return(&check),
        "return must terminate: {:?}",
        check.errors
    );
}

#[test]
fn no_results_needs_no_return() {
    let check = check_src("package p\nfunc f() { var _ = 1 }\n");
    assert!(
        !has_missing_return(&check),
        "no-result func needs no return: {:?}",
        check.errors
    );
}

#[test]
fn if_else_both_terminating_is_ok() {
    let check =
        check_src("package p\nfunc f(b bool) int { if b { return 1 } else { return 2 } }\n");
    assert!(
        !has_missing_return(&check),
        "if/else both return: {:?}",
        check.errors
    );
}

#[test]
fn if_without_else_is_not_terminating() {
    let check = check_src("package p\nfunc f(b bool) int { if b { return 1 } }\n");
    assert!(
        has_missing_return(&check),
        "if without else is not terminating: {:?}",
        check.errors
    );
}

#[test]
fn panic_call_is_terminating() {
    let check = check_src("package p\nfunc f() int { panic(\"unreachable\") }\n");
    assert!(
        !has_missing_return(&check),
        "panic terminates: {:?}",
        check.errors
    );
}

#[test]
fn infinite_for_is_terminating() {
    let check = check_src("package p\nfunc f() int { for {} }\n");
    assert!(
        !has_missing_return(&check),
        "`for {{}}` terminates: {:?}",
        check.errors
    );
}

#[test]
fn for_with_break_is_not_terminating() {
    let check = check_src("package p\nfunc f() int { for { break } }\n");
    assert!(
        has_missing_return(&check),
        "for-with-break is not terminating: {:?}",
        check.errors
    );
}

// ---------------------------------------------------------------------------
// chunk 38 — invalid recursive types (validType)

fn has_decl_cycle(check: &Checker) -> bool {
    check
        .errors
        .iter()
        .any(|e| e.code == guff_types_errors::Code::InvalidDeclCycle)
}

#[test]
fn direct_recursive_struct_is_invalid() {
    // type T struct { x T } has no finite layout.
    let check = check_src("package p\ntype T struct { x T }\n");
    assert!(
        has_decl_cycle(&check),
        "expected InvalidDeclCycle, got: {:?}",
        check.errors
    );
}

#[test]
fn recursion_through_pointer_is_ok() {
    // A pointer breaks the cycle: type T struct { next *T } is valid.
    let check = check_src("package p\ntype T struct { next *T }\n");
    assert!(
        !has_decl_cycle(&check),
        "pointer recursion is valid: {:?}",
        check.errors
    );
}

#[test]
fn recursion_through_slice_is_ok() {
    // A slice also breaks the cycle: type T struct { kids []T }.
    let check = check_src("package p\ntype T struct { kids []T }\n");
    assert!(
        !has_decl_cycle(&check),
        "slice recursion is valid: {:?}",
        check.errors
    );
}

#[test]
fn mutual_recursive_types_are_invalid() {
    // type A struct { b B }; type B struct { a A } — no finite layout.
    let check = check_src("package p\ntype A struct { b B }\ntype B struct { a A }\n");
    assert!(
        has_decl_cycle(&check),
        "expected InvalidDeclCycle, got: {:?}",
        check.errors
    );
}

/// go1.27 `cycleError` names an instance with its type arguments
/// (`T[P]`, `U[int]`), and `typeDecl` queues `validType` before checking the
/// RHS, so a mutual cycle is reported on the type declared first. Expected
/// values are go1.27.1 `go/types` on the same source (first line of each
/// error; guff drops the `\tX refers to Y` continuation lines). The two
/// instance cycles (`T[P]`, `U[int]`, `B[P]`, `E[string]`) are reported by
/// go1.27.1 at the instantiation site (4:2, 8:4, 11:25, 17:18); guff's
/// instances share the origin's object, so they land on the declaration.
#[test]
fn recursive_type_cycle_names_instances_like_go127() {
    let src = "package p\n\
\n\
type T[P any] struct {\n\
\tT[P]\n\
}\n\
\n\
type U[P any] struct {\n\
\tf U[int]\n\
}\n\
\n\
type A[P any] struct{ b B[P] }\n\
type B[P any] struct{ a A[P] }\n\
\n\
type C struct{ d D[int] }\n\
type D[P any] struct{ c C }\n\
\n\
type E[P any] [2]E[string]\n\
\n\
type S struct{ s S }\n\
type X struct{ y Y }\n\
type Y struct{ x X }\n";
    let fset = FileSet::new();
    let file = parse_file(&fset, "a.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    let got: Vec<String> = check
        .errors
        .iter()
        .filter(|e| e.code == guff_types_errors::Code::InvalidDeclCycle)
        .map(|e| {
            let p = fset.position(guff::position::Pos(e.pos as i64));
            format!("{}:{}: {}", p.line, p.column, e.msg)
        })
        .collect();
    assert_eq!(
        got,
        [
            "3:6: invalid recursive type: T[P] refers to itself",
            "7:6: invalid recursive type: U[int] refers to itself",
            "12:6: invalid recursive type B[P]",
            "14:6: invalid recursive type C",
            "17:6: invalid recursive type: E[string] refers to itself",
            "19:6: invalid recursive type: S refers to itself",
            "20:6: invalid recursive type X",
        ],
        "all errors: {:?}",
        check.errors
    );
}

// ---------------------------------------------------------------------------
// chunk 39 — label checking (labels.go)

fn has_code(check: &Checker, code: guff_types_errors::Code) -> bool {
    check.errors.iter().any(|e| e.code == code)
}

#[test]
fn used_break_label_is_ok() {
    let check = check_src("package p\nfunc f() {\nL:\nfor { break L }\n}\n");
    assert!(
        check.errors.is_empty(),
        "labeled break should be valid: {:?}",
        check.errors
    );
}

#[test]
fn unused_label_is_reported() {
    let check = check_src("package p\nfunc f() {\nL:\nfor { break }\n}\n");
    assert!(
        has_code(&check, guff_types_errors::Code::UnusedLabel),
        "expected UnusedLabel, got: {:?}",
        check.errors
    );
}

#[test]
fn undeclared_goto_label_is_reported() {
    let check = check_src("package p\nfunc f() {\ngoto L\n}\n");
    assert!(
        has_code(&check, guff_types_errors::Code::UndeclaredLabel),
        "expected UndeclaredLabel, got: {:?}",
        check.errors
    );
}

#[test]
fn duplicate_label_is_reported() {
    let check = check_src("package p\nfunc f() {\nL:\nfor { break L }\nL:\nfor { break L }\n}\n");
    assert!(
        has_code(&check, guff_types_errors::Code::DuplicateLabel),
        "expected DuplicateLabel, got: {:?}",
        check.errors
    );
}

#[test]
fn misplaced_break_label_is_reported() {
    // L is on a (non-breakable) labeled block; `break L` from inside the loop
    // has no matching enclosing for/switch/select.
    let check = check_src("package p\nfunc f() {\nL:\n{ _ = 0 }\nfor { break L }\n}\n");
    assert!(
        has_code(&check, guff_types_errors::Code::MisplacedLabel),
        "expected MisplacedLabel, got: {:?}",
        check.errors
    );
}

// ---------------------------------------------------------------------------
// chunk 40 — n:1 multi-value assignment (a, b := f())

#[test]
fn short_var_decl_from_multi_value_call() {
    let check = check_src(
        "package p\n\
         func two() (int, string) { return 0, \"\" }\n\
         func f() { a, b := two(); _ = a; _ = b }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn assignment_from_multi_value_call() {
    let check = check_src(
        "package p\n\
         func two() (int, string) { return 0, \"\" }\n\
         func f() { var a int; var b string; a, b = two(); _ = a; _ = b }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn multi_value_count_mismatch_is_reported() {
    let check = check_src(
        "package p\n\
         func two() (int, string) { return 0, \"\" }\n\
         func f() { a, b, c := two(); _ = a; _ = b; _ = c }\n",
    );
    assert!(
        has_code(&check, guff_types_errors::Code::WrongAssignCount),
        "expected WrongAssignCount, got: {:?}",
        check.errors
    );
}

#[test]
fn multi_value_type_mismatch_is_reported() {
    // a, b := two() infers a:int, b:string; assigning b (string) where int is
    // expected must error.
    let check = check_src(
        "package p\n\
         func two() (int, string) { return 0, \"\" }\n\
         func f() { a, b := two(); var c int = b; _ = a; _ = c }\n",
    );
    assert!(
        !check.errors.is_empty(),
        "expected a type error for `var c int = b`"
    );
}

#[test]
fn channel_receive_value() {
    // `v := <-ch` types v as the channel element type.
    let check = check_src("package p\nfunc f() { ch := make(chan int); v := <-ch; _ = v }\n");
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn comma_ok_map_index() {
    // `v, ok := m[k]` — v is the value type, ok is bool.
    let check = check_src(
        "package p\nfunc f() { m := make(map[string]int); v, ok := m[\"x\"]; _ = v; _ = ok }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn comma_ok_type_assertion() {
    // `v, ok := i.(int)` — v is int, ok is bool.
    let check = check_src("package p\nfunc f(i interface{}) { v, ok := i.(int); _ = v; _ = ok }\n");
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn comma_ok_ok_is_bool() {
    // The second value of a comma-ok must be assignable to bool, not int.
    let check = check_src(
        "package p\nfunc f(i interface{}) { v, ok := i.(int); var b int = ok; _ = v; _ = b }\n",
    );
    assert!(
        !check.errors.is_empty(),
        "the comma-ok `ok` is bool, not int"
    );
}

#[test]
fn comma_ok_channel_receive() {
    // `v, ok := <-ch` — v is the element type, ok is bool.
    let check = check_src(
        "package p\n\
         func f() { ch := make(chan int); v, ok := <-ch; var i int = v; var b bool = ok; _ = i; _ = b }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn comma_ok_channel_receive_ok_is_bool() {
    // The second value of `v, ok := <-ch` is bool, not int.
    let check = check_src(
        "package p\nfunc f() { ch := make(chan int); v, ok := <-ch; var b int = ok; _ = v; _ = b }\n",
    );
    assert!(
        !check.errors.is_empty(),
        "the channel-receive `ok` is bool, not int"
    );
}

#[test]
fn switch_duplicate_int_case() {
    // Two case clauses with the same constant int value are a DuplicateCase.
    let check = check_src("package p\nfunc f(x int) { switch x { case 1: case 1: } }\n");
    assert!(
        check
            .errors
            .iter()
            .any(|e| format!("{:?}", e.code).contains("DuplicateCase")),
        "expected DuplicateCase, got: {:?}",
        check.errors
    );
}

#[test]
fn switch_byte_escape_and_code_point_are_distinct_cases() {
    // "\xff" is one byte and "\u00ff" is the two bytes of U+00FF, so this
    // switch has no duplicate. Decoding the byte escape into a code point made
    // both cases the same string and reported one — see the map-literal twin
    // in tests/literals.rs.
    let check = check_src(
        "package p\nfunc f(s string) { switch s { case \"\\xff\": case \"\\u00ff\": } }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn switch_duplicate_case_within_one_clause() {
    // `case 2, 2:` — the same value twice inside one clause list.
    let check = check_src("package p\nfunc f(x int) { switch x { case 2, 2: } }\n");
    assert!(
        check
            .errors
            .iter()
            .any(|e| format!("{:?}", e.code).contains("DuplicateCase")),
        "expected DuplicateCase, got: {:?}",
        check.errors
    );
}

#[test]
fn switch_duplicate_string_case() {
    let check = check_src("package p\nfunc f(s string) { switch s { case \"a\": case \"a\": } }\n");
    assert!(
        check
            .errors
            .iter()
            .any(|e| format!("{:?}", e.code).contains("DuplicateCase")),
        "expected DuplicateCase, got: {:?}",
        check.errors
    );
}

#[test]
fn switch_distinct_cases_ok() {
    // Distinct constant cases must not be flagged.
    let check = check_src("package p\nfunc f(x int) { switch x { case 1: case 2: case 3: } }\n");
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn switch_non_constant_cases_not_deduped() {
    // Non-constant case values (variables) are never duplicate-checked, even
    // when they are the same expression.
    let check = check_src("package p\nfunc f(x, y int) { switch x { case y: case y: } }\n");
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn go_and_defer_calls_check_cleanly() {
    // Now that the parser accepts `go f()`/`defer f()` (chunk 87), the checker
    // runs them through `suspended_call` → `call_expr` without error.
    let check = check_src("package p\nfunc f() {}\nfunc g() {\n\tgo f()\n\tdefer f()\n}\n");
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn defer_conversion_is_rejected() {
    // `defer T(x)` is a conversion, not a call (chunk 88, exprKind).
    let check = check_src("package p\nfunc g(x int) {\n\tdefer int(x)\n}\n");
    assert!(
        has_code(&check, guff_types_errors::Code::InvalidDefer),
        "expected InvalidDefer, got: {:?}",
        check.errors
    );
}

#[test]
fn go_conversion_is_rejected() {
    let check = check_src("package p\nfunc g(x int) {\n\tgo int(x)\n}\n");
    assert!(
        has_code(&check, guff_types_errors::Code::InvalidGo),
        "expected InvalidGo, got: {:?}",
        check.errors
    );
}

#[test]
fn defer_expression_builtin_discards_result() {
    // `defer len(s)` — an expression-valued builtin's result is discarded.
    let check = check_src("package p\nfunc g(s []int) {\n\tdefer len(s)\n}\n");
    assert!(
        has_code(&check, guff_types_errors::Code::UnusedResults),
        "expected UnusedResults, got: {:?}",
        check.errors
    );
}

#[test]
fn statement_builtin_defer_checks_cleanly() {
    // `panic`/`close` are statement builtins — valid as a `defer` target.
    let check = check_src("package p\nfunc g() {\n\tdefer panic(\"x\")\n}\n");
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn conversion_in_statement_position_is_unused() {
    // `int(x)` as a statement is a conversion, not a call — its value is unused.
    // (The old syntactic call-check missed this.)
    let check = check_src("package p\nfunc g(x int) {\n\tint(x)\n}\n");
    assert!(
        has_code(&check, guff_types_errors::Code::UnusedExpr),
        "expected UnusedExpr, got: {:?}",
        check.errors
    );
}

#[test]
fn expression_builtin_in_statement_position_is_unused() {
    // `len(s)` as a statement discards its value.
    let check = check_src("package p\nfunc g(s []int) {\n\tlen(s)\n}\n");
    assert!(
        has_code(&check, guff_types_errors::Code::UnusedExpr),
        "expected UnusedExpr, got: {:?}",
        check.errors
    );
}

#[test]
fn call_and_statement_builtin_in_statement_position_ok() {
    // An ordinary call and a statement-builtin call are valid statements.
    let check = check_src(
        "package p\nfunc f() {}\nfunc g(m map[int]int) {\n\tf()\n\tclear(m)\n\tprintln(1)\n}\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}


#[test]
fn flag_map_value_implements_interface_var_before_methods() {
    // Regression: consul `command/flags` declares
    // `var _ flag.Value = (*FlagMapValue)(nil)` *before* the Set/String methods.
    // Implements must force obj_decl on those methods (Go missingMethod).
    let check = check_src(
        "package p\n\
         type error interface { Error() string }\n\
         type Value interface {\n\
         \tString() string\n\
         \tSet(string) error\n\
         }\n\
         var _ Value = (*FlagMapValue)(nil)\n\
         type FlagMapValue map[string]string\n\
         func (h *FlagMapValue) String() string { return \"\" }\n\
         func (h *FlagMapValue) Set(value string) error { return nil }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn bidirectional_chan_comparable_to_recv_only() {
    // Spec: first operand assignable to second's type, or vice versa.
    // `chan T` is assignable to `<-chan T`, so `w != d` is valid (vault fairshare).
    let check = check_src(
        "package p\n\
         type T struct{}\n\
         func f(w <-chan T, d chan T) bool { return w != d }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

#[test]
fn embedded_struct_and_iface_implements_composed_interface() {
    // restic internal/fs: *readerFile embeds io.ReadCloser + fakeFile and must
    // satisfy File (which embeds io.Reader + io.Closer).
    let check = check_src(
        r#"
package p

type Reader interface { Read(p []byte) (int, error) }
type Closer interface { Close() error }
type ReadCloser interface {
	Reader
	Closer
}

type File interface {
	MakeReadable() error
	Reader
	Closer
	Stat() (string, error)
}

type fakeFile struct{ name string }

func (f fakeFile) MakeReadable() error { return nil }
func (f fakeFile) Read(_ []byte) (int, error) { return 0, nil }
func (f fakeFile) Close() error { return nil }
func (f fakeFile) Stat() (string, error) { return f.name, nil }

var _ File = fakeFile{}

type readerFile struct {
	ReadCloser
	fakeFile
}

func (r *readerFile) Read(p []byte) (int, error) { return r.ReadCloser.Read(p) }
func (r *readerFile) Close() error { return r.ReadCloser.Close() }

var _ File = &readerFile{}
"#,
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

// ----------------------------------------------------------------------------
// R26 — false "ill-typed" packages found on a large real-world corpus.

/// A method body may name the *receiver's* type parameters. `func_body` builds
/// a fresh scope, so they have to be re-declared into it (Go reuses the
/// signature's own scope, which `collectRecv` already declared them into).
#[test]
fn method_body_sees_receiver_type_params() {
    let check = check_src(
        "package p\n\
         type Loader[T any] struct{ def *T }\n\
         func (l *Loader[T]) New() *T { v := new(T); return v }\n\
         func (l *Loader[T]) Zero() T { var z T; return z }\n\
         type Box[K comparable, R any] struct{ m map[K]R }\n\
         func (b *Box[K, R]) Make() []R { return make([]R, 0) }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

/// An interface's type set must not be computed while an embedded named type
/// is still mid-declaration: the methods promoted through it would be lost and
/// the (cached) result would never be recomputed.
#[test]
fn embedded_interface_methods_are_promoted_across_declaration_cycles() {
    let check = check_src(
        "package p\n\
         type Descriptor interface { FullName() string; Parent() Descriptor }\n\
         type isMethod interface { ProtoType(MethodDescriptor) }\n\
         type MethodDescriptor interface { Descriptor; Streaming() bool; isMethod }\n\
         func use(md MethodDescriptor) string { return md.FullName() }\n\
         func widen(md MethodDescriptor) Descriptor { return md }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

/// A conversion whose target is written as a bare type literal is still a
/// conversion — it used to leave the operand invalid, which was swallowed
/// silently (no type recorded for the node, no diagnostics).
#[test]
fn conversions_to_type_literals_are_checked() {
    let check = check_src(
        "package p\n\
         type R interface{ Resolve() string }\n\
         func a(s string) []byte { return []byte(s) }\n\
         func b(m map[string]int) map[string]int { return map[string]int(m) }\n\
         func c(f func()) func() { return (func())(f) }\n\
         func d(x int) (R, bool) { r, ok := interface{}(x).(R); return r, ok }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );

    // ... and the conversion's type is now known, so a bad use is reported.
    //
    // `[]byte`, not `[]uint8`: `byte` is its own predeclared Basic with its own
    // name (go/types' `aliases` array), so a type written `[]byte` renders that
    // way. Go says "cannot use []byte(s) (value of type []byte) as int value in
    // variable declaration" here; this asserted `[]uint8` while the two
    // spellings shared one Basic.
    let bad = check_src("package p\nfunc a(s string) { var z int = []byte(s); _ = z }\n");
    assert!(
        bad.errors.iter().any(|e| e.msg.contains("[]byte")),
        "expected a type error mentioning []byte, got: {:?}",
        bad.errors
    );
}

/// Calling, indexing and slicing a value whose type is a type parameter uses
/// the common underlying type of its type set.
#[test]
fn type_param_operands_use_the_common_underlying_type() {
    let check = check_src(
        "package p\n\
         type Conn interface{ Do() }\n\
         func New[T any, F func(Conn) T](fn F, c Conn) T { return fn(c) }\n\
         func Head[S ~[]E, E any](s S) E { return s[0] }\n\
         func Tail[S ~[]E, E any](s S) S { return s[1:] }\n\
         func Get[M ~map[K]V, K comparable, V any](m M, k K) (V, bool) { v, ok := m[k]; return v, ok }\n\
         func Idx[S ~string](s S) byte { return s[0] }\n\
         func Cut[S ~string](s S) S { return s[1:] }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );

    // A type set whose members are not indexable in the same way is rejected.
    let bad = check_src(
        "package p\nfunc f[T ~[]int | ~map[string]int](t T) int { return t[0] }\n",
    );
    assert!(
        bad.errors.iter().any(|e| e.msg.contains("cannot index")),
        "expected 'cannot index', got: {:?}",
        bad.errors
    );
}

/// go1.26 `new(expr)`: `new` accepts a value as well as a type.
#[test]
fn new_accepts_a_value_argument() {
    let check = check_src(
        "package p\n\
         type S struct{ Name string }\n\
         func a(s S) *string { return new(s.Name) }\n\
         func b() *bool { return new(true) }\n\
         func c() *int { return new(int) }\n\
         func d() *int { x := 3; return new(x) }\n\
         func e() *[]int { return new([]int) }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );

    // `new` of a non-value is still an error, and the probe that classifies the
    // argument must not leave its "is not a type" diagnostic behind.
    let bad = check_src("package p\nfunc f() { _ = new(nil) }\n");
    assert!(
        !bad.errors.is_empty(),
        "new(nil) should be rejected"
    );
    assert!(
        !bad.errors.iter().any(|e| e.msg.contains("is not a type")),
        "the type probe leaked a diagnostic: {:?}",
        bad.errors
    );
}

/// An array length may be any constant expression, not just an integer
/// literal — `const n = 20; type t struct{ a [n]byte }`.
#[test]
fn array_length_accepts_constant_expressions() {
    let check = check_src(
        "package p\n\
         const m = 20\n\
         type k struct{ pcs [m]uintptr }\n\
         func f(x k) []uintptr { return x.pcs[:] }\n\
         func g() []uintptr { var a [2 * 10]uintptr; return a[:] }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );

    for (src, want) in [
        ("package p\nconst m = -1\nvar a [m]int\n", "invalid array length"),
        ("package p\nvar v = 3\nvar a [v]int\n", "invalid array length"),
        (
            "package p\nconst m = \"x\"\nvar a [m]int\n",
            "must be integer",
        ),
    ] {
        let bad = check_src(src);
        assert!(
            bad.errors.iter().any(|e| e.msg.contains(want)),
            "expected {want:?} for {src:?}, got: {:?}",
            bad.errors
        );
    }
}

/// A lone multi-valued argument is spread across the parameters:
/// `f(g())` where `g` returns exactly what `f` takes.
#[test]
fn single_multi_valued_argument_is_spread() {
    let check = check_src(
        "package p\n\
         func pair() (int, string) { return 0, \"\" }\n\
         func take(a int, b string) {}\n\
         func f() { take(pair()) }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );

    // The spread values are still assignment-checked against the parameters.
    let bad = check_src(
        "package p\n\
         func pair() (int, string) { return 0, \"\" }\n\
         func take(a int, b int) {}\n\
         func f() { take(pair()) }\n",
    );
    assert!(
        bad.errors
            .iter()
            .any(|e| e.msg
                == "cannot use pair() (value of type string) as int value in argument to take"),
        "expected a per-value assignment error, got: {:?}",
        bad.errors
    );
}

/// A generic type instantiated **inside another type's declaration**. Verifying
/// the constraint needs the type argument's methods, and a method's signature is
/// resolved by its own object declaration — which has not run yet at that point.
/// Go defers the check (`typexpr.go`'s `check.later(func() { … verify … })`);
/// guff ran it inline and read `*handler`'s `Serve` before it had a type, so the
/// error read "wrong type for method Serve; have <nothing>".
///
/// The same shape in a value position was always fine, because function bodies
/// are checked last. syncthing's `serviceMap[string, *indexHandler]` is the
/// struct-field spelling, and it made guff call the whole of `lib/model`
/// ill-typed.
#[test]
fn constraint_is_verified_after_methods_resolve() {
    let check = check_src(
        "package p\n\
         type service interface{ serve() error }\n\
         type box[S service] struct{ v S }\n\
         type handler struct{ n int }\n\
         func (h *handler) serve() error { return nil }\n\
         type registry struct{ h *box[*handler] }\n",
    );
    assert!(
        check.errors.is_empty(),
        "expected no errors, got {:?}",
        check.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// The constraint really is checked — deferring it must not turn it off.
#[test]
fn constraint_violation_is_still_reported_when_deferred() {
    let check = check_src(
        "package p\n\
         type service interface{ serve() error }\n\
         type box[S service] struct{ v S }\n\
         type handler struct{ n int }\n\
         type registry struct{ h *box[*handler] }\n",
    );
    assert!(
        check.errors.iter().any(|e| e.msg.contains("serve")),
        "expected a missing-method error, got {:?}",
        check.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// `append` asks go/types for `coreType(S)`, not `under(S)`: a type parameter's
/// underlying type is its constraint interface, and only its *type set* says
/// whether every member is a slice. syncthing's
/// `func without[E comparable, S ~[]E](s S, e E) S` is the shape that makes the
/// difference — `clear` and `delete` had the same gap.
#[test]
fn builtins_accept_a_type_parameter_constrained_to_a_slice() {
    let check = check_src(
        "package p\n\
         func without[E comparable, S ~[]E](s S, e E) S {\n\
         \tfor i, x := range s {\n\
         \t\tif x == e {\n\
         \t\t\treturn append(s[:i], s[i+1:]...)\n\
         \t\t}\n\
         \t}\n\
         \treturn s\n\
         }\n\
         func wipe[S ~[]int](s S) { clear(s) }\n\
         func drop[K comparable, M ~map[K]int](m M, k K) { delete(m, k) }\n\
         func shut[C ~chan int](c C) { close(c) }\n",
    );
    assert!(
        check.errors.is_empty(),
        "expected no errors, got {:?}",
        check.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// Converting an untyped constant to an interface does not ask whether the
/// constant is *representable* as one — nothing is. Go converts through the
/// operand's **default type** and accepts when the interface is the empty one
/// (`implicitTypeAndValue`'s `*Interface` arm). `any("key")` is that
/// conversion, and rejecting it took gitea's `cmd/cmdtest` and cli's
/// `pkg/cmd/pr/list` with it.
///
/// The predicate matters as much as the arm: `Interface.Empty()` is
/// `typeSet().IsAll()` — the set of *all* types — while `is_empty()` is the set
/// nothing satisfies. With the wrong one only the `interface{}` literal passed,
/// because its type set had not been computed yet.
#[test]
fn an_untyped_constant_converts_to_an_empty_interface() {
    let check = check_src(
        "package p\n\
         type myany = interface{}\n\
         type MyAny interface{}\n\
         func f() {\n\
         \t_ = interface{}(\"a\")\n\
         \t_ = myany(\"b\")\n\
         \t_ = MyAny(\"c\")\n\
         \t_ = any(\"d\")\n\
         \t_ = any(1)\n\
         \t_ = any(nil)\n\
         }\n",
    );
    assert!(
        check.errors.is_empty(),
        "expected no errors, got {:?}",
        check.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// A *non-empty* interface still refuses: an untyped constant has no methods,
/// so there is nothing for it to implement, and `go build` says so too.
#[test]
fn an_untyped_constant_does_not_convert_to_a_non_empty_interface() {
    let check = check_src(
        "package p\n\
         type Stringer interface{ String() string }\n\
         func f() { _ = Stringer(\"e\") }\n",
    );
    assert!(
        check.errors.iter().any(|e| e.msg.contains("cannot convert")),
        "expected a conversion error, got {:?}",
        check.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// Inference step 3 promotes an untyped argument to its default type, and
/// "untyped" is not "untyped *constant*": a comparison yields an untyped
/// **bool value**, which has a default type like any other untyped operand.
/// Requiring a constant dropped it from step 3 as well as step 1, so
/// `optional.Some(n > 0)` against `func Some[T any](v T) Option[T]` could not
/// infer `T` at all — and the package went ill-typed for it. Three of gitea's
/// were this line.
#[test]
fn inference_learns_from_an_untyped_value_that_is_not_a_constant() {
    let check = check_src(
        "package p\n\
         type Option[T any] struct{ v T }\n\
         func Some[T any](v T) Option[T] { return Option[T]{v} }\n\
         func f(n int64, s string) {\n\
         \t_ = Some(n > 0)\n\
         \t_ = Some(s == \"x\")\n\
         \t_ = Some(1)\n\
         \t_ = Some(\"x\")\n\
         \t_ = Some(n)\n\
         }\n",
    );
    assert!(
        check.errors.is_empty(),
        "expected no errors, got {:?}",
        check.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// Untyped **nil** is the one untyped operand with no default type, and it must
/// still contribute nothing — to step 1, so another argument can supply the
/// type parameter, and to step 3, so it cannot invent one.
#[test]
fn untyped_nil_still_contributes_nothing_to_inference() {
    let ok = check_src(
        "package p\n\
         type T struct{}\n\
         func kind[O any](o O, extra any) O { return o }\n\
         func f() { _ = kind(&T{}, nil) }\n",
    );
    assert!(
        ok.errors.is_empty(),
        "expected no errors, got {:?}",
        ok.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );

    // With nothing else to learn from, inference still fails.
    let bad = check_src(
        "package p\n\
         func only[T any](v T) T { return v }\n\
         func g() { _ = only(nil) }\n",
    );
    assert!(!bad.errors.is_empty(), "expected inference to fail on a lone nil");
}

/// `T[A, B](v)` is a conversion to an instantiated generic type, and it took
/// the generic-*function* path because nothing else handled a multi-index
/// callee. The single-argument form `T[A](v)` was fine — it goes through
/// `index_expr`, which instantiates — so the bug only ever showed on two or
/// more type arguments. `iter.Seq2[[]ptrace.Traces, error](fn)` is one line in
/// nine of jaeger's packages, and each one went ill-typed for it.
#[test]
fn a_conversion_to_a_generic_type_may_take_several_type_arguments() {
    let check = check_src(
        "package p\n\
         type F1[T any] func(T)\n\
         type F2[K, V any] func(K, V)\n\
         type F3[A, B, C any] func(A, B, C)\n\
         func f() {\n\
         \t_ = F1[int](func(int) {})\n\
         \t_ = F2[int, string](func(int, string) {})\n\
         \t_ = F3[int, string, bool](func(int, string, bool) {})\n\
         }\n",
    );
    assert!(
        check.errors.is_empty(),
        "expected no errors, got {:?}",
        check.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// And what the multi-index branch was written for still works: explicit
/// instantiation of a generic *function* in call position, including the
/// partial form the inference has to finish.
#[test]
fn explicit_instantiation_of_a_generic_function_still_works() {
    let check = check_src(
        "package p\n\
         func pair[K, V any](k K, v V) (K, V) { return k, v }\n\
         func f() {\n\
         \t_, _ = pair[int, string](1, \"a\")\n\
         \t_, _ = pair[int](1, \"a\")\n\
         }\n",
    );
    assert!(
        check.errors.is_empty(),
        "expected no errors, got {:?}",
        check.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );

    // A multi-index on an operand that is neither a generic function nor a
    // generic type is still an error — the branch's original job.
    let bad = check_src(
        "package p\n\
         func plain(i int) int { return i }\n\
         func g() { _ = plain[int, string](1) }\n",
    );
    assert!(
        bad.errors.iter().any(|e| e.msg.contains("cannot index")),
        "expected a 'cannot index', got {:?}",
        bad.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// A pointer indirection is addressable whatever the pointer expression was —
/// the spec lists it beside "a variable", and go/types sets `x.mode = variable`
/// unconditionally. guff required the *operand* to be addressable, so a deref
/// of a conversion or of a call result could not be assigned to. thanos,
/// argo-cd and cli have five ill-typed packages between them from this.
#[test]
fn a_pointer_indirection_is_always_addressable() {
    let check = check_src(
        "package p\n\
         import \"unsafe\"\n\
         type S struct{ V float64 }\n\
         func at(s *S) *float64 { return &s.V }\n\
         func f(ptr unsafe.Pointer, s *S, ss []*S) {\n\
         \t*(*S)(ptr) = S{V: 1}\n\
         \t*at(s) = 2\n\
         \t*ss[0] = S{V: 3}\n\
         \t(*s).V = 4\n\
         }\n",
    );
    assert!(
        check.errors.is_empty(),
        "expected no errors, got {:?}",
        check.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// Addressability is not blanket, though: what is *not* a pointer indirection
/// still cannot be assigned to.
#[test]
fn assigning_to_something_that_is_not_addressable_is_still_an_error() {
    let check = check_src(
        "package p\n\
         type S struct{ V int }\n\
         func mk() S { return S{} }\n\
         func f(m map[string]S) {\n\
         \tmk().V = 1\n\
         \tm[\"k\"].V = 2\n\
         }\n",
    );
    assert_eq!(
        check
            .errors
            .iter()
            .filter(|e| e.msg.contains("cannot assign to"))
            .count(),
        2,
        "got {:?}",
        check.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// `(*p)()` — a call through a variable of pointer-to-func type — is
/// syntactically indistinguishable from the pointer conversion `(*T)(x)`, so
/// `exprOrType` probes it as a type first. The probe *reports* on the way, and
/// its "p is not a type" survived even though the value path then handled the
/// call correctly: `go build` accepted the file and guff called the package
/// ill-typed, which is not a finding-set difference — only every analyzer
/// going quiet (`compat/health.py`). rclone's `lib/atexit` and `fs/rc/jobs`
/// are two packages of this shape.
#[test]
fn a_call_through_a_pointer_to_func_is_not_a_conversion() {
    let check = check_src(
        "package p\n\
         var fn *func()\n\
         var fns = map[*func()]bool{}\n\
         func run() {\n\
         \t(*fn)()\n\
         \tfor h := range fns {\n\
         \t\t(*h)()\n\
         \t}\n\
         }\n",
    );
    assert!(
        check.errors.is_empty(),
        "expected no errors, got {:?}",
        check.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// And the conversion it is confused with still works, still reports when its
/// target does not exist, and reports it **once**.
#[test]
fn a_pointer_conversion_is_still_a_conversion() {
    let ok = check_src(
        "package p\n\
         type T int\n\
         func f(x *int) *T { return (*T)(x) }\n",
    );
    assert!(
        ok.errors.is_empty(),
        "expected no errors, got {:?}",
        ok.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );

    let bad = check_src("package p\nfunc f(x *int) { _ = (*Nope)(x) }\n");
    let msgs: Vec<&String> = bad.errors.iter().map(|e| &e.msg).collect();
    assert_eq!(
        msgs.iter().filter(|m| m.contains("Nope")).count(),
        1,
        "expected exactly one report, got {msgs:?}"
    );
}

/// `len` / `cap` ask the same question, and the answer is `underIs`, not
/// `coreType`: every term of the type set has to be lengthable, but they need
/// not agree on *what* they are. syncthing's `lib/sliceutil` is three `len(s)`
/// on an `S ~[]E`, and while they were rejected the package was ill-typed —
/// which is not a finding-set difference, only five linters going quiet
/// (`compat/health.py`).
#[test]
fn len_and_cap_accept_a_type_parameter_whose_terms_are_all_lengthable() {
    let check = check_src(
        "package p\n\
         func removeAndZero[E any, S ~[]E](s S, i int) S {\n\
         \tcopy(s[i:], s[i+1:])\n\
         \ts[len(s)-1] = *new(E)\n\
         \treturn s[:len(s)-1]\n\
         }\n\
         func room[S ~[]int](s S) int { return cap(s) }\n\
         func size[M ~map[string]int](m M) int { return len(m) }\n\
         func chars[T ~string](t T) int { return len(t) }\n\
         func queued[C ~chan int](c C) int { return len(c) + cap(c) }\n\
         func mixed[S ~[]int | ~[]string](s S) int { return len(s) }\n",
    );
    assert!(
        check.errors.is_empty(),
        "expected no errors, got {:?}",
        check.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// `underIs` is weaker than `commonUnder` but it is not "anything goes": a set
/// with one term that has no length still fails, and `cap` refuses a map even
/// though `len` accepts one.
#[test]
fn len_and_cap_still_reject_terms_that_have_no_length() {
    let check = check_src(
        "package p\n\
         func bad[S ~[]int | ~int](s S) int { return len(s) }\n\
         func capMap[M ~map[string]int](m M) int { return cap(m) }\n\
         func anySet[T any](t T) int { return len(t) }\n",
    );
    let msgs: Vec<&String> = check.errors.iter().map(|e| &e.msg).collect();
    assert_eq!(
        msgs.iter()
            .filter(|m| m.contains("for built-in len") || m.contains("for built-in cap"))
            .count(),
        3,
        "expected three rejections, got {msgs:?}"
    );
}

/// And a type parameter whose type set is *not* all slices still fails.
#[test]
fn append_rejects_a_type_parameter_that_is_not_all_slices() {
    let check = check_src(
        "package p\n\
         func bad[S ~[]int | ~map[int]int](s S) S { return append(s, 1) }\n",
    );
    assert!(
        check.errors.iter().any(|e| e.msg
            == "invalid append: argument must be a slice; have s (variable of type S constrained by ~[]int | ~map[int]int)"),
        "expected an append error, got {:?}",
        check.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// A generic instance reached through an embedded field has to have its
/// methods expanded too. `expand_instance_methods` stopped at the outer type,
/// so `noCtor` promoted `Get` out of `Client`'s *origin* — signature
/// `func(string) (T, error)`, `T` unsubstituted — and the interface comparison
/// called it a wrong signature. The shape is the k8s generated client
/// (`gentype.ClientWithListAndApply[...]` embedded in a wrapper struct):
/// traefik, argo-cd and prometheus, 5 ill-typed packages.
///
/// The two halves have to be checked as **separate packages**. The instance is
/// shared per (origin, type arguments), so the control half cures the subject
/// if they sit in one package — which is how the bug hid for so long, and made
/// the first single-package version of this fixture pass unfixed.
#[test]
fn embedded_generic_instance_promotes_substituted_methods() {
    const PRELUDE: &str = "package p\n\
         type Route struct{ N int }\n\
         type Client[T any] struct{ name string }\n\
         func (c *Client[T]) Get(name string) (T, error) { var z T; return z, nil }\n\
         func NewClient[T any](name string) *Client[T] { return &Client[T]{name: name} }\n\
         type OnlyGet interface{ Get(name string) (*Route, error) }\n\
         type wrap struct{ *Client[*Route] }\n\
         func a() OnlyGet { return &wrap{} }\n\
         func b(n *wrap) *Route { r, _ := n.Get(\"x\"); return r }\n";

    // Nothing else in the package ever names `Client[*Route]` in an expression.
    let alone = check_src(PRELUDE);
    assert!(
        alone.errors.is_empty(),
        "expected no errors, got {:?}",
        alone.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );

    // The control: an interface check on `*Client[*Route]` itself expands the
    // shared instance, so this half passed even before the fix.
    let with_ctor = check_src(&format!("{PRELUDE}var _ = NewClient[*Route](\"r\")\n"));
    assert!(
        with_ctor.errors.is_empty(),
        "expected no errors, got {:?}",
        with_ctor.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// The promotion is not one level deep, and the type arguments are not one.
/// `ClientWithList` is the three-parameter k8s shape, embedded two structs
/// down, with one method contributed at each level.
#[test]
fn embedded_generic_instance_promotes_through_nested_embedding() {
    let check = check_src(
        "package p\n\
         type Route struct{ N int }\n\
         type RouteList struct{ Items []Route }\n\
         type Opts struct{ Limit int }\n\
         type Client[T any, L any, O any] struct{ name string }\n\
         func (c *Client[T, L, O]) Get(name string) (T, error) { var z T; return z, nil }\n\
         func (c *Client[T, L, O]) List(o O) (L, error) { var z L; return z, nil }\n\
         type inner struct{ *Client[*Route, *RouteList, Opts] }\n\
         type outer struct{ inner }\n\
         type GetList interface {\n\
         \tGet(name string) (*Route, error)\n\
         \tList(o Opts) (*RouteList, error)\n\
         }\n\
         func f() GetList { return &outer{} }\n",
    );
    assert!(
        check.errors.is_empty(),
        "expected no errors, got {:?}",
        check.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// Expanding the embedded instance must not turn the check into "any promoted
/// method will do". Four shapes that upstream rejects, each for a different
/// reason: the wrong type argument (`*Other`, so the substituted result type
/// does not match), a pointer-receiver method promoted through a *value*
/// embedded field (not in `wrapVal`'s method set), a method the instance
/// simply does not have, and the promoted method's result type read directly.
/// This test passes both before and after the fix — that is its job.
#[test]
fn embedded_generic_instance_still_reports_a_method_set_that_does_not_match() {
    let check = check_src(
        "package p\n\
         type Route struct{ N int }\n\
         type Other struct{ M int }\n\
         type Client[T any] struct{ name string }\n\
         func (c *Client[T]) Get(name string) (T, error) { var z T; return z, nil }\n\
         type OnlyGet interface{ Get(name string) (*Route, error) }\n\
         type Watcher interface{ Watch() error }\n\
         type wrongArg struct{ *Client[*Other] }\n\
         func a() OnlyGet { return &wrongArg{} }\n\
         type wrapVal struct{ Client[*Route] }\n\
         func b() OnlyGet { return wrapVal{} }\n\
         type noWatch struct{ *Client[*Route] }\n\
         func c() Watcher { return &noWatch{} }\n\
         type ok struct{ *Client[*Route] }\n\
         func d(n *ok) *Other { r, _ := n.Get(\"x\"); return r }\n",
    );
    let msgs: Vec<&String> = check.errors.iter().map(|e| &e.msg).collect();
    for subject in [
        // Wrong type argument: the substituted result is `*Other`, not `*Route`.
        "*wrongArg",
        // Pointer receiver, value embedded field: `Get` is not in the method set.
        "wrapVal",
        // The instance has no `Watch` at all.
        "*noWatch",
        // The promotion yields `*Route` — not `T`, and not `*Other`. Without
        // this line the three above would also pass on an expansion that
        // substituted the *wrong* arguments, or none at all.
        "r (variable of type *Route) as *Other value",
    ] {
        assert_eq!(
            msgs.iter()
                .filter(|m| m.contains(subject) && m.contains("cannot use"))
                .count(),
            1,
            "expected exactly one rejection mentioning {subject}, got {msgs:?}"
        );
    }
    assert_eq!(msgs.len(), 4, "expected exactly four errors, got {msgs:?}");
}

/// A typed constant must be representable in its type after **every**
/// operation, not only where it is finally used.
///
/// The exact product of two float64 constants generally carries more precision
/// than float64 holds, and whether it does depends on the *coefficient*, not on
/// anything visible in the types — which is why this reads as a rounding bug
/// only once you pick a literal that is not exact in binary. `4.8` rounds to
/// 5404319552844595/2^50, so `4.8 * hour` is exactly 2374945115996159912109375
/// / 2^37 and `int64(…)` of that is a truncation error; rounded back to float64
/// it is exactly 17280000000000 and the conversion is fine. `2.0 * hour` is
/// unaffected either way. thanos' `pkg/promclient` went ill-typed on the first
/// form (`int64(4.8 * float64(time.Hour))`) while `2*time.Hour` on the line
/// above it was accepted.
#[test]
fn a_typed_float_constant_is_rounded_after_each_operation() {
    let check = check_src(
        "package p\n\
         const hour float64 = 3600000000000\n\
         var a = int64(4.8 * hour)\n\
         var b = int64(hour * 4.8)\n\
         var c = int64(2.0 * hour)\n\
         var d = int64(hour * 1.5)\n\
         var e = int64(hour)\n",
    );
    assert!(
        check.errors.is_empty(),
        "expected no errors, got {:?}",
        check.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// Rounding must not manufacture an integer. `4.7 * hour / 7` is genuinely
/// fractional in float64, and Go rejects the conversion — a "fix" that stopped
/// asking the question, or that rounded the *result* toward an integer, passes
/// the test above and fails here.
///
/// The untyped half is the other direction: with no type to round to, the
/// product stays exact, so the same coefficient that needed rounding above
/// needs none here.
#[test]
fn rounding_neither_manufactures_nor_destroys_representability() {
    let fractional = check_src(
        "package p\n\
         const hour float64 = 3600000000000\n\
         var w = int64(4.7 * hour / 7.0)\n",
    );
    assert_eq!(
        fractional.errors.len(),
        1,
        "expected one truncation error, got {:?}",
        fractional.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );

    let untyped = check_src(
        "package p\n\
         var u = int64(4.8 * 3600000000000.0)\n",
    );
    assert!(
        untyped.errors.is_empty(),
        "expected no errors, got {:?}",
        untyped.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// The other half of the same rule: rounding a typed constant can *fail*, and
/// the failure belongs to the operation that produced it, not to some later
/// use. `x * 2` is where Go reports, and `y` is never mentioned.
#[test]
fn a_typed_constant_that_overflows_its_type_is_rejected_at_the_operation() {
    let check = check_src(
        "package p\n\
         const x int8 = 100\n\
         const y = x * 2\n",
    );
    assert_eq!(
        check.errors.len(),
        1,
        "expected one overflow error, got {:?}",
        check.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
    assert!(
        check.errors[0].msg.contains("overflows int8"),
        "msg: {}",
        check.errors[0].msg
    );
}

/// Untyped integers have no type to round to, so the only bound is Go's 512-bit
/// constant precision. The message is upstream's verbatim, operator word and
/// all (`opName` → "shift").
#[test]
fn an_untyped_integer_constant_may_not_grow_past_the_constant_precision() {
    let over = check_src(
        "package p\n\
         const big = 1 << 1000\n",
    );
    assert_eq!(
        over.errors.len(),
        1,
        "expected one overflow error, got {:?}",
        over.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
    assert_eq!(over.errors[0].msg, "constant shift overflow");

    // 512 bits exactly is still fine; the cap is `>`, not `>=`.
    let at_limit = check_src(
        "package p\n\
         const ok = 1 << 511\n",
    );
    assert!(
        at_limit.errors.is_empty(),
        "expected no errors, got {:?}",
        at_limit.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// The guard the bitwise-complement masking in `unary` exists for: `^uint(0)`
/// is a *typed* constant, so it now also goes through the post-operation round.
/// Rounding it to something signed would put `-1` back, and `1 << (^uint(0) >>
/// 63)` — runtime's own idiom — would try to shift by `u64::MAX`.
#[test]
fn complementing_a_typed_unsigned_constant_survives_the_round() {
    let check = check_src(
        "package p\n\
         const u = ^uint(0)\n\
         const s = u >> 63\n\
         var v = 1 << s\n",
    );
    assert!(
        check.errors.is_empty(),
        "expected no errors, got {:?}",
        check.errors.iter().map(|e| &e.msg).collect::<Vec<_>>()
    );
}

/// `copy` over type parameters, one shape per line, against the verdict the Go
/// toolchain gives for the same source.
///
/// go/types has a **special case** that runs before any core-type question:
///
/// ```go
/// y := args[1]
/// var special bool
/// if ok, _ := x.assignableTo(check, NewSlice(universeByte), nil); ok {
///     special = true
///     for _, u := range typeset(y.typ) {
///         if s, _ := u.(*Slice); s != nil && Identical(s.elem, universeByte) {
///         } else if u != nil && isString(u) {
///         } else { special = false; break }
///     }
/// }
/// ```
///
/// A destination assignable to `[]byte` and a source whose whole type set is
/// `[]byte`-or-string is accepted outright. guff knew only the concrete
/// `copy([]byte, string)` form, so fiber's
/// `func ScrubControls[S ~string | ~[]byte](s S, idx int) []byte` made
/// `internal/logtemplate` ill-typed — and an ill-typed package is one guff
/// analyses not at all, which a compat set-diff can only show as a run of
/// golangci-only rows.
#[test]
fn copy_over_type_parameters_matches_the_toolchain() {
    const PRELUDE: &str = "package p\n\
         type Str interface{ ~string }\n\
         type Bytes interface{ ~[]byte }\n\
         type ByteStr interface{ ~string | ~[]byte }\n\
         type NotByteStr interface{ ~string | ~[]int }\n\
         type TwoSlices interface{ ~[]byte | ~[]int }\n";

    // (source, the message the Go toolchain gives, or None when it accepts)
    let cases: &[(&str, Option<&str>)] = &[
        // The type set is entirely string-or-[]byte: the special case takes it.
        (
            "func f[S ByteStr](s S) []byte { d := make([]byte, len(s)); copy(d, s); return d }",
            None,
        ),
        (
            "func f[S Str](s S) []byte { d := make([]byte, len(s)); copy(d, s); return d }",
            None,
        ),
        (
            "func f[S Bytes](s S) []byte { d := make([]byte, len(s)); copy(d, s); return d }",
            None,
        ),
        ("func f(s string) []byte { d := make([]byte, len(s)); copy(d, s); return d }", None),
        ("func f[S Bytes](d S, src []byte) { copy(d, src) }", None),
        ("func f[S ByteStr](d []byte, s S) { copy(d, s) }", None),
        // The destination is not assignable to []byte, so the special case is
        // off and the general one asks for a slice element the source's whole
        // type set shares. A string term has none.
        (
            "func f[S ByteStr](d []int, s S) { copy(d, s) }",
            Some("invalid copy: argument must be a slice; have s (variable of type S constrained by ByteStr)"),
        ),
        // Same, and `allString` is false as well, so the byte fallback does
        // not apply either.
        (
            "func f[S NotByteStr](s S) []byte { d := make([]byte, len(s)); copy(d, s); return d }",
            Some("invalid copy: argument must be a slice; have s (variable of type S constrained by NotByteStr)"),
        ),
        // Two slice terms with different elements: the special case rejects
        // `[]int`, and `sliceElem` then has two answers.
        (
            "func f[S TwoSlices](d []byte, s S) { copy(d, s) }",
            Some("invalid copy: mismatched slice element types byte and int in s (variable of type S constrained by TwoSlices)"),
        ),
        // The concrete `copy([]byte, string)` case, with the wrong element.
        (
            "func f(d []int, s string) { copy(d, s) }",
            Some("invalid copy: arguments d (variable of type []int) and s (variable of type string) have different element types int and byte"),
        ),
        ("func f(d int, s []int) { copy(d, s) }", Some("invalid copy: argument must be a slice; have d (variable of type int)")),
        // go1.27 (go.dev/issue/79687): the destination must be a slice even
        // when the special case would accept it — untyped nil is assignable
        // to []byte. Messages and acceptance measured with go1.27.1.
        ("func f() { copy(nil, []byte{}) }", Some("invalid copy: argument must be a slice; have untyped nil")),
        ("func f() { copy(nil, \"s\") }", Some("invalid copy: argument must be a slice; have untyped nil")),
        ("func f(raw []byte) { copy(nil, raw) }", Some("invalid copy: argument must be a slice; have untyped nil")),
        ("func f(d string) { copy(d, \"s\") }", Some("invalid copy: argument must be a slice; have d (variable of type string)")),
        ("func f() { copy([]byte(nil), \"s\") }", None),
        ("type BS []byte\nfunc f(d BS) { copy(d, \"s\") }", None),
        ("func f[D Bytes](d D, s string) int { return copy(d, s) }", None),
    ];

    for (body, want) in cases {
        let src = format!("{PRELUDE}{body}\n");
        let check = check_src(&src);
        let msgs: Vec<String> = check.errors.iter().map(|e| e.msg.clone()).collect();
        match want {
            None => assert!(msgs.is_empty(), "{body}\nunexpected: {msgs:?}"),
            Some(w) => assert_eq!(msgs, vec![w.to_string()], "{body}"),
        }
    }
}

/// A generic named type instantiated *inside its own reference cycle*.
///
/// ```go
/// type TaskFunc[T any, U any] func(t *Task, args T) (U, error)
/// type Task struct{ taskFunction TaskFunc[any, any] }
/// ```
///
/// Resolving `TaskFunc`'s right-hand side reaches `*Task`, whose field
/// instantiates `TaskFunc[any, any]` — and at that moment `TaskFunc` has no
/// right-hand side to substitute into, so `new_named_instance` left the
/// instance with no underlying at all. Everything downstream then fails: the
/// instance is not assignable from a matching func literal, and calling it is
/// "cannot call non-function". scaleway-cli's `internal/tasks` was ill-typed
/// for it, and an ill-typed package is one guff analyses not at all.
///
/// Breaking the cycle — pointing `TaskFunc` at some other struct — was enough
/// to make the same file check cleanly, which is what identified the cause.
#[test]
fn generic_instance_inside_a_type_cycle_resolves() {
    let cyclic = "package p\n\
         type TaskFunc[T any, U any] func(t *Task, args T) (nextArgs U, err error)\n\
         type Task struct { taskFunction TaskFunc[any, any] }\n\
         type Tasks struct { tasks []*Task }\n\
         func Add[A any, R any](ts *Tasks, fn TaskFunc[A, R]) {\n\
         \tts.tasks = append(ts.tasks, &Task{\n\
         \t\ttaskFunction: func(t *Task, i any) (any, error) { return fn(t, i.(A)) },\n\
         \t})\n\
         }\n\
         func run(t *Task, data any) { _, _ = t.taskFunction(t, data) }\n";
    let check = check_src(cyclic);
    assert!(check.errors.is_empty(), "{:?}", check.errors);

    // The same shape with the cycle broken has always worked; keep it beside
    // the other so a regression cannot be mistaken for "generics are broken".
    let acyclic = "package p\n\
         type Other struct { n int }\n\
         type TaskFunc[T any, U any] func(t *Other, args T) (nextArgs U, err error)\n\
         type Task struct { taskFunction TaskFunc[any, any] }\n\
         func run(t *Task, o *Other, data any) { _, _ = t.taskFunction(o, data) }\n";
    let check = check_src(acyclic);
    assert!(check.errors.is_empty(), "{:?}", check.errors);
}

/// Reverse type inference (go1.21): a generic function's type arguments can
/// come from the type it is assigned to, returned as, or passed to.
///
/// Every case below was measured against the Go toolchain one package per
/// shape (`go build ./...` over 15 single-file packages); the comment records
/// what the toolchain said, and the assertion records what guff says.
#[test]
fn reverse_type_inference_matches_the_toolchain() {
    const PRELUDE: &str = "package p\n\
         type Obj interface{ Name() string }\n\
         type Dep struct{ n string }\n\
         func (d *Dep) Name() string { return d.n }\n\
         func objMatches[T Obj](obj T) bool { return obj.Name() != \"\" }\n\
         func id[T any](v T) T { return v }\n\
         func Contains[T, I any](i I) bool { _, ok := any(i).(T); return ok }\n\
         func Satisfies[T any](got T, f func(T) bool) bool { return f(got) }\n\
         func take(f func(int) int) int { return f(1) }\n";

    let cases: &[(&str, &[&str])] = &[
        // --- accepted by the toolchain, and now by guff -----------------
        // 1. variable declaration with a declared function type.
        ("var F func(*Dep) bool = objMatches", &[]),
        // 2. assignment to an existing variable.
        ("func f() { var g func(int) int; g = id; _ = g }", &[]),
        // 3. return statement.
        ("func get() func(string) string { return id }", &[]),
        // 4. argument to a *non-generic* callee — the callee has no type
        //    parameters at all, so inference has to run for the argument alone.
        ("var X = take(id)", &[]),
        // 5. partially instantiated argument to a generic callee: `T` is
        //    written, `I` comes from the parameter `f func(T) bool`.
        ("var X = Satisfies(3, Contains[string])", &[]),
        // 6. partially instantiated in a variable declaration.
        ("var F func(int) bool = Contains[string]", &[]),
        // 7. the same generic function twice in one call, instantiated
        //    differently — each argument needs its own type-parameter identity.
        (
            "func two(a func(int) int, b func(string) string) {}\n\
             func f() { two(id, id) }",
            &[],
        ),
        // 8. two type parameters, one inferable from the parameter and one
        //    only from the result.
        (
            "func pair[T, U any](t T) (T, U) { var u U; return t, u }\n\
             var F func(int) (int, string) = pair",
            &[],
        ),
        // 9. variadic.
        (
            "func sum[T ~int](xs ...T) T { var s T; for _, x := range xs { s += x }; return s }\n\
             var F func(...int) int = sum",
            &[],
        ),
        // 10. a nested call whose argument is itself a generic call.
        (
            "func apply[T any](v T, f func(T) T) T { return f(v) }\n\
             var X = apply(apply(1, id), id)",
            &[],
        ),
        // 11. an instantiated generic type's method value — no inference, but
        //     it travels the same target-carrying path.
        (
            "type Box[T any] struct{ v T }\n\
             func (b Box[T]) Get() T { return b.v }\n\
             var F func() int = Box[int]{}.Get",
            &[],
        ),

        // --- rejected by the toolchain, and by guff ----------------------
        // 12. the inferred type argument violates the constraint. Toolchain:
        //     "string does not satisfy Num (string missing in ~int | ~float64)".
        (
            "type Num interface{ ~int | ~float64 }\n\
             func add[T Num](a, b T) T { return a + b }\n\
             var F func(string, string) string = add",
            &["string does not satisfy Num (string missing in ~int | ~float64)"],
        ),
        // 13. inference succeeds from the parameter and the result then
        //     disagrees. Toolchain: "inferred type func(v int) int for
        //     func(v T) T does not match type func(int) string of F".
        //     Both reject it; upstream's wording comes from `infer`'s own
        //     error builder (which reports the partially inferred list), guff's
        //     from the caller — the verdict is what this port is about.
        (
            "var F func(int) string = id",
            &["cannot infer the remaining type arguments (got 0, want 1)"],
        ),

        // 14. a composite-literal field. go1.26 had no target there and said
        //     "cannot use generic function id without instantiation"; go1.27
        //     (`assignment` calls `nonGeneric(newTarget(T, ...))` itself)
        //     infers it whatever the file's go version — measured with
        //     go1.27.3 at go 1.21, 1.26 and 1.27. golangci-lint 2.14.0 is
        //     built with go1.27.
        ("type S struct{ F func(int) int }\nvar X = S{F: id}", &[]),

        // --- no target at all --------------------------------------------
        // The toolchain falls through to `nonGeneric`'s "cannot use generic
        // function id without instantiation"; so does guff since `nonGeneric`
        // rejects generic values without a target.
        (
            "func f() { g := id; _ = g }",
            &["cannot use generic function id without instantiation"],
        ),
    ];

    for (body, want) in cases {
        let src = format!("{PRELUDE}{body}\n");
        let check = check_src(&src);
        let msgs: Vec<String> = check.errors.iter().map(|e| e.msg.clone()).collect();
        let want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
        assert_eq!(msgs, want, "{body}");
    }
}

/// An ordinary indexed argument is evaluated once.
///
/// Deciding whether `f(g[int])` is an explicit instantiation means evaluating
/// the index expression, and upstream's `genericExprList` then evaluates a
/// *non*-generic one a second time through `rawExpr`. Every error inside it
/// would be reported twice — `f(m[1])` on a `map[string]int` gave two
/// "cannot convert untyped int to type string" — so the probe is undone.
#[test]
fn an_indexed_argument_reports_its_errors_once() {
    let cases: &[(&str, &[&str])] = &[
        (
            "func f(x int) {}\nfunc g() { var s struct{}; f(s[0]) }",
            &["cannot index s (variable of type struct{})"],
        ),
        (
            "func f(x int) {}\nfunc g(m map[string]int) { f(m[1]) }",
            &["cannot use 1 (untyped int constant) as string value in map index"],
        ),
        (
            "func f(a, b int) {}\nfunc g(m map[string]int) { f(m[1], m[2]) }",
            &[
                "cannot use 1 (untyped int constant) as string value in map index",
                "cannot use 2 (untyped int constant) as string value in map index",
            ],
        ),
    ];
    for (body, want) in cases {
        let check = check_src(&format!("package p\n{body}\n"));
        let msgs: Vec<String> = check.errors.iter().map(|e| e.msg.clone()).collect();
        let want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
        assert_eq!(msgs, want, "{body}");
    }
}

/// Comparison with `nil` when one side is a **type parameter**.
///
/// `hasNil` is what decides it, and its interface arm reads:
///
/// ```go
/// case *Interface:
///     return !isTypeParam(t) || underIs(t, func(u Type) bool {
///         return u != nil && hasNil(u)
///     })
/// ```
///
/// guff had the first half and not the second, so a type parameter never had
/// nil and every comparison against it was rejected. tailscale's `util/mak`
/// opens with `func Set[K comparable, V any, T ~map[K]V](m *T, …) { if *m == nil`,
/// and that one line took the package out of the run — along with seven more.
///
/// Every case below was measured against the Go toolchain one package per
/// shape; `go vet` stops at the first error, so each shape is its own package.
#[test]
fn nil_comparison_against_a_type_parameter_matches_the_toolchain() {
    // (source, the message the toolchain gives, or None when it accepts)
    let cases: &[(&str, Option<&str>)] = &[
        // --- accepted: every term of the type set has nil ----------------
        (
            "func f[K comparable, V any, T ~map[K]V](m *T) bool { return *m == nil }",
            None,
        ),
        ("func f[E any, S ~[]E](s S) bool { return s != nil }", None),
        (
            "type Nilable interface{ ~[]int | ~map[string]int | ~*int | ~chan int | ~func() }\n\
             func f[T Nilable](v T) bool { return v == nil }",
            None,
        ),
        // A `switch` on the same value is the same question: `comparison`
        // handles a case clause with op forced to EQL, so it reaches `hasNil`
        // too. guff used to answer "cannot switch on s (S is not comparable)".
        (
            "func f[E any, S ~[]E](s S) int { switch s { case nil: return 0 }; return 1 }",
            None,
        ),
        // Assigning, returning and passing nil were already accepted; they are
        // here so a change to `has_nil` cannot quietly take them away.
        ("func f[E any, S ~[]E](p *S) { *p = nil }", None),
        ("func f[E any, S ~[]E]() S { return nil }", None),
        // A *pointer to* a type parameter is an ordinary pointer.
        ("func f[T any](p *T) bool { return p == nil }", None),

        // --- rejected: some term has no nil ------------------------------
        // One non-nilable term is enough. `matchTypes`' mayConvert says no
        // (T has no nil), so the comparison's assignability step fails.
        (
            "type Mixed interface{ ~[]int | ~int }\n\
             func f[T Mixed](v T) bool { return v == nil }",
            Some("invalid operation: v == nil (mismatched types T and untyped nil)"),
        ),
        // `any` and `comparable` have no terms at all, which is `underIs`
        // calling its callback once with a nil underlying: not nilable.
        (
            "func f[T any](v T) bool { return v == nil }",
            Some("invalid operation: v == nil (mismatched types T and untyped nil)"),
        ),
        (
            "func f[T comparable](v T) bool { return v == nil }",
            Some("invalid operation: v == nil (mismatched types T and untyped nil)"),
        ),
    ];

    for (body, want) in cases {
        let src = format!("package p\n{body}\n");
        let check = check_src(&src);
        let msgs: Vec<String> = check.errors.iter().map(|e| e.msg.clone()).collect();
        match want {
            None => assert!(msgs.is_empty(), "{body}\nunexpected: {msgs:?}"),
            Some(w) => assert_eq!(msgs, vec![w.to_string()], "{body}"),
        }
    }
}

/// A type parameter that appears **only inside another parameter's
/// constraint** is inferred by unifying the constraint's methods.
///
/// ```go
/// func SliceOfViews[T ViewCloner[T, V], V StructView[T]](x []T) SliceView[T, V]
/// ```
///
/// `V` is in no parameter type, so nothing the arguments say can reach it.
/// Upstream's `infer` step 2 runs `hasAllMethods(tx, constraint, true,
/// unify-exact)` once `T` is known, and matching `ViewCloner`'s `View() V`
/// against the method set of that `T` is what binds `V`. Four of tailscale's
/// packages — `types/prefs`, `types/views`, `control/controlclient` and
/// `cmd/viewer/tests` — were ill-typed without it.
#[test]
fn a_type_parameter_named_only_in_a_constraint_is_inferred_from_methods() {
    const PRELUDE: &str = "package p\n\
         type Viewer[V any] interface{ View() V }\n\
         func get[T Viewer[V], V any](t T) V { return t.View() }\n\
         type ItemView struct{}\n";

    let cases: &[(&str, Option<&str>)] = &[
        // The constraint names V in a method result.
        (
            "type Item struct{}\n\
             func (Item) View() ItemView { return ItemView{} }\n\
             func use(i Item) ItemView { return get(i) }",
            None,
        ),
        // Through a pointer receiver.
        (
            "type Item struct{}\n\
             func (*Item) View() ItemView { return ItemView{} }\n\
             func use(i *Item) ItemView { return get(i) }",
            None,
        ),
        // Through an embedded type.
        (
            "type base struct{}\n\
             func (base) View() ItemView { return ItemView{} }\n\
             type Item struct{ base }\n\
             func use(i Item) ItemView { return get(i) }",
            None,
        ),
        // The method exists with the wrong signature: step 2's method check
        // fails and inference stops there (go1.27.1 wording; the result `V`
        // is parameterized, so the call is invalid and nothing follows).
        (
            "type Item struct{}\n\
             func (Item) View(int) string { return \"\" }\n\
             func use(i Item) string { return get(i) }",
            Some(
                "in call to get, T (type Item) does not satisfy Viewer[V] \
                 (wrong type for method View)\n\t\thave View(int) string\n\t\twant View() V",
            ),
        ),
        // No such method.
        (
            "type Item struct{}\n\
             func use(i Item) int { return get(i) }",
            Some("in call to get, T (type Item) does not satisfy Viewer[V] (missing method View)"),
        ),
    ];

    for (body, want) in cases {
        let src = format!("{PRELUDE}{body}\n");
        let check = check_src(&src);
        let msgs: Vec<String> = check.errors.iter().map(|e| e.msg.clone()).collect();
        match want {
            None => assert!(msgs.is_empty(), "{body}\nunexpected: {msgs:?}"),
            Some(w) => assert_eq!(msgs, vec![w.to_string()], "{body}"),
        }
    }

    // The two constraints referring to each other, as tailscale writes them.
    let mutual = "package p\n\
         type StructView[T any] interface { Valid() bool; AsStruct() T }\n\
         type ViewCloner[T any, V StructView[T]] interface { View() V; Clone() T }\n\
         func sliceOfViews[T ViewCloner[T, V], V StructView[T]](x []T) (T, V) { var t T; var v V; return t, v }\n\
         type Item struct{}\n\
         type ItemView struct{ p *Item }\n\
         func (i *Item) View() ItemView { return ItemView{i} }\n\
         func (i *Item) Clone() *Item { return &Item{} }\n\
         func (v ItemView) Valid() bool { return v.p != nil }\n\
         func (v ItemView) AsStruct() *Item { return v.p }\n\
         func use(x []*Item) (*Item, ItemView) { return sliceOfViews(x) }\n";
    let check = check_src(mutual);
    assert!(check.errors.is_empty(), "{:?}", check.errors);
}

/// `make(T)` where `T` is a **type parameter**.
///
/// Go asks `commonUnder(T, cond)` — the underlying type every term of the
/// type set shares, with `cond` rejecting the terms `make` cannot build.
/// Reading `underlying()` straight off the operand instead sees a type
/// parameter's *constraint interface* and rejects it out of hand, so
/// `make(T)` inside `func Set[K comparable, V any, T ~map[K]V]` was "cannot
/// make T: type must be slice, map, or channel". tailscale's `util/mak` is
/// that function.
///
/// The messages are asserted, not just the verdicts: all three causes
/// upstream can give are reachable from a type parameter, and they are the
/// only way to tell which term the check rejected.
#[test]
fn make_over_a_type_parameter_matches_the_toolchain() {
    let cases: &[(&str, Option<&str>)] = &[
        // A map type parameter: one argument is enough.
        (
            "func f[K comparable, V any, T ~map[K]V](m *T) { *m = make(T) }",
            None,
        ),
        ("func f[E any, S ~[]E]() S { return make(S, 0) }", None),
        ("func f[E any, S ~[]E]() S { return make(S, 1, 2) }", None),
        ("func f[T ~chan int]() T { return make(T) }", None),
        // Two terms that share an underlying type.
        (
            "type A map[string]int\n\
             type B map[string]int\n\
             func f[T A | B]() T { return make(T) }",
            None,
        ),
        // A slice still needs its length, type parameter or not.
        (
            "func f[E any, S ~[]E]() S { return make(S) }",
            Some("invalid operation: make(S) expects 2 or 3 arguments; found 1"),
        ),
        // Capacity below length is still caught.
        (
            "func f[E any, S ~[]E]() S { return make(S, 5, 2) }",
            Some("invalid argument: length and capacity swapped"),
        ),
        // Terms with different underlying types have no common one.
        (
            "func f[T ~[]int | ~map[string]int]() T { return make(T) }",
            Some("invalid argument: cannot make T: []int and map[string]int have different underlying types"),
        ),
        // A term `make` cannot build is reported as such, even though these
        // two terms also differ — `cond` runs before the identical check.
        (
            "func f[T ~[]int | ~int]() T { return make(T) }",
            Some("invalid argument: cannot make T: type must be slice, map, or channel"),
        ),
        // No specific terms at all.
        (
            "func f[T any]() T { return make(T) }",
            Some("invalid argument: cannot make T: no specific type"),
        ),
    ];

    for (body, want) in cases {
        let src = format!("package p\n{body}\n");
        let check = check_src(&src);
        let msgs: Vec<String> = check.errors.iter().map(|e| e.msg.clone()).collect();
        match want {
            None => assert!(msgs.is_empty(), "{body}\nunexpected: {msgs:?}"),
            Some(w) => assert_eq!(msgs, vec![w.to_string()], "{body}"),
        }
    }
}

/// Verifying a type argument against its constraint has to look at the
/// **instance's** methods, not the origin's.
///
/// A generic instance carries no method list until something asks for one, and
/// `implements` is a free function that cannot ask. `Checker.assignable_to`
/// expands first; `verify_targs` did not, so the check read the origin's
/// methods — whose signatures still mention the origin's type parameters — and
/// reported `*Item[int]` as not satisfying `Cloner[*Item[int]]` with
/// "have func() *Item[T], want func() *Item[int]".
///
/// tailscale's `cmd/viewer/tests` and `types/prefs` are generated code full of
/// `func (src *T[P]) Clone() *T[P]`, and both packages were ill-typed for it.
#[test]
fn a_constraint_is_verified_against_the_instances_own_methods() {
    let cases: &[(&str, Option<&str>)] = &[
        // The method's result names the receiver's type parameter.
        (
            "type Cloner[T any] interface{ Clone() T }\n\
             type Item[T any] struct{ v T }\n\
             func (src *Item[T]) Clone() *Item[T] { return &Item[T]{src.v} }\n\
             type Holder[T Cloner[T]] struct{ x T }\n\
             var _ Holder[*Item[int]]",
            None,
        ),
        // Value receiver.
        (
            "type Cloner[T any] interface{ Clone() T }\n\
             type Item[T any] struct{ v T }\n\
             func (src Item[T]) Clone() Item[T] { return src }\n\
             type Holder[T Cloner[T]] struct{ x T }\n\
             var _ Holder[Item[int]]",
            None,
        ),
        // The method's *parameter* names it.
        (
            "type Setter[T any] interface{ Set(T) }\n\
             type Item[T any] struct{ v T }\n\
             func (dst *Item[T]) Set(v T) { dst.v = v }\n\
             type Holder[T Setter[int]] struct{ x T }\n\
             var _ Holder[*Item[int]]",
            None,
        ),
        // Two type parameters on the receiver.
        (
            "type Pairer[K, V any] interface{ Pair() (K, V) }\n\
             type Item[K, V any] struct{ k K; v V }\n\
             func (i *Item[K, V]) Pair() (K, V) { return i.k, i.v }\n\
             type Holder[T Pairer[string, int]] struct{ x T }\n\
             var _ Holder[*Item[string, int]]",
            None,
        ),
        // The method arrives through an embedded generic instance.
        (
            "type Cloner[T any] interface{ Clone() T }\n\
             type base[T any] struct{ v T }\n\
             func (b *base[T]) Clone() *base[T] { return &base[T]{b.v} }\n\
             type Item struct{ *base[int] }\n\
             type Holder[T Cloner[*base[int]]] struct{ x T }\n\
             var _ Holder[Item]",
            None,
        ),
        // Inferred at a call site rather than written out.
        (
            "type Cloner[T any] interface{ Clone() T }\n\
             type Item[T any] struct{ v T }\n\
             func (src *Item[T]) Clone() *Item[T] { return &Item[T]{src.v} }\n\
             func dup[T Cloner[T]](x T) T { return x.Clone() }\n\
             func use(i *Item[int]) *Item[int] { return dup(i) }",
            None,
        ),
        // Still rejected when the instantiated signature really is wrong:
        // `Clone() T` becomes `Clone() int`, and the bound wants `*Item[int]`.
        (
            "type Cloner[T any] interface{ Clone() T }\n\
             type Item[T any] struct{ v T }\n\
             func (src *Item[T]) Clone() T { return src.v }\n\
             type Holder[T Cloner[T]] struct{ x T }\n\
             var _ Holder[*Item[int]]",
            Some("wrong type for method Clone"),
        ),
    ];

    for (body, want) in cases {
        let src = format!("package p\n{body}\n");
        let check = check_src(&src);
        let msgs: Vec<String> = check.errors.iter().map(|e| e.msg.clone()).collect();
        match want {
            None => assert!(msgs.is_empty(), "{body}\nunexpected: {msgs:?}"),
            Some(w) => {
                assert_eq!(msgs.len(), 1, "{body}: {msgs:?}");
                assert!(msgs[0].contains(w), "{body}: {msgs:?}");
            }
        }
    }
}

/// `Checker.tag` is `strconv.Unquote`, not "strip the outer quotes".
///
/// A struct tag is part of the struct's identity, so the same tag written as a
/// raw string and as an interpreted one with escaped quotes has to produce the
/// same value — otherwise an unnamed struct cannot be assigned to a named type
/// that spelled its tags the other way. grafana/tempo's
/// `modules/frontend/mcp_tools_test.go:550` is exactly that assignment; guff
/// kept the backslashes, rejected it, and took the whole package ill-typed
/// (three findings lost).
#[test]
fn struct_tags_are_unquoted_like_strconv() {
    let check = check_src(
        "package p\n\
         type Meta struct{ N int }\n\
         type P struct {\n\
         \tName string `json:\"name\"`\n\
         \tArgs any    `json:\"args,omitempty\"`\n\
         \tMeta *Meta  `json:\"_meta,omitempty\"`\n\
         }\n\
         type R struct{ Params P }\n\
         func f(a any) R {\n\
         \treturn R{Params: struct {\n\
         \t\tName string \"json:\\\"name\\\"\"\n\
         \t\tArgs any    \"json:\\\"args,omitempty\\\"\"\n\
         \t\tMeta *Meta  \"json:\\\"_meta,omitempty\\\"\"\n\
         \t}{Args: a}}\n\
         }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

/// The other escapes `strconv.Unquote` processes, and the two ways of writing
/// an empty tag.
///
/// The raw tag below holds a real tab, two backslashes and a quote; the
/// interpreted one spells all three as escapes. `go build` accepts the
/// assignment, so the two tags are one string and the two structs are
/// identical. An absent tag and `""` are both `""` in go/types, which is what
/// the second field pins.
#[test]
fn struct_tag_escapes_and_empty_tags_agree() {
    let check = check_src(
        "package p\n\
         \n\
         type A struct {\n\
         \tX int `a\tb\\\\c\"d`\n\
         \tY int\n\
         }\n\
         \n\
         func f() A {\n\
         \treturn struct {\n\
         \t\tX int \"a\\tb\\\\\\\\c\\\"d\"\n\
         \t\tY int \"\"\n\
         \t}{}\n\
         }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );
}

/// `T[A](x)` in expression position is a conversion to an instantiated generic
/// type, and the operand it produces has to carry that type.
///
/// `index_expr` had a `DEFERRED (generics)` arm that set the operand invalid
/// and returned — with **no error**, so the package still counted as
/// well-typed while the converted value had no type at all. Everything
/// downstream then went quiet: the selector on it recorded no `Selections`
/// entry, the SSA builder read `p.Apply` as a bare identifier, `p` had no
/// referrers, and SA4006 called it a dead store (grafana/tempo
/// `modules/frontend/pipeline/pipeline.go:152`).
#[test]
fn single_argument_type_instantiation_in_call_position_is_a_conversion() {
    let check = check_src(
        "package p\n\
         type Vec[T any] []T\n\
         func (v Vec[T]) Len() int { return len(v) }\n\
         type Fn[T any] func(T) T\n\
         func (f Fn[T]) Apply(x T) T { return f(x) }\n\
         func viaSlice(xs []int) int {\n\
         \tp := Vec[int](xs)\n\
         \treturn p.Len()\n\
         }\n\
         func viaFunc(g func(int) int) int {\n\
         \tp := Fn[int](g)\n\
         \treturn p.Apply(1)\n\
         }\n",
    );
    assert!(
        check.errors.is_empty(),
        "unexpected errors: {:?}",
        check.errors
    );

    // The point of the regression: the conversions recorded a real type, and
    // the method selectors on their results recorded a selection. Without
    // either, the package above still type-checks "successfully".
    assert_eq!(
        check.info.selections.len(),
        2,
        "both `p.Len` and `p.Apply` must be recorded selections"
    );
}

/// A constraint need not be written as an interface: `[T []int]` means the
/// implicit `interface{ []int }`, and Go normalises it at declaration time.
/// guff builds that wrapper lazily, so every predicate that reaches for a type
/// parameter's type set has to ask for it — `Type::underlying` hands back the
/// type parameter itself when the constraint's underlying is not an interface.
///
/// Both shapes below come from weaviate: `vectorsEqual[T []C, C float32 |
/// []float32]` calls `len` on `T`, and `fakeBatchClientWithRL[T []float32]`
/// instantiates a `[T dto.Embedding]` type with its own `T`. Each one made
/// guff call the package ill-typed, which skips every analyzer in it.
#[test]
fn bare_type_constraint_is_an_interface() {
    for (src, what) in [
        (
            "package p\n\
             func f[T []int](v T) int { return len(v) }\n",
            "len on a bare slice constraint",
        ),
        (
            "package p\n\
             func f[T []C, C float32 | []float32](v T) int { return len(v) }\n",
            "len on a bare constraint over another parameter",
        ),
        (
            "package p\n\
             func f[T []int](v T) int { return cap(v) }\n",
            "cap on a bare slice constraint",
        ),
        (
            "package p\n\
             type E interface{ []float32 | [][]float32 }\n\
             type R[T E] struct{ v []T }\n\
             type fake[T []float32] struct{ n int }\n\
             func (c *fake[T]) Make() *R[T] { return &R[T]{} }\n",
            "a bare constraint satisfying a union interface",
        ),
    ] {
        let check = check_src(src);
        assert!(check.errors.is_empty(), "{what}: {:?}", check.errors);
    }
}

/// The other side of the same coin: normalising the constraint must not turn
/// a *real* violation into silence. `~[]float32`'s type set holds every type
/// whose underlying is `[]float32`, which is not a subset of the exact terms
/// `[]float32 | [][]float32` — Go rejects both spellings of it.
#[test]
fn tilde_constraint_still_fails_an_exact_union() {
    for (src, what) in [
        (
            "package p\n\
             type E interface{ []float32 | [][]float32 }\n\
             type R[T E] struct{ v []T }\n\
             type fake[T ~[]float32] struct{ n int }\n\
             func (c *fake[T]) Make() *R[T] { return &R[T]{} }\n",
            "tilde written bare",
        ),
        (
            "package p\n\
             type E interface{ []float32 | [][]float32 }\n\
             type R[T E] struct{ v []T }\n\
             type fake[T interface{ ~[]float32 }] struct{ n int }\n\
             func (c *fake[T]) Make() *R[T] { return &R[T]{} }\n",
            "tilde written as an interface",
        ),
    ] {
        let check = check_src(src);
        assert!(
            check
                .errors
                .iter()
                .any(|e| format!("{e:?}").contains("does not satisfy")),
            "{what}: expected a constraint violation, got {:?}",
            check.errors
        );
    }
}

/// Check `src` in an arena whose frozen base already holds a plain `func()` —
/// the state any imported package that mentions `func()` leaves behind (every
/// standard-library import does). Returns the checker and that `func()`.
fn check_src_over_imported_nullary_func(src: &str) -> (Checker, guff_types::arena::TypeId) {
    let mut check = Checker::new(Config::default());
    let plain = guff_types::new_signature_type(&mut check.types, None, &[], &[], None, None, false);
    check.types.freeze();
    check.check_files(vec![parse(src)]);
    (check, plain)
}

/// A generic function with no parameters and no results has the signature key
/// of plain `func()`. Signatures are hash-consed, and the type parameters used
/// to be attached *after* the signature was interned: `func[T any]()` came back
/// as the imported `func()` and was then made generic in place. Every nullary
/// generic function in the package shared that one signature, so
///
/// * `reg[S]()` — "cannot infer type arguments" once another nullary generic
///   had written its list over the shared one, or plain `func()` "cannot index";
/// * `reg2[S, int]()` — "got 2 type arguments but want 1" (the last writer won);
/// * `f := reg[S]; f()` — the instantiation is the generic original.
///
/// From opa v1.19.1 (`types.RegisterJSONFields[DataRequestV1]()` in `init`),
/// where it made `v1/server` and `v1/server/types` ill-typed. A package with no
/// imports never hit it: the first `func()` is then allocated fresh.
#[test]
fn nullary_generic_functions_do_not_share_the_imported_func_signature() {
    let src = "package p\n\
               type S struct{}\n\
               func reg[T any]()      {}\n\
               func reg2[T, U any]()  {}\n\
               func regR[T any]() int { return 0 }\n\
               func init() {\n\
               \treg[S]()\n\
               \treg2[S, int]()\n\
               \t_ = regR[S]()\n\
               \tf := reg[S]\n\
               \tf()\n\
               \treg[Later]()\n\
               \tvar cb func() = func() {}\n\
               \tcb()\n\
               }\n\
               type Later struct{ A int }\n";
    let (check, plain) = check_src_over_imported_nullary_func(src);
    assert!(check.errors.is_empty(), "{:?}", check.errors);
    assert!(
        guff_types::signature_type_params(&check.types, plain).is_none(),
        "the imported `func()` must stay non-generic"
    );

    // Each nullary generic keeps its own type-parameter list.
    let pkg_scope = check.packages.get(check.pkg).scope();
    let tparam_count = |name: &str| {
        let obj = scope_lookup(&check.scopes, pkg_scope, name).expect(name);
        let typ = obj.typ(&check.objects).expect(name);
        guff_types::signature_type_params(&check.types, typ).map_or(0, |l| l.len())
    };
    assert_eq!(tparam_count("reg"), 1);
    assert_eq!(tparam_count("reg2"), 2);
    assert_eq!(tparam_count("regR"), 1);
}

/// The other side: a call that really cannot infer its type argument still
/// says so, once per call, over the same imported `func()`.
#[test]
fn nullary_generic_call_without_type_arguments_still_fails_to_infer() {
    let src = "package p\n\
               func reg[T any]()     {}\n\
               func reg2[T, U any]() {}\n\
               func init() {\n\
               \treg()\n\
               \treg2[int]()\n\
               }\n";
    let (check, _) = check_src_over_imported_nullary_func(src);
    let infer = check
        .errors
        .iter()
        .filter(|e| format!("{e:?}").contains("cannot infer"))
        .count();
    assert_eq!(infer, 2, "{:?}", check.errors);
}

/// `interfacePtrError` (go1.27, go.dev/issue/79883): a pointer to an interface
/// or to a type parameter is named in the cause with its type, and a pointer
/// to a type parameter says so instead of "pointer to interface". Upstream
/// reaches the helper from three callers — the selector's
/// `MissingFieldOrMethod`, `missingMethod` (V is the pointer) and `implements`
/// (T is the pointer). The type-parameter base may be a bare-type constraint
/// (`P []byte`, issue79883), whose interface guff builds lazily.
/// Messages measured with go1.27.1 `go vet` (go/types).
///
/// Not covered here: guff's conversion errors do not carry a cause yet
/// (`cannot convert x to type *I`), so issue79883's own conversion shape is
/// asserted through `implements` below instead. The assignment shape is in
/// `assignment_errors_render_the_operand_and_the_cause`.
#[test]
fn interface_ptr_error_names_the_type_and_type_parameters() {
    let cases: &[(&str, &str)] = &[
        // Selector.
        ("type I interface{ M() }\nfunc f(x *I) { x.M() }", "x.M undefined (type *I is pointer to interface, not interface)"),
        ("type I interface{ M() }\ntype PI *I\nfunc g(x PI) { x.M() }", "x.M undefined (type PI is pointer to interface, not interface)"),
        ("func f[P any](x *P) { _ = x.M }", "x.M undefined (type *P is pointer to type parameter, not type parameter)"),
        ("func f[P []byte](x *P) { _ = x.M }", "x.M undefined (type *P is pointer to type parameter, not type parameter)"),
        // Instantiation → missingMethod with V the pointer.
        ("type I interface{ M() }\nfunc g[Q I]() {}\nfunc f() { g[*I]() }", "*I does not satisfy I (type *I is pointer to interface, not interface)"),
        ("type I interface{ M() }\ntype PI *I\nfunc g[Q I]() {}\nfunc f() { g[PI]() }", "PI does not satisfy I (type PI is pointer to interface, not interface)"),
        ("type I interface{ M() }\nfunc g[Q I]() {}\nfunc f[P I]() { g[*P]() }", "*P does not satisfy I (type *P is pointer to type parameter, not type parameter)"),
        // Unchanged: a plain missing method.
        ("type I interface{ M() }\ntype T struct{}\nfunc g[Q I]() {}\nfunc f() { g[T]() }", "T does not satisfy I (missing method M)"),
        ("type T struct{}\nfunc f(x *T) { x.M() }", "x.M undefined (type *T has no field or method M)"),
    ];
    let mut bad = Vec::new();
    for (body, want) in cases {
        let src = format!("package p\n{body}\n");
        let check = check_src(&src);
        let msgs: Vec<String> = check.errors.iter().map(|e| e.msg.clone()).collect();
        if msgs != vec![want.to_string()] {
            bad.push(format!("{body}\n  got:  {msgs:?}\n  want: {want}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));

    // `implements` itself, for the causes assignment/conversion would show
    // (go1.27.1: `T does not implement *I (type *I is pointer to interface,
    // not interface)` and `string does not implement *P (type *P is pointer
    // to type parameter, not type parameter)`).
    let mut check = check_src(
        "package p\n\
         type I interface{ M() }\n\
         type T struct{}\n\
         func (T) M() {}\n\
         type PI *I\n\
         type N int\n\
         type Box[P []byte] struct{ p *P }\n",
    );
    assert!(check.errors.is_empty(), "{:?}", check.errors);
    let pkg_scope = check.packages.get(check.pkg).scope();
    let ty = |check: &Checker, n: &str| {
        scope_lookup(&check.scopes, pkg_scope, n)
            .expect(n)
            .typ(&check.objects)
            .expect(n)
    };
    let (i, t, pi, n) = (ty(&check, "I"), ty(&check, "T"), ty(&check, "PI"), ty(&check, "N"));
    assert_eq!(
        check.implements(t, pi, false).unwrap_err(),
        "T does not implement PI (type PI is pointer to interface, not interface)"
    );
    assert_eq!(
        check.implements(pi, i, false).unwrap_err(),
        "PI does not implement I (type PI is pointer to interface, not interface)"
    );
    // A non-pointer, non-interface target is unchanged.
    assert_eq!(check.implements(t, n, false).unwrap_err(), "T does not implement N (N is not an interface)");
    // `*P` with P's bare-type constraint `[]byte`: the field type of Box.
    let box_t = ty(&check, "Box");
    let ptr_p = match check.types.get(box_t.underlying(&check.types)) {
        guff_types::arena::TypeData::Struct(st) => st.field(0).typ(&check.objects).unwrap(),
        other => panic!("Box underlying: {other:?}"),
    };
    let string_t = check.typ[guff_types::BasicKind::String as usize];
    assert_eq!(
        check.implements(string_t, ptr_p, false).unwrap_err(),
        "string does not implement *P (type *P is pointer to type parameter, not type parameter)"
    );
}

/// `Checker.assignment`'s final error (go1.27 `assignments.go`): the operand is
/// rendered whole (`s (variable of type string)`), and `assignableTo`'s cause —
/// the `implements` reason, "need type assertion", or the type-parameter
/// `cannot assign … (in P)` chain — follows after `: `. The untyped branch
/// (`implicitTypeAndValue` failing) appends ` (overflows)` / ` (truncated)`
/// instead. One package per case so each shape is measured on its own.
/// Messages measured with go1.27.1 go/types (`types.Config.Check`).
#[test]
fn assignment_errors_render_the_operand_and_the_cause() {
    let decls = "type I interface{ M() }\n\
                 type J interface{ M(); N() }\n\
                 type T struct{}\n\
                 func (*T) M() {}\n\
                 type U struct{}\n\
                 func (U) M() int { return 0 }\n\
                 type W struct{}\n\
                 type S string\n\
                 func take(int) {}\n";
    let cases: &[(&str, &str)] = &[
        ("func f(s string) { var x int = s; _ = x }", "cannot use s (variable of type string) as int value in variable declaration"),
        ("func f() { var t T; var i I = t; _ = i }", "cannot use t (variable of struct type T) as I value in variable declaration: T does not implement I (method M has pointer receiver)"),
        ("func f() { var w W; var i I = w; _ = i }", "cannot use w (variable of struct type W) as I value in variable declaration: W does not implement I (missing method M)"),
        ("func f() { var u U; var i I = u; _ = i }", "cannot use u (variable of struct type U) as I value in variable declaration: U does not implement I (wrong type for method M)\n\t\thave M() int\n\t\twant M()"),
        ("func f(i I) { var j J = i; _ = j }", "cannot use i (variable of interface type I) as J value in variable declaration: I does not implement J (missing method N)"),
        ("func f(i I) { var t *T = i; _ = t }", "cannot use i (variable of interface type I) as *T value in variable declaration: need type assertion"),
        ("func f[P any](p P) { var x int = p; _ = x }", "cannot use p (variable of type P constrained by any) as int value in variable declaration"),
        ("func f[P ~int | ~string](p P) { var x int = p; _ = x }", "cannot use p (variable of type P constrained by ~int | ~string) as int value in variable declaration"),
        ("func f[P ~int](x []int) { var p P = x; _ = p }", "cannot use x (variable of type []int) as P value in variable declaration: cannot assign []int to int (in P)"),
        ("type A = []int\nfunc f[P ~int](a A) { var p P = a; _ = p }", "cannot use a (variable of slice type A) as P value in variable declaration: cannot assign A to int (in P)"),
        ("func f(s string) int { return s }", "cannot use s (variable of type string) as int value in return statement"),
        ("func f(s string) { _ = []int{s} }", "cannot use s (variable of type string) as int value in array or slice literal"),
        ("func f(s string) { take(s) }", "cannot use s (variable of type string) as int value in argument to take"),
        ("func f() { var x int8 = 1000; _ = x }", "cannot use 1000 (untyped int constant) as int8 value in variable declaration (overflows)"),
        ("func f() { var x int = 1.5; _ = x }", "cannot use 1.5 (untyped float constant) as int value in variable declaration (truncated)"),
        ("func f(s S) { var t string = s; _ = t }", "cannot use s (variable of string type S) as string value in variable declaration"),
        ("func f(x *I) { var i I = x; _ = i }", "cannot use x (variable of type *I) as I value in variable declaration: *I does not implement I (type *I is pointer to interface, not interface)"),
        ("func f() { var x int = \"s\"; _ = x }", "cannot use \"s\" (untyped string constant) as int value in variable declaration"),
        ("func f(m map[string]int, s string) { m[s] = s }", "cannot use s (variable of type string) as int value in assignment"),
    ];
    let mut bad = Vec::new();
    for (body, want) in cases {
        let src = format!("package p\n{decls}{body}\n");
        let check = check_src(&src);
        let msgs: Vec<String> = check.errors.iter().map(|e| e.msg.clone()).collect();
        if msgs != vec![want.to_string()] {
            bad.push(format!("{body}\n  got:  {msgs:?}\n  want: {want:?}"));
        }
    }
    assert!(bad.is_empty(), "{} of {} differ:\n{}", bad.len(), cases.len(), bad.join("\n"));
}
