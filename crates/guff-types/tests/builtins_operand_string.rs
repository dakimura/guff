//! go1.27 `operandString` in built-in call diagnostics (`go/types/builtins.go`
//! and `sliceElem`): close, min/max, len/cap, clear, delete, copy, append,
//! unsafe.Slice/SliceData/Sizeof/Offsetof, `exclude` on built-in arguments,
//! and the argument-count / `...` errors. Shapes: identifiers, selectors,
//! calls, parenthesised expressions, untyped constants, nil, named types, and
//! type parameters (whose type sets drive the close/clear/delete/append/copy
//! causes). Expected lines are go1.27.5's `go build -gcflags=-e` output.

use guff::ast::File;
use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const SRC: &str = r#"package p

import "unsafe"

type S struct {
	a int
	r <-chan int
	m map[int]int
	s []int
}

type MyInt int

func f() int        { return 0 }
func h()            {}
func sl() []int     { return nil }

type Big struct {
	a [1 << 61]int64
	b int
}

func _(x int, s S, ch chan int, rc <-chan int, str string, m map[int]int, b bool, c complex128, p *S, ints []int, strs []string, mi MyInt, bp *Big) {
	close(x)
	close(f())
	close(1)
	close(nil)
	close(s.a)
	close(rc)
	close(s.r)
	close((rc))
	_ = min(m)
	_ = max(b, b)
	_ = min(1, c)
	_ = max(true)
	_ = min(f(), s.m)
	_ = min(ints)
	_ = len(x)
	_ = cap(m)
	_ = len(1)
	_ = cap(f())
	_ = len(s.a)
	_ = cap(str)
	_ = len(mi)
	_ = len(b)
	clear(x)
	clear("s")
	clear(f())
	clear(s.a)
	clear(1.5)
	delete(x, 1)
	delete(ints, 1)
	delete(s.s, 1)
	delete(f(), 1)
	copy(ints, strs)
	copy(s.s, []string{})
	copy(sl(), strs)
	copy(x, ints)
	copy(ints, x)
	_ = append(x, 1)
	_ = append(nil, 1)
	_ = append(1)
	_ = append(f())
	_ = append(s.a)
	_ = append(mi, 1)
	_ = unsafe.Slice(x, 1)
	_ = unsafe.Slice(f(), 1)
	_ = unsafe.Slice(ints, 1)
	_ = unsafe.Slice(nil, 1)
	_ = unsafe.SliceData(x)
	_ = unsafe.SliceData(p)
	_ = unsafe.SliceData(f())
	_ = unsafe.SliceData(str)
	_ = unsafe.Sizeof(*bp)
	_ = unsafe.Sizeof(Big{})
	_ = unsafe.Sizeof(bp.a)
	_ = unsafe.Offsetof(bp.b)
	_ = new(h())
	_ = new(len)
	_ = len(h())
	_ = len(len)
	_ = len(MyInt)
}

type A int
type B int

func _[T any, M ~map[int]int | ~map[string]int, N ~map[int]int | ~[]int, L ~[]A | ~[]B, C ~chan int | ~<-chan int, P ~*int | ~int, Q ~[]int | ~string](t T, m M, n N, l L, c C, pp P, q Q) {
	close(t)
	close(c)
	_ = min(t)
	_ = len(t)
	clear(t)
	clear(q)
	delete(t, 1)
	delete(m, 1)
	delete(n, 1)
	_ = append(t, 1)
	_ = append(l, 1)
	_ = append(q, 1)
	copy(l, l)
	copy(t, l)
	_ = unsafe.Slice(t, 1)
	_ = unsafe.Slice(pp, 1)
	_ = unsafe.SliceData(t)
	_ = unsafe.SliceData(q)
}

func _(ints []int, x int) {
	copy(ints, MyInt)
	_ = min(1, len)
	_ = append(ints, h())
	_ = max(x, h())
	_ = len()
	_ = len(1, 2)
	close(ints, ints)
	_ = append()
	_ = new(MyInt, 1)
	_ = min()
}

func _(ints []int) {
	_ = len(ints...)
	close(ints...)
}
"#;

fn parse(fset: &std::sync::Arc<FileSet>, name: &str, src: &str) -> File {
    parse_file(fset, name, src.as_bytes(), Mode::NONE).expect("parse")
}

#[test]
fn builtin_errors_render_the_operand() {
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
        "24:8: invalid operation: cannot close non-channel x (variable of type int)",
        "25:8: invalid operation: cannot close non-channel f() (value of type int)",
        "26:8: invalid operation: cannot close non-channel 1 (untyped int constant)",
        "27:8: invalid operation: cannot close non-channel nil",
        "28:8: invalid operation: cannot close non-channel s.a (variable of type int)",
        "29:8: invalid operation: cannot close receive-only channel rc (variable of type <-chan int)",
        "30:8: invalid operation: cannot close receive-only channel s.r (variable of type <-chan int)",
        "31:8: invalid operation: cannot close receive-only channel (rc) (variable of type <-chan int)",
        "32:10: invalid argument: m (variable of type map[int]int) cannot be ordered",
        "33:10: invalid argument: b (variable of type bool) cannot be ordered",
        "34:13: invalid argument: c (variable of type complex128) cannot be ordered",
        "35:10: invalid argument: true (untyped bool constant) cannot be ordered",
        "36:15: invalid argument: s.m (variable of type map[int]int) cannot be ordered",
        "37:10: invalid argument: ints (variable of type []int) cannot be ordered",
        "38:10: invalid argument: x (variable of type int) for built-in len",
        "39:10: invalid argument: m (variable of type map[int]int) for built-in cap",
        "40:10: invalid argument: 1 (untyped int constant) for built-in len",
        "41:10: invalid argument: f() (value of type int) for built-in cap",
        "42:10: invalid argument: s.a (variable of type int) for built-in len",
        "43:10: invalid argument: str (variable of type string) for built-in cap",
        "44:10: invalid argument: mi (variable of int type MyInt) for built-in len",
        "45:10: invalid argument: b (variable of type bool) for built-in len",
        "46:8: invalid argument: cannot clear x (variable of type int): argument must be (or constrained by) map or slice",
        "47:8: invalid argument: cannot clear \"s\" (untyped string constant): argument must be (or constrained by) map or slice",
        "48:8: invalid argument: cannot clear f() (value of type int): argument must be (or constrained by) map or slice",
        "49:8: invalid argument: cannot clear s.a (variable of type int): argument must be (or constrained by) map or slice",
        "50:8: invalid argument: cannot clear 1.5 (untyped float constant): argument must be (or constrained by) map or slice",
        "51:9: invalid argument: x (variable of type int) is not a map",
        "52:9: invalid argument: ints (variable of type []int) is not a map",
        "53:9: invalid argument: s.s (variable of type []int) is not a map",
        "54:9: invalid argument: f() (value of type int) is not a map",
        "55:7: invalid copy: arguments ints (variable of type []int) and strs (variable of type []string) have different element types int and string",
        "56:7: invalid copy: arguments s.s (variable of type []int) and []string{} (value of type []string) have different element types int and string",
        "57:7: invalid copy: arguments sl() (value of type []int) and strs (variable of type []string) have different element types int and string",
        "58:7: invalid copy: argument must be a slice; have x (variable of type int)",
        "59:13: invalid copy: argument must be a slice; have x (variable of type int)",
        "60:13: invalid append: argument must be a slice; have x (variable of type int)",
        "61:13: invalid append: argument must be a slice; have untyped nil",
        "62:13: invalid append: argument must be a slice; have 1 (untyped int constant)",
        "63:13: invalid append: argument must be a slice; have f() (value of type int)",
        "64:13: invalid append: argument must be a slice; have s.a (variable of type int)",
        "65:13: invalid append: argument must be a slice; have mi (variable of int type MyInt)",
        "66:19: invalid argument: x (variable of type int) is not a pointer",
        "67:19: invalid argument: f() (value of type int) is not a pointer",
        "68:19: invalid argument: ints (variable of type []int) is not a pointer",
        "69:19: invalid argument: nil is not a pointer",
        "70:23: invalid argument: x (variable of type int) is not a slice",
        "71:23: invalid argument: p (variable of type *S) is not a slice",
        "72:23: invalid argument: f() (value of type int) is not a slice",
        "73:23: invalid argument: str (variable of type string) is not a slice",
        "74:20: *bp (variable of struct type Big) is too large",
        "75:20: Big{} (value of struct type Big) is too large",
        "76:20: bp.a (variable of type [2305843009213693952]int64) is too large",
        "77:22: bp (variable of type *Big) is too large",
        "78:10: h() (no value) used as value or type",
        "79:10: len (built-in) must be called",
        "80:10: h() (no value) used as value",
        "81:10: len (built-in) must be called",
        "82:10: MyInt (type) is not an expression",
        "89:8: invalid operation: cannot close non-channel t (variable of type T constrained by any)",
        "90:8: invalid operation: cannot close receive-only channel c (variable of type C constrained by ~chan int | ~<-chan int)",
        "91:10: invalid argument: t (variable of type T constrained by any) cannot be ordered",
        "92:10: invalid argument: t (variable of type T constrained by any) for built-in len",
        "93:8: invalid argument: cannot clear t (variable of type T constrained by any): argument must be (or constrained by) map or slice",
        "94:8: invalid argument: cannot clear q (variable of type Q constrained by ~[]int | ~string): argument must be (or constrained by) map or slice",
        "95:9: invalid argument: t (variable of type T constrained by any) is not a map",
        "96:9: invalid argument: maps of m (variable of type M constrained by ~map[int]int | ~map[string]int) must have identical key types",
        "97:9: invalid argument: n (variable of type N constrained by ~map[int]int | ~[]int) is not a map",
        "98:13: invalid append: argument must be a slice; have t (variable of type T constrained by any)",
        "99:13: invalid append: mismatched slice element types A and B in l (variable of type L constrained by ~[]A | ~[]B)",
        "100:13: invalid append: argument must be a slice; have q (variable of type Q constrained by ~[]int | ~string)",
        "101:7: invalid copy: mismatched slice element types A and B in l (variable of type L constrained by ~[]A | ~[]B)",
        "102:7: invalid copy: argument must be a slice; have t (variable of type T constrained by any)",
        "103:19: invalid argument: t (variable of type T constrained by any) is not a pointer",
        "104:19: invalid argument: pp (variable of type P constrained by ~*int | ~int) is not a pointer",
        "105:23: invalid argument: t (variable of type T constrained by any) is not a slice",
        "106:23: invalid argument: q (variable of type Q constrained by ~[]int | ~string) is not a slice",
        "110:13: MyInt (type) is not an expression",
        "111:13: len (built-in) must be called",
        "112:19: h() (no value) used as value",
        "113:13: h() (no value) used as value",
        "114:6: invalid operation: not enough arguments for len() (expected 1, found 0)",
        "115:6: invalid operation: too many arguments for len(1, 2) (expected 1, found 2)",
        "116:2: invalid operation: too many arguments for close(ints, ints) (expected 1, found 2)",
        "117:6: invalid operation: not enough arguments for append() (expected 1, found 0)",
        "118:6: invalid operation: too many arguments for new(MyInt, 1) (expected 1, found 2)",
        "119:6: invalid operation: not enough arguments for min() (expected 1, found 0)",
        "123:6: invalid operation: invalid use of ... with built-in len",
        "124:2: invalid operation: invalid use of ... with built-in close",
    ];
    for (i, (g, w)) in got.iter().zip(want.iter()).enumerate() {
        if g != w {
            eprintln!("#{i}\n  got:  {g}\n  want: {w}");
        }
    }
    assert_eq!(got, want);
}

/// `close`, `clear` and `delete` ask `underIs`, not `commonUnder`: the terms of
/// a type set only have to be acceptable one by one. Channels of different
/// element types are all closeable, a slice/map mix is clearable, and maps
/// that share a key type accept `delete` whatever their values. go1.27.1
/// accepts all three.
const TYPESET_SRC: &str = r#"package p

func _[C ~chan int | ~chan string, Q ~[]int | ~map[int]int, M ~map[int]int | ~map[int]string](c C, q Q, m M) {
	close(c)
	clear(q)
	delete(m, 1)
}
"#;

#[test]
fn close_clear_delete_accept_mixed_type_sets() {
    let fset = FileSet::new();
    let mut check = Checker::new(Config::default());
    check.check_files(vec![parse(&fset, "p.go", TYPESET_SRC)]);
    let msgs: Vec<&String> = check.errors.iter().map(|e| &e.msg).collect();
    assert!(msgs.is_empty(), "{msgs:?}");
}
