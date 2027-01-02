//! Type-error positions and wording against the compiler's.
//!
//! `make` over ordinary types and type parameters, and the channel operations
//! on a type parameter whose terms are channels (`commonUnder`).
//!
//! `make(D, 0)` with `D` constrained by `chan int | <-chan int` is valid Go:
//! `commonUnder` keeps the more restricted direction. It used to be rejected
//! with "have different underlying types", which made the package ill-typed and
//! dropped every other finding in it.
//!
//! Expected lines are go1.27.5's `go build -gcflags=-e` output (module
//! `go 1.27`), as `col: message`; the declaration is on one line.

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const CASES: &[(&str, &[&str])] = &[
    (
        "func f[D chan int | <-chan int]() D { return make(D, 0) }",
        &[],
    ),
    (
        "func f[D <-chan int | chan int]() D { return make(D) }",
        &[],
    ),
    (
        "func f[D chan int | chan<- int]() D { return make(D, 1) }",
        &[],
    ),
    (
        "type A chan int; type B chan int; func f[D A | B]() D { return make(D) }",
        &[],
    ),
    (
        "type A <-chan int; type B <-chan int; func f[D A | B]() D { return make(D) }",
        &[],
    ),
    (
        "func f[D <-chan int | chan<- int]() D { return make(D) }",
        &["53: invalid argument: cannot make D: channels <-chan int and chan<- int have conflicting directions"],
    ),
    (
        "func f[D chan int | chan string]() D { return make(D) }",
        &["52: invalid argument: cannot make D: channels chan int and chan string have different element types"],
    ),
    (
        "func f[D chan int | []int]() D { return make(D, 1) }",
        &["46: invalid argument: cannot make D: chan int and []int have different underlying types"],
    ),
    (
        "func f[D []int | chan int]() D { return make(D, 1) }",
        &["46: invalid argument: cannot make D: []int and chan int have different underlying types"],
    ),
    (
        "func f[D chan int | int]() D { return make(D) }",
        &["44: invalid argument: cannot make D: type must be slice, map, or channel"],
    ),
    (
        "func f[D chan int | <-chan int | chan<- int]() D { return make(D) }",
        &["64: invalid argument: cannot make D: channels <-chan int and chan<- int have conflicting directions"],
    ),
    (
        "func f[D chan int | <-chan int | chan int]() D { return make(D) }",
        &["34: overlapping terms chan int and chan int"],
    ),
    (
        "func f[D chan int | <-chan int]() D { return make(D, 1, 2) }",
        &["46: invalid operation: make(D, 1, 2) expects 1 or 2 arguments; found 3"],
    ),
    (
        "type A []int; type B map[string]int; func f[D A | B]() D { return make(D, 1) }",
        &["72: invalid argument: cannot make D: A and B have different underlying types"],
    ),
    (
        "type A chan int; type B chan string; func f[D A | B]() D { return make(D) }",
        &["72: invalid argument: cannot make D: channels A and B have different element types"],
    ),
    (
        "type A <-chan int; type B chan<- int; func f[D A | B]() D { return make(D) }",
        &["73: invalid argument: cannot make D: channels A and B have conflicting directions"],
    ),
    (
        "func f[D ~[]int | ~map[string]int]() D { return make(D) }",
        &["54: invalid argument: cannot make D: []int and map[string]int have different underlying types"],
    ),
    (
        "func f[D any]() D { return make(D) }",
        &["33: invalid argument: cannot make D: no specific type"],
    ),
    (
        "func f() { _ = make([]int) }",
        &["16: invalid operation: make([]int) expects 2 or 3 arguments; found 1"],
    ),
    (
        "func f() { _ = make([]int, 1, 2, 3) }",
        &["16: invalid operation: make([]int, 1, 2, 3) expects 2 or 3 arguments; found 4"],
    ),
    (
        "func f() { _ = make(map[string]int, 1, 2) }",
        &["16: invalid operation: make(map[string]int, 1, 2) expects 1 or 2 arguments; found 3"],
    ),
    (
        "func f() { _ = make(chan int, 1, 2) }",
        &["16: invalid operation: make(chan int, 1, 2) expects 1 or 2 arguments; found 3"],
    ),
    (
        "func f() { _ = make([]int, 5, 2) }",
        &["28: invalid argument: length and capacity swapped"],
    ),
    (
        "func f() { _ = make(int) }",
        &["21: invalid argument: cannot make int: type must be slice, map, or channel"],
    ),
    (
        "func f() { _ = make() }",
        &["16: invalid operation: not enough arguments for make() (expected 1, found 0)"],
    ),
    (
        "func f() { _ = make(struct{}, 1) }",
        &["21: invalid argument: cannot make struct{}: type must be slice, map, or channel"],
    ),
    (
        "func f() { _ = make([]int, -1) }",
        &["28: invalid argument: index -1 (constant of type int) must not be negative"],
    ),
    (
        "func f() { _ = make([]int, 1.5) }",
        &["28: 1.5 (untyped float constant) truncated to int"],
    ),
    (
        r#"func f() { _ = make([]int, "a") }"#,
        &[r#"28: cannot convert "a" (untyped string constant) to type int"#],
    ),
    (
        "func f() { _ = make(5) }",
        &["21: 5 is not a type"],
    ),
    (
        "func f(n int) { _ = make([]int, n...) }",
        &["21: invalid operation: invalid use of ... with built-in make"],
    ),
    (
        "func f(n []int) { _ = make([]int, n...) }",
        &["23: invalid operation: invalid use of ... with built-in make"],
    ),
    (
        "func f() { make([]int, 1) }",
        &["12: make([]int, 1) (value of type []int) is not used"],
    ),
    (
        "func f[D []int | []string]() D { return make(D, 1) }",
        &["46: invalid argument: cannot make D: []int and []string have different underlying types"],
    ),
    (
        "func f[D interface{ []int; map[int]int }]() D { return make(D, 1) }",
        &["61: invalid argument: cannot make D: no specific type"],
    ),
    (
        "func f[D chan int | <-chan int](d D) { close(d) }",
        &["46: invalid operation: cannot close receive-only channel d (variable of type D constrained by chan int | <-chan int)"],
    ),
    (
        "func f[D chan int | chan<- int](d D) { close(d) }",
        &[],
    ),
    (
        "func f[D chan int | chan string](d D) { close(d) }",
        &[],
    ),
    (
        "func f[D chan int | <-chan int](d D) int { return <-d }",
        &[],
    ),
    (
        "func f[D chan int | chan<- int](d D) int { return <-d }",
        &["53: invalid operation: cannot receive from d (variable of type D constrained by chan int | chan<- int): send-only channel chan<- int"],
    ),
    (
        "func f[D chan int | chan<- int](d D) { d <- 1 }",
        &[],
    ),
    (
        "func f[D chan int | <-chan int](d D) { d <- 1 }",
        &["40: invalid operation: cannot send to d (variable of type D constrained by chan int | <-chan int): receive-only channel <-chan int"],
    ),
    (
        "func f[D chan int | chan string](d D) { <-d }",
        &["43: invalid operation: cannot receive from d (variable of type D constrained by chan int | chan string): channels chan int and chan string have different element types"],
    ),
    (
        "func f[D chan int | <-chan int](d D) int { return len(d) + cap(d) }",
        &[],
    ),
    (
        "func f[D chan int | <-chan int](d D) { for x := range d { _ = x } }",
        &[],
    ),
    (
        "func f[D chan int | chan<- int](d D) { for x := range d { _ = x } }",
        &["55: cannot range over d (variable of type D constrained by chan int | chan<- int): receive from send-only channel chan<- int"],
    ),
    (
        "func f[D chan int | <-chan int](d D) { select { case x := <-d: _ = x } }",
        &[],
    ),
    (
        "func f[D chan int | chan<- int](d D) { select { case d <- 1: } }",
        &[],
    ),
    (
        "func f() { _ = make([]int, 1<<70) }",
        &["28: 1 << 70 (untyped int constant 1180591620717411303424) overflows int"],
    ),
    (
        "func f() { _ = make([]int, 3, 1+1) }",
        &["28: invalid argument: length and capacity swapped"],
    ),
    // The argument count, `...` and send positions are types2's (the start of
    // the call or statement), not go/types'.
    (
        "func g(...int); func f(n int) { g(n...) }",
        &["35: cannot use n (variable of type int) as []int value in argument to g"],
    ),
    (
        "func g(int); func f(n []int) { g(n...) }",
        &["32: cannot use ... in call to non-variadic g"],
    ),
    (
        "func g(int, ...int); func f(n []int) { g(n...) }",
        &["42: not enough arguments in call to g"],
    ),
    (
        "func g() (int, []int); func h(int, ...int); func f() { h(g()...) }",
        &["56: cannot use ... with 2-valued g()"],
    ),
    (
        "func f(n int) { _ = int(n...) }",
        &["25: invalid use of ... in conversion to int"],
    ),
    (
        "func f(n []int) { _ = append(n, n...); _ = append(n, 1, n...); _ = append(n...) }",
        &["57: too many arguments in call to append", "75: not enough arguments in call to append"],
    ),
    (
        "func f(n int) { n <- 1 }",
        &["17: invalid operation: cannot send to non-channel int n (variable of type int)"],
    ),
    (
        "func f(c <-chan int) { (c) <- 1 }",
        &["24: invalid operation: cannot send to receive-only channel <-chan int (c) (variable of type <-chan int)"],
    ),
    (
        "type T struct{ c chan string }; func f(t T) { t.c <- 1 }",
        &["54: cannot use 1 (untyped int constant) as string value in send"],
    ),
    (
        "func f() { _ = len() }",
        &["16: invalid operation: not enough arguments for len() (expected 1, found 0)"],
    ),
    (
        "func f(s []int) { _ = len(s, s) }",
        &["23: invalid operation: too many arguments for len(s, s) (expected 1, found 2)"],
    ),
    (
        "func f(s []int) { println(s...) }",
        &["19: invalid operation: invalid use of ... with built-in println"],
    ),
    (
        "func f(s []int) { (len)(s, s) }",
        &["19: invalid operation: too many arguments for (len)(s, s) (expected 1, found 2)"],
    ),
    (
        "func f(s []int) { _ = len(s...) }",
        &["23: invalid operation: invalid use of ... with built-in len"],
    ),
    (
        "func g(int, int); func f(n int) { g() }",
        &["35: not enough arguments in call to g"],
    ),
    (
        "func g(int, int); func f(n int) { g(n) }",
        &["37: not enough arguments in call to g"],
    ),
    (
        "func g(int, int); func f(n int) { g(n + 1, ) }",
        &["37: not enough arguments in call to g"],
    ),
    (
        "func g(int, int); func f(n int) { g((n)) }",
        &["37: not enough arguments in call to g"],
    ),
    (
        "func g(int, int, int); func h() (int, int); func f() { g(h()) }",
        &["58: not enough arguments in call to g"],
    ),
    (
        "func g(int, int); type T struct{ a []int }; func f(t T) { g(t.a[0]) }",
        &["61: not enough arguments in call to g"],
    ),
    (
        "type T struct{ a []int }; func (T) g(int, int); func f(t T) { t.g(t.a[0]); t.g() }",
        &["67: not enough arguments in call to t.g", "76: not enough arguments in call to t.g"],
    ),
    (
        "func g(int, int); func f() { g(func() int { return 1 }()) }",
        &["32: not enough arguments in call to g"],
    ),
    (
        "func g(int, int); func f() { g(-1) }",
        &["32: not enough arguments in call to g"],
    ),
    (
        "func g[P any](P, int) {}; func f() { g(1); g[int]() }",
        &["40: not enough arguments in call to g", "44: not enough arguments in call to g[int]"],
    ),
    // `StartPos`: a slice expression on the left spine is at its `[`, a function
    // type at its `(`. `cannot index` is at the `[` for every operand.
    (
        "func g(a []int, b int); func f(s []int) { g(s[1:]) }",
        &["46: not enough arguments in call to g"],
    ),
    (
        "func g(a, b int); func f(s []int) { g(s[1:][0]) }",
        &["40: not enough arguments in call to g"],
    ),
    (
        r#"func g(a, b int); func f(s string) { g(s[1:] + "x") }"#,
        &["41: not enough arguments in call to g"],
    ),
    (
        "func g(a, b int); func f(s string) { g((s[1:])) }",
        &["40: not enough arguments in call to g"],
    ),
    (
        "func f(s []int) { s[1:][0] <- 1 }",
        &["20: invalid operation: cannot send to non-channel int s[1:][0] (variable of type int)"],
    ),
    (
        "func f(s []func(int)) { s[1:][0]() }",
        &["26: not enough arguments in call to s[1:][0]"],
    ),
    (
        "func f(s []func(int)) { s[1:][0](nil...) }",
        &["26: cannot use ... in call to non-variadic s[1:][0]"],
    ),
    (
        "func g(a int); func f(s []int) { g(1, s[1:]) }",
        &["40: too many arguments in call to g"],
    ),
    (
        "func g(a int); func f(s []int) { g(1, s[1:][2:][0]) }",
        &["44: too many arguments in call to g"],
    ),
    (
        "func g(a []int, b int); func f(s []int) { g(s[1:2:3]) }",
        &["46: not enough arguments in call to g"],
    ),
    (
        "func f() { _ = make(func(), 1) }",
        &["25: invalid argument: cannot make func(): type must be slice, map, or channel"],
    ),
    (
        "func f() { _ = make(func(int) int, 1) }",
        &["25: invalid argument: cannot make func(int) int: type must be slice, map, or channel"],
    ),
    (
        "func f() { _ = make(*int, 1) }",
        &["21: invalid argument: cannot make *int: type must be slice, map, or channel"],
    ),
    (
        "func f() { _ = make((int), 1) }",
        &["21: invalid argument: cannot make (int): type must be slice, map, or channel"],
    ),
    (
        "func g(a, b int); func f() { g(1); g(2) }",
        &["32: not enough arguments in call to g"],
    ),
    (
        "func g(a, b int); func h(a, b int); func f() { g(1); h(1); g(2) }",
        &["50: not enough arguments in call to g", "56: not enough arguments in call to h", "62: not enough arguments in call to g"],
    ),
    (
        "func f(s []int) { _ = len(s[1:], s) }",
        &["23: invalid operation: too many arguments for len(s[1:], s) (expected 1, found 2)"],
    ),
    (
        "func f(s []int, n int) { _ = make([]int, s[1:][1], 1, 2) }",
        &["30: invalid operation: make([]int, s[1:][1], 1, 2) expects 2 or 3 arguments; found 4"],
    ),
    (
        "func f(s []int) { var x int = s[1:]; _ = x }",
        &["32: cannot use s[1:] (value of type []int) as int value in variable declaration"],
    ),
    (
        "func f(s []int) { x := 0; x = s[1:]; _ = x }",
        &["32: cannot use s[1:] (value of type []int) as int value in assignment"],
    ),
    (
        "func f(s []int) int { return s[1:] }",
        &["31: cannot use s[1:] (value of type []int) as int value in return statement"],
    ),
    (
        "func f(s []int) (int, int) { return s[1:] }",
        &["38: not enough return values"],
    ),
    (
        "func f(s []int) int { return 1, s[1:] }",
        &["34: too many return values"],
    ),
    (
        "func g(int); func f(s []int) { g(s[1:]) }",
        &["35: cannot use s[1:] (value of type []int) as int value in argument to g"],
    ),
    (
        "func f(s []int) { _ = s[1:] + 1 }",
        &["24: invalid operation: s[1:] + 1 (mismatched types []int and untyped int)"],
    ),
    (
        "func f(s []int) { _ = s[1:] == s }",
        &["24: invalid operation: s[1:] == s (slice can only be compared to nil)"],
    ),
    (
        r#"func f(s []int) { _ = s[1:][0] + "a" }"#,
        &[r#"24: invalid operation: s[1:][0] + "a" (mismatched types int and untyped string)"#],
    ),
    (
        "func f(s []int) { _ = 1 + s[1:] }",
        &["23: invalid operation: 1 + s[1:] (mismatched types untyped int and []int)"],
    ),
    (
        "func f(s []int) { _ = -s[1:] }",
        &["25: invalid operation: operator - not defined on s[1:] (value of type []int)"],
    ),
    (
        "func f(s []int) { _ = s[1:].x }",
        &["29: s[1:].x undefined (type []int has no field or method x)"],
    ),
    (
        r#"func f(s []int) { _ = s[1:]["a"] }"#,
        &[r#"29: cannot convert "a" (untyped string constant) to type int"#],
    ),
    (
        "func f(s []int) { _ = s[1:][1.5] }",
        &["29: 1.5 (untyped float constant) truncated to int"],
    ),
    (
        "func f(s []int) { _ = s[1:][-1] }",
        &["29: invalid argument: index -1 (constant of type int) must not be negative"],
    ),
    (
        "func f(s []int) { _ = s[s[1:]] }",
        &["26: invalid argument: index s[1:] (value of type []int) must be integer"],
    ),
    (
        "func f(s []int) { _ = s[1:][0][0] }",
        &["31: cannot index s[1:][0] (variable of type int)"],
    ),
    (
        "func f(s []int) { _ = s[1:][0][1:] }",
        &["24: cannot slice s[1:][0] (variable of type int)"],
    ),
    (
        "func f(s []int) { _ = s[1:].(int) }",
        &["24: invalid operation: s[1:] (value of type []int) is not an interface"],
    ),
    (
        "func f(s []int) { _ = *s[1:] }",
        &["25: invalid operation: cannot indirect s[1:] (value of type []int)"],
    ),
    (
        "func f(s []int) { _ = &s[1:] }",
        &["25: invalid operation: cannot take address of s[1:] (value of type []int)"],
    ),
    (
        "func f(s []int) { s[1:]() }",
        &["20: invalid operation: cannot call s[1:] (value of type []int): []int is not a function"],
    ),
    (
        "func f(s []int) { s[1:] }",
        &["20: s[1:] (value of type []int) is not used"],
    ),
    (
        "func f(s []int) { s[1:][0] }",
        &["20: s[1:][0] (variable of type int) is not used"],
    ),
    (
        "func f(s []int) { s[1:] = nil }",
        &["20: cannot assign to s[1:] (neither addressable nor a map index expression)"],
    ),
    (
        "func f(s []int) { s[1:]++ }",
        &["20: invalid operation: s[1:]++ (non-numeric type []int)"],
    ),
    (
        "func f(s []int) { s[1:][0], s[1:] = 1, nil }",
        &["30: cannot assign to s[1:] (neither addressable nor a map index expression)"],
    ),
    (
        "func f(s []int) { if s[1:] {} }",
        &["23: non-boolean condition in if statement"],
    ),
    (
        "func f(s []int) { for s[1:] {} }",
        &["24: non-boolean condition in for statement"],
    ),
    (
        r#"func f(s []int) { switch s[1:][0] { case "a": } }"#,
        &[r#"42: cannot convert "a" (untyped string constant) to type int"#],
    ),
    (
        "func f(s []int) { switch 1 { case s[1:]: } }",
        &["36: invalid case s[1:] in switch on 1 (mismatched types []int and int)"],
    ),
    (
        "func f(s []int) { switch s[1:].(type) {} }",
        &["27: s[1:] (value of type []int) is not an interface"],
    ),
    (
        "func f(s []int) { for range s[1:][0].x {} }",
        &["38: s[1:][0].x undefined (type int has no field or method x)"],
    ),
    (
        "func f(s []func()) { for a := range s[1:][0] { _ = a } }",
        &["38: cannot range over s[1:][0] (variable of type func()): func must be func(yield func(...) bool): wrong argument count"],
    ),
    (
        "func f(s []int) { _ = <-s[1:] }",
        &["26: invalid operation: cannot receive from non-channel []int s[1:] (value of type []int)"],
    ),
    (
        "func f(s []int) { _ = int(s[1:]) }",
        &["28: cannot convert s[1:] (value of type []int) to type int"],
    ),
    (
        "func f(s []int) { _ = len(s[1:][0]) }",
        &["28: invalid argument: s[1:][0] (variable of type int) for built-in len"],
    ),
    (
        "func f(s []int) { _ = append(s[1:][0], 1) }",
        &["31: invalid append: argument must be a slice; have s[1:][0] (variable of type int)"],
    ),
    (
        "func f(s []int) { _ = append(s, s[1:]) }",
        &["34: cannot use s[1:] (value of type []int) as int value in argument to append"],
    ),
    (
        "func f(s []int) { copy(s[1:][0], s) }",
        &["25: invalid copy: argument must be a slice; have s[1:][0] (variable of type int)"],
    ),
    (
        "func f(s []int) { close(s[1:]) }",
        &["26: invalid operation: cannot close non-channel s[1:] (value of type []int)"],
    ),
    (
        "func f(s []int) { _ = []string{s[1:]} }",
        &["33: cannot use s[1:] (value of type []int) as string value in array or slice literal"],
    ),
    (
        "func f(s []int) { _ = map[int]int{s[1:]: 1, 2: s[1:]} }",
        &["36: cannot use s[1:] (value of type []int) as int value in map literal"],
    ),
    (
        "type T struct{ a int }; func f(s []int) { _ = T{s[1:]}; _ = T{a: s[1:]} }",
        &["50: cannot use s[1:] (value of type []int) as int value in struct literal"],
    ),
    (
        "func f(s []int) { _ = 1 << s[1:] }",
        &["29: invalid operation: shift count s[1:] (value of type []int) must be integer"],
    ),
    (
        "func f(s []int) { _ = s[1:] << 1 }",
        &["24: invalid operation: shifted operand s[1:] (value of type []int) must be integer"],
    ),
    (
        "func f(s []int) { _ = s[1:] && true }",
        &["24: invalid operation: s[1:] && true (mismatched types []int and untyped bool)"],
    ),
    (
        "func f(s []int) { var c chan int; c <- s[1:] }",
        &["41: cannot use s[1:] (value of type []int) as int value in send"],
    ),
    (
        "func f(s []int) { x := s[1:].y; _ = x }",
        &["30: s[1:].y undefined (type []int has no field or method y)"],
    ),
    (
        "func f(s []int) { a, b := s[1:]; _, _ = a, b }",
        &["28: assignment mismatch: 2 variables but 1 value"],
    ),
    (
        "func f(s []int) { a, b := s[1:][0](); _, _ = a, b }",
        &["28: invalid operation: cannot call s[1:][0] (variable of type int): int is not a function"],
    ),
    (
        "func f(s []int) { x := 1; x += s[1:] }",
        &["27: invalid operation: x += s[1:] (mismatched types int and []int)"],
    ),
    (
        r#"func f(s []int) { _ = s["a":] }"#,
        &[r#"25: cannot convert "a" (untyped string constant) to type int"#],
    ),
    (
        r#"func f(s []int) { _ = s[1:]["a":] }"#,
        &[r#"29: cannot convert "a" (untyped string constant) to type int"#],
    ),
    (
        "func f(s []int) { _ = s[2:1] }",
        &["27: invalid slice indices: 1 < 2"],
    ),
    (
        "func f(s []int) { _ = s[1:][2:1] }",
        &["31: invalid slice indices: 1 < 2"],
    ),
    (
        "const c = s[1:]; var s []int",
        &["12: s[1:] (value of type []int) is not constant"],
    ),
    (
        "func f(s []int) { _ = min(s[1:], 1) }",
        &["28: invalid argument: s[1:] (value of type []int) cannot be ordered"],
    ),
    (
        "func f() { _ = func() }",
        &["20: func() (type) is not an expression"],
    ),
    (
        "func f(s []int) { var e interface{ M() } = s[1:]; _ = e }",
        &["45: cannot use s[1:] (value of type []int) as interface{M()} value in variable declaration: []int does not implement interface{M()} (missing method M)"],
    ),
    (
        "func f(s []int) { _ = undef[1:]; _ = s[undef:] }",
        &["23: undefined: undef"],
    ),
    (
        "func f(n int) { _ = n[0] }",
        &["22: cannot index n (variable of type int)"],
    ),
    (
        "func f(n int) { n[0] = 1 }",
        &["18: cannot index n (variable of type int)"],
    ),
    (
        "func f(n int) { _ = n[0:1] }",
        &["21: cannot slice n (variable of type int)"],
    ),
    (
        "func f(n int) { _ = (n)[0] }",
        &["24: cannot index (n) (variable of type int)"],
    ),
    (
        "func f[P int | string](p P) { _ = p[0] }",
        &["36: cannot index p (variable of type P constrained by int | string)"],
    ),
    (
        "func f[P any](p P) { _ = p[0:] }",
        &["26: cannot slice p (variable of type P constrained by any): no specific type in P"],
    ),
    (
        "func f[P any](p P) { _ = p[0] }",
        &["27: cannot index p (variable of type P constrained by any)"],
    ),
    (
        "func f(n int) { _ = &1; _ = &f; _ = &(n+1) }",
        &["22: invalid operation: cannot take address of 1 (untyped int constant)", "30: invalid operation: cannot take address of f (value of type func(n int))", "39: invalid operation: cannot take address of n + 1 (value of type int)"],
    ),
    (
        "func g() int; func f() { _ = &g() }",
        &["31: invalid operation: cannot take address of g() (value of type int)"],
    ),
    (
        "func f(m map[int]int) { _ = &m[1] }",
        &["30: invalid operation: cannot take address of m[1] (map index expression of type int)"],
    ),
    (
        "func f() { _ = &nil }",
        &["17: invalid operation: cannot take address of nil"],
    ),
    (
        "func f() { _ = &len }",
        &["17: len (built-in) must be called"],
    ),
    (
        "type T struct{}; func (*T) M(); func g() T; func f() { g().M() }",
        &["60: cannot call pointer method M on T"],
    ),
    (
        "func f() { _ = [3]int{}[:] }",
        &["16: cannot slice unaddressable value [3]int{} (value of type [3]int)"],
    ),
    (
        "type T struct{ s []int }; func f(t *T) { _ = t.s[1:].x[0] }",
        &["54: t.s[1:].x undefined (type []int has no field or method x)"],
    ),
    (
        "func f(s []int) { s[1:].foo() }",
        &["25: s[1:].foo undefined (type []int has no field or method foo)"],
    ),
    (
        "func f(s []func() int) { s[1:][0]().x() }",
        &["37: s[1:][0]().x undefined (type int has no field or method x)"],
    ),
    (
        "func f(s []int) { var a [2]int = s[1:]; _ = a }",
        &["35: cannot use s[1:] (value of type []int) as [2]int value in variable declaration"],
    ),
    (
        "func f(s []int) { type T [2]int; _ = T(s[1:]); _ = string(s[1:]) }",
        &["60: cannot convert s[1:] (value of type []int) to type string"],
    ),
    (
        "func f(s []int) { x := s[1:][5:3]; _ = x }",
        &["32: invalid slice indices: 3 < 5"],
    ),
    (
        "func f(a [3]int) { _ = a[5]; _ = a[a[1:][0]:] ; _ = a[:7] }",
        &["26: invalid argument: index 5 out of bounds [0:3]", "56: invalid argument: index 7 out of bounds [0:4]"],
    ),
    (
        "func f(s []int) { var e error; _ = e == s[1:]; _ = s[1:] != 5 }",
        &["42: invalid operation: e == s[1:] (mismatched types error and []int)", "61: invalid operation: s[1:] != 5 (mismatched types []int and untyped int)"],
    ),
    (
        "func f(s []int) { _ = complex(s[1:][0], 1.5) }",
        &["41: 1.5 (untyped float constant) truncated to int"],
    ),
    (
        "func f(s []int) { _ = s[1:][0] / 0; _ = s[1:][0] % 0 }",
        &["34: invalid operation: division by zero"],
    ),
    (
        "func f(s []int) { _ = s[1:][0] << -1 }",
        &["35: invalid operation: negative shift count -1 (untyped int constant)"],
    ),
    (
        "func f(s []int, b byte) { b = s[1:][0]; b += s[1:][0] }",
        &["32: cannot use s[1:][0] (variable of type int) as byte value in assignment", "41: invalid operation: b += s[1:][0] (mismatched types byte and int)"],
    ),
    (
        "type I interface{ M() }; type T struct{}; func f(s []I) { _ = s[1:][0].(T) }",
        &["64: impossible type assertion: s[1:][0].(T)"],
    ),
    (
        "func f(s []int) { s[1:][0] := 1 }",
        &["20: non-name s[1:][0] on left side of :="],
    ),
    (
        "func f(s []int) { _ = []int(s[1:]...) }",
        &["30: invalid use of ... in conversion to []int"],
    ),
    (
        "func f(s []int) { _ = int(1, s[1:][0]) }",
        &["31: too many arguments in conversion to int"],
    ),
    (
        "func g[T any]() {}; func f() { g[int, func()]() }",
        &["43: got 2 type arguments but want 1"],
    ),
    (
        "func f(s []int) { _ = make(s[1:], 1) }",
        &["29: s[1:] is not a type"],
    ),
    (
        "type S struct{ a, b int }; func f(s []int) { _ = S{a: 1, s[1:][0]} }",
        &["59: mixture of field:value and value elements in struct literal"],
    ),
    (
        "type S struct{ a, b int }; func f(s []int) { _ = S{s[1:][0], a: 1} }",
        &["62: mixture of field:value and value elements in struct literal"],
    ),
    (
        "type S struct{ a, b int }; func f(s []int) { _ = S{1, 2, s[1:][0]} }",
        &["59: too many values in struct literal of type S"],
    ),
    (
        "func f(s []int) { _ = map[int]int{s[1:][0]} }",
        &["36: missing key in map literal"],
    ),
    (
        "func f(s []int, c chan int) { for _, s[1:][0] = range c {} }",
        &["39: range over c (variable of type chan int) permits only one iteration variable"],
    ),
    (
        "func f(s []int, c func(func() bool)) { for s[1:][0] = range c {} }",
        &["45: range over c (variable of type func(func() bool)) permits no iteration variables"],
    ),
    (
        "func f(s []int) { _ = [1]int{1, s[1:][0]} }",
        &["34: index 1 is out of bounds (>= 1)"],
    ),
    (
        "func f(s []int) { _ = []int{s[1:][0]: 1} }",
        &["30: index s[1:][0] must be integer constant"],
    ),
    (
        "func f(s []int) { var x [s[1:][0]]int; _ = x }",
        &["27: array length s[1:][0] (variable of type int) must be constant"],
    ),
    (
        r#"const s = "abc"; func f(x int) { switch x { case len(s[1:][1:]), 1, 1: } }"#,
        &["69: duplicate case 1 (constant of type int) in expression switch"],
    ),
    (
        "func f(x any) { switch x.(type) { case func(), func(): } }",
        &["52: duplicate case func() in type switch"],
    ),
    (
        "func f(x any) { switch x.(type) { case int, int: } }",
        &["45: duplicate case int in type switch"],
    ),
    (
        "func f(s []string) { for s[1:][0] = range 5 {} }",
        &["43: cannot use 5 (untyped int constant) as string value in range clause"],
    ),
    (
        "func f(x int) { _ = map[int]int{1: 2, 1: 3}; _ = []int{0: 1, 0: 2} }",
        &["39: duplicate key 1 in map literal", "62: duplicate index 0 in array or slice literal"],
    ),
    (
        r#"func f(x int) { _ = map[string]int{"abc"[1:]: 1, "abc"[1:]: 2} }"#,
        &[],
    ),
    (
        "func f(x any) { _ = map[any]int{func() {}: 1} }",
        &[],
    ),
    (
        "type E error; func f(e E) { _ = e.(int); _ = e.(interface{ Error() int }) }",
        &["33: impossible type assertion: e.(int)"],
    ),
];

/// The errors as the compiler prints them: `base.ErrorfAt` drops one equal to
/// the one before it on the same line.
fn errors(decl: &str) -> Vec<String> {
    let src = format!("package p\n{decl}\n");
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    let mut errs: Vec<(i64, &str)> = check
        .errors
        .iter()
        // The have/want lines of a multi-line error.
        .filter(|e| !e.msg.starts_with('\t'))
        .map(|e| (fset.position(Pos(e.pos as _)).column as i64, e.msg.as_str()))
        .collect();
    errs.dedup_by(|a, b| a.1 == b.1);
    errs.into_iter()
        .map(|(col, msg)| format!("{col}: {}", msg.lines().next().unwrap_or_default()))
        .collect()
}

#[test]
fn errors_match_the_compiler() {
    let mut bad = String::new();
    for (decl, want) in CASES {
        let got = errors(decl);
        if got != *want {
            bad += &format!("{decl}\n  got  {got:?}\n  want {want:?}\n");
        }
    }
    assert!(bad.is_empty(), "\n{bad}");
}

/// types2 hands the position of the earlier case over as it is in the syntax
/// tree: that of the operator, the `(` or the `.`, not the start.
#[test]
fn the_previous_case_is_at_its_node() {
    let src = "package p\nimport \"unsafe\"\nfunc f(n int, a any) {\nswitch n {\n\
               case 1 + 2:\ncase 3:\ncase int(5):\ncase 5:\ncase (4):\ncase 4:\n\
               case -6:\ncase -6:\ncase 1+2*4 - 1:\ncase 8:\n}\n\
               switch a.(type) {\ncase unsafe.Pointer:\ncase unsafe.Pointer:\n\
               case func():\ncase func():\ncase []int:\ncase []int:\n}\n}\n";
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    let at: Vec<String> = check
        .errors
        .iter()
        .filter(|e| e.msg == "\tprevious case")
        .map(|e| {
            let pos = fset.position(Pos(e.pos.into()));
            format!("{}:{}", pos.line, pos.column)
        })
        .collect();
    assert_eq!(at, ["5:8", "7:9", "9:6", "11:6", "13:12", "17:6", "19:10", "21:6"]);
}
