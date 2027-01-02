//! go1.27 `operandString` in statement diagnostics (`go/types/stmt.go`,
//! `range.go`, and `chanElem` in `expr.go`): go/defer, unused expression
//! statements, send, inc/dec, duplicate expression-switch cases, switch tags,
//! range clauses and type-switch guards. Shapes: identifiers, selectors, calls,
//! conversions, builtins, untyped and typed constants (folded values),
//! literals, nil, parenthesised expressions, type parameters, and the cause
//! clauses for send / range. Expected lines are go1.27.1's go/types output, with
//! the send positions and the "\tprevious case" lines of go1.27.5's
//! `go build -gcflags=-e` (the statement's start, the earlier case's node).

use guff::ast::File;
use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const SRC: &str = r#"package p

type S struct {
	a int
	r <-chan int
	m map[int]int
}

type MyInt int

func f() int       { return 0 }
func g() (int, int) { return 0, 0 }
func h()           {}

func _(x int, s S, ch chan int, rc <-chan int, sc chan<- int, str string, fl float64, p *S) {
	go f()
	defer f()
	go int(x)
	defer MyInt(1)
	go len("s")
	defer append([]int{}, 1)
	go (f)()
	x + 1
	<-ch == 1
	len(str)
	-1
	1 + 2
	"s"
	s.a
	int(x)
	f
	x
	nil
	MyInt
	len
	rc <- 1
	s.r <- 1
	x <- 1
	f() <- 1
	s.a <- 1
	1 <- 1
	str++
	s.m[1]++
	p.a++
	"s"--
	(str)++
	f()++
	*p++
	switch 1 {
	case 1, 1:
	case 2, 1 + 1:
	}
	switch str {
	case "a", "a":
	}
	switch MyInt(1) {
	case 2, 2:
	}
	const k = 3
	switch x {
	case k, 3:
	case 1.0, 1:
	}
	switch []int{} {
	}
	switch m := map[int]int{}; m {
	}
	switch f {
	}
	switch s.m {
	}
	switch func() {} {
	}
	for range fl {
	}
	for range s.a {
	}
	for range 1.5 {
	}
	for range sc {
	}
	for range nil {
	}
	for range f {
	}
	for i, j := range 10 {
		_, _ = i, j
	}
	for i, j := range x {
		_, _ = i, j
	}
	for i, j := range ch {
		_, _ = i, j
	}
	for i, j := range s.r {
		_, _ = i, j
	}
	switch x.(type) {
	}
	switch s.a.(type) {
	}
	switch f().(type) {
	}
	switch y := str.(type) {
	default:
		_ = y
	}
	switch (1).(type) {
	}
}

func _[T any, C ~chan int | ~chan string, P ~[]int | ~string](t T, c C, pp P) {
	t <- 1
	c <- 1
	t++
	switch t {
	}
	for range t {
	}
	for range pp {
	}
	for range c {
	}
	switch t.(type) {
	}
	switch pp.(type) {
	}
	type W struct{ v T }
	var w W
	switch w.v.(type) {
	}
}

func _(fn func(func() bool), fn2 func(func(int) bool), bad func(int)) {
	for x := range fn {
		_ = x
	}
	for x, y := range fn2 {
		_, _ = x, y
	}
	for range bad {
	}
}

type NC struct{ s []int }

func _(n NC, a [2][]int, i interface{ M() }) {
	switch n {
	}
	switch a {
	}
	switch (NC{}) {
	}
	switch n.s {
	}
	switch i {
	}
	for range 1 << 7 {
	}
	for i := range "s" {
		_ = i
	}
}

type RC <-chan int

func _[T any, C ~chan int | ~chan string, D ~chan int | ~<-chan int, E ~chan<- int | ~chan int, U ~int | ~chan int](x int, s S, sc chan<- int, t T, c C, d D, e E, u U, rc RC, m MyInt) {
	_ = <-x
	_ = <-s.a
	_ = <-sc
	_ = <-(sc)
	_ = <-f()
	_ = <-t
	_ = <-c
	_ = <-e
	_ = <-u
	_ = <-m
	_ = <-nil
	d <- 1
	e <- 1
	u <- 1
	rc <- 1
	m <- 1
	for range e {
	}
	for range d {
	}
}

func _(a func(int), b func(func(int)), c func(func(int) MyBool), d func(func(int, int, int) bool), e func(func(...int) bool), g func(func(int) bool) int, h func(int, int)) {
	for range a {
	}
	for range b {
	}
	for range c {
	}
	for range d {
	}
	for range e {
	}
	for range g {
	}
	for range h {
	}
}

type MyBool bool

func _[Y func(int) bool | func(string) bool, Z interface{ func(int) bool }](y func(Y), z func(Z)) {
	for range y {
	}
	for x := range z {
		_ = x
	}
}

type A int
type B int
type CA chan A
type RA <-chan A

func _[C interface{ ~chan A | ~chan B }, K interface{ CA | RA | chan<- A }, L interface{ ~[]A | ~[]B }, Y interface{ func(A) bool | func(B) bool }](c C, k K, l L, y func(Y)) {
	<-c
	c <- 1
	for range c {
	}
	k <- 1
	for range l {
	}
	for range y {
	}
}
"#;

fn parse(fset: &std::sync::Arc<FileSet>, name: &str, src: &str) -> File {
    parse_file(fset, name, src.as_bytes(), Mode::NONE).expect("parse")
}

#[test]
fn statement_errors_render_the_operand() {
    let fset = FileSet::new();
    let mut check = Checker::new(Config::default());
    check.check_files(vec![parse(&fset, "p.go", SRC)]);
    let got: Vec<String> = check
        .errors
        .iter()
        .map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            format!("{}:{}: {}", p.line, p.column, e.msg)
        })
        .collect();
    let want = [
        "18:5: go requires function call, not conversion int(x) (value of type int)",
        "19:8: defer requires function call, not conversion MyInt(1) (constant 1 of int type MyInt)",
        "20:5: go discards result of len(\"s\") (constant 1 of type int)",
        "21:8: defer discards result of append([]int{}, 1) (value of type []int)",
        "23:2: x + 1 (value of type int) is not used",
        "24:2: <-ch == 1 (untyped bool value) is not used",
        "25:2: len(str) (value of type int) is not used",
        "26:2: -1 (untyped int constant) is not used",
        "27:2: 1 + 2 (untyped int constant 3) is not used",
        "28:2: \"s\" (untyped string constant) is not used",
        "29:2: s.a (variable of type int) is not used",
        "30:2: int(x) (value of type int) is not used",
        "31:2: f (value of type func() int) is not used",
        "32:2: x (variable of type int) is not used",
        "33:2: nil is not used",
        "34:2: MyInt (type) is not an expression",
        "35:2: len (built-in) must be called",
        "36:2: invalid operation: cannot send to receive-only channel <-chan int rc (variable of type <-chan int)",
        "37:2: invalid operation: cannot send to receive-only channel <-chan int s.r (variable of type <-chan int)",
        "38:2: invalid operation: cannot send to non-channel int x (variable of type int)",
        "39:2: invalid operation: cannot send to non-channel int f() (value of type int)",
        "40:2: invalid operation: cannot send to non-channel int s.a (variable of type int)",
        "41:2: invalid operation: cannot send to non-channel untyped int 1 (untyped int constant)",
        "42:2: invalid operation: str++ (non-numeric type string)",
        "45:2: invalid operation: \"s\"-- (non-numeric type untyped string)",
        "46:2: invalid operation: (str)++ (non-numeric type string)",
        "47:2: cannot assign to f() (neither addressable nor a map index expression)",
        "48:2: invalid operation: *p++ (non-numeric type S)",
        "50:10: duplicate case 1 (constant of type int) in expression switch",
        "50:7: \tprevious case",
        "51:10: duplicate case 1 + 1 (constant 2 of type int) in expression switch",
        "51:7: \tprevious case",
        "54:12: duplicate case \"a\" (constant of type string) in expression switch",
        "54:7: \tprevious case",
        "57:10: duplicate case 2 (constant of int type MyInt) in expression switch",
        "57:7: \tprevious case",
        "61:10: duplicate case 3 (constant of type int) in expression switch",
        "61:7: \tprevious case",
        "62:12: duplicate case 1 (constant of type int) in expression switch",
        "62:7: \tprevious case",
        "74:12: cannot range over fl (variable of type float64)",
        "78:12: cannot range over 1.5 (untyped float constant)",
        "80:12: cannot range over sc (variable of type chan<- int): receive from send-only channel chan<- int",
        "82:12: cannot range over nil",
        "84:12: cannot range over f (value of type func() int): func must be func(yield func(...) bool): wrong argument count",
        "86:9: range over 10 (untyped int constant) permits only one iteration variable",
        "89:9: range over x (variable of type int) permits only one iteration variable",
        "92:9: range over ch (variable of type chan int) permits only one iteration variable",
        "95:9: range over s.r (variable of type <-chan int) permits only one iteration variable",
        "98:9: x (variable of type int) is not an interface",
        "100:9: s.a (variable of type int) is not an interface",
        "102:9: f() (value of type int) is not an interface",
        "104:14: str (variable of type string) is not an interface",
        "108:9: (1) (untyped int constant 1) is not an interface",
        "113:2: invalid operation: cannot send to t (variable of type T constrained by any): no specific channel type",
        "114:2: invalid operation: cannot send to c (variable of type C constrained by ~chan int | ~chan string): channels chan int and chan string have different element types",
        "115:2: invalid operation: t++ (non-numeric type T)",
        "116:9: cannot switch on t (variable of type T constrained by any) (T is not comparable)",
        "118:12: cannot range over t (variable of type T constrained by any): no specific type",
        "120:12: cannot range over pp (variable of type P constrained by ~[]int | ~string): []int and string have different underlying types",
        "122:12: cannot range over c (variable of type C constrained by ~chan int | ~chan string): channels chan int and chan string have different element types",
        "124:9: cannot use type switch on type parameter value t (variable of type T constrained by any)",
        "126:9: cannot use type switch on type parameter value pp (variable of type P constrained by ~[]int | ~string)",
        "130:9: cannot use type switch on type parameter value w.v (variable of type T constrained by any)",
        "135:6: range over fn (variable of type func(func() bool)) permits no iteration variables",
        "138:9: range over fn2 (variable of type func(func(int) bool)) permits only one iteration variable",
        "141:12: cannot range over bad (variable of type func(int)): func must be func(yield func(...) bool): argument is not func",
        "148:9: cannot switch on n (variable of struct type NC) (NC is not comparable)",
        "150:9: cannot switch on a (variable of type [2][]int) ([2][]int is not comparable)",
        "152:9: cannot switch on (NC{}) (value of struct type NC) (NC is not comparable)",
        "168:8: invalid operation: cannot receive from non-channel int x (variable of type int)",
        "169:8: invalid operation: cannot receive from non-channel int s.a (variable of type int)",
        "170:8: invalid operation: cannot receive from send-only channel chan<- int sc (variable of type chan<- int)",
        "171:8: invalid operation: cannot receive from send-only channel chan<- int (sc) (variable of type chan<- int)",
        "172:8: invalid operation: cannot receive from non-channel int f() (value of type int)",
        "173:8: invalid operation: cannot receive from t (variable of type T constrained by any): no specific channel type",
        "174:8: invalid operation: cannot receive from c (variable of type C constrained by ~chan int | ~chan string): channels chan int and chan string have different element types",
        "175:8: invalid operation: cannot receive from e (variable of type E constrained by ~chan<- int | ~chan int): send-only channel chan<- int",
        "176:8: invalid operation: cannot receive from u (variable of type U constrained by ~int | ~chan int): non-channel int",
        "177:8: invalid operation: cannot receive from non-channel MyInt m (variable of int type MyInt)",
        "178:8: invalid operation: cannot receive from non-channel untyped nil nil",
        "179:2: invalid operation: cannot send to d (variable of type D constrained by ~chan int | ~<-chan int): receive-only channel <-chan int",
        "181:2: invalid operation: cannot send to u (variable of type U constrained by ~int | ~chan int): non-channel int",
        "182:2: invalid operation: cannot send to receive-only channel RC rc (variable of chan type RC)",
        "183:2: invalid operation: cannot send to non-channel MyInt m (variable of int type MyInt)",
        "184:12: cannot range over e (variable of type E constrained by ~chan<- int | ~chan int): receive from send-only channel chan<- int",
        "191:12: cannot range over a (variable of type func(int)): func must be func(yield func(...) bool): argument is not func",
        "193:12: cannot range over b (variable of type func(func(int))): func must be func(yield func(...) bool): yield func does not return bool",
        "195:12: cannot range over c (variable of type func(func(int) MyBool)): func must be func(yield func(...) bool): yield func returns user-defined boolean, not bool",
        "197:12: cannot range over d (variable of type func(func(int, int, int) bool)): func must be func(yield func(...) bool): yield func has too many parameters",
        "199:12: cannot range over e (variable of type func(func(...int) bool)): yield func of type func(...int) bool cannot be variadic",
        "201:12: cannot range over g (variable of type func(func(int) bool) int): func must be func(yield func(...) bool): unexpected results",
        "203:12: cannot range over h (variable of type func(int, int)): func must be func(yield func(...) bool): wrong argument count",
        "210:12: cannot range over y (variable of type func(Y)): func must be func(yield func(...) bool): in yield type, func(int) bool and func(string) bool have different underlying types",
        "223:4: invalid operation: cannot receive from c (variable of type C constrained by interface{~chan A | ~chan B}): channels chan A and chan B have different element types",
        "224:2: invalid operation: cannot send to c (variable of type C constrained by interface{~chan A | ~chan B}): channels chan A and chan B have different element types",
        "225:12: cannot range over c (variable of type C constrained by interface{~chan A | ~chan B}): channels chan A and chan B have different element types",
        "227:2: invalid operation: cannot send to k (variable of type K constrained by interface{CA | RA | chan<- A}): receive-only channel RA",
        "228:12: cannot range over l (variable of type L constrained by interface{~[]A | ~[]B}): []A and []B have different underlying types",
        "230:12: cannot range over y (variable of type func(Y)): func must be func(yield func(...) bool): in yield type, func(A) bool and func(B) bool have different underlying types",
    ];
    for (i, (g, w)) in got.iter().zip(want.iter()).enumerate() {
        if g != w {
            eprintln!("#{i}\n  got:  {g}\n  want: {w}");
        }
    }
    assert_eq!(got, want);
}

/// `rangeKeyVal`'s version gates: range over an integer needs go1.22, range
/// over a function go1.23; the cause follows the operand.
const VERSION_SRC: &str = r#"package p

func _(n int, f func(func(int) bool)) {
	for range 10 {
	}
	for i := range n {
		_ = i
	}
	for x := range f {
		_ = x
	}
}
"#;

#[test]
fn range_version_gates_name_the_operand() {
    let run = |version: &str| {
        let fset = FileSet::new();
        // The effective version is per file (`initFiles`); guff's callers set
        // it on the parsed file.
        let mut file = parse(&fset, "p.go", VERSION_SRC);
        file.go_version = version.to_string();
        let mut check = Checker::new(Config::default());
        check.check_files(vec![file]);
        check
            .errors
            .iter()
            .map(|e| {
                let p = fset.position(Pos(e.pos as i64));
                format!("{}:{}: {}", p.line, p.column, e.msg)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        run("go1.21"),
        [
            "4:12: cannot range over 10 (untyped int constant): requires go1.22 or later",
            "6:17: cannot range over n (variable of type int): requires go1.22 or later",
            "9:17: cannot range over f (variable of type func(func(int) bool)): requires go1.23 or later",
        ]
    );
    assert_eq!(
        run("go1.22"),
        ["9:17: cannot range over f (variable of type func(func(int) bool)): requires go1.23 or later"]
    );
    assert!(run("go1.23").is_empty());
}

const PACKAGE_VERSION_SRC: &str = r#"package p

func f() {
	for range 10 {
	}
	_ = min(1, 2)
}
"#;

/// `initFiles` (issue #350): a file without `//go:build` is checked at
/// `Config.GoVersion` (the module's `go` line); one with it at
/// max(fileVersion, go1.21).
#[test]
fn package_version_applies_to_files_without_a_build_version() {
    let run = |package: &str, file_version: &str| {
        let fset = FileSet::new();
        let mut file = parse(&fset, "p.go", PACKAGE_VERSION_SRC);
        file.go_version = file_version.to_string();
        let mut check = Checker::new(Config { go_version: package.to_string(), ..Config::default() });
        check.check_files(vec![file]);
        check
            .errors
            .iter()
            .map(|e| {
                let p = fset.position(Pos(e.pos as i64));
                format!("{}:{}: {}", p.line, p.column, e.msg)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        run("go1.20", ""),
        [
            "4:12: cannot range over 10 (untyped int constant): requires go1.22 or later",
            "6:6: built-in min requires go1.21 or later",
        ]
    );
    // go1.18 is raised to go1.21: min is allowed, range-over-int is not.
    assert_eq!(
        run("go1.20", "go1.18"),
        ["4:12: cannot range over 10 (untyped int constant): requires go1.22 or later"]
    );
    assert!(run("go1.20", "go1.22").is_empty());
    assert!(run("go1.20.3", "go1.22").is_empty());
    assert!(run("", "").is_empty());
}
