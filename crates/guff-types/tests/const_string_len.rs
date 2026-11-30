//! An untyped string constant longer than 2e9 bytes is an error
//! (go.dev/issue/78346, go1.27 `Checker.overflow`): "constant string too long
//! (N bytes > 2000000000 bytes)" at the operator, and the result becomes
//! unknown, so later uses of it draw no further error.
//!
//! The source is go1.27's `internal/types/testdata/fixedbugs/issue78346.go`
//! (its `//go:build ignore` keeps it out of upstream's own test run), plus a
//! left-nested `E + E + E`, two short concatenations, and `len` of a long
//! and of an unknown constant. Expected lines are
//! go1.27.1 go/types output (`types.Config{Error: …}` collecting every error).
//!
//! This test holds about 2.1 GB: `a` … `E` double a one-byte string 30 times
//! and every constant keeps its value. It is alone in its test binary so that
//! nothing else runs beside it. `F` and `I` are *not* built — guff checks the
//! length before concatenating (see `Checker::string_too_long`); building them
//! would take 2 GB more each — and `len(E)` does not copy `E`.

use guff::parser::{parse_file, Mode};
use guff::position::{FileSet, Pos};
use guff_types::{Checker, Config};

const SRC: &str = r#"package p

const (
	a = "x"
	b = a + a
	c = b + b
	d = c + c
	e = d + d
	f = e + e
	g = f + f
	h = g + g
	i = h + h
	j = i + i
	k = j + j
	l = k + k
	m = l + l
	n = m + m
	o = n + n
	p = o + o
	q = p + p
	r = q + q
	s = r + r
	t = s + s
	u = t + t
	v = u + u
	w = v + v
	x = w + w
	y = x + x
	z = y + y
	A = z + z
	B = A + A
	C = B + B
	D = C + C
	E = D + D
	F = E + E
	G = F + F
)

const I = E + E + E

const ok = "x" + "y"

const T string = "ab"

const U = T + T

var _ = len(F)

const L = len(E)

// Both lengths are non-negative only if len(E) is exactly 2^30.
var _ [L - 1073741824]int
var _ [1073741824 - L]int
"#;

fn check(src: &str) -> Vec<String> {
    let fset = FileSet::new();
    let file = parse_file(&fset, "p.go", src.as_bytes(), Mode::NONE).expect("parse");
    let mut check = Checker::new(Config::default());
    check.check_files(vec![file]);
    let mut got: Vec<(usize, usize, String)> = check
        .errors
        .iter()
        .map(|e| {
            let p = fset.position(Pos(e.pos as i64));
            (p.line as usize, p.column as usize, e.msg.clone())
        })
        .collect();
    got.sort();
    got.into_iter()
        .map(|(l, c, m)| format!("{}:{}: {}", l, c, m))
        .collect()
}

#[test]
fn untyped_string_constant_longer_than_2e9_bytes_is_an_error() {
    let want = [
        "35:8: constant string too long (2147483648 bytes > 2000000000 bytes)",
        "39:13: constant string too long (2147483648 bytes > 2000000000 bytes)",
    ];
    assert_eq!(check(SRC), want);
}
