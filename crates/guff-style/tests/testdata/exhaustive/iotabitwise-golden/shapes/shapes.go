package shapes

import "test/dep"

// K: iota members and one literal (2.16.0 drops K9 under -i).
type K int

const (
	K0 K = iota
	K1
	K9 K = 9
)

func k(v K) {
	switch v {
	case K0:
	}
}

// L: implicit repetition of an iota expression past a blank, then literals,
// then iota again.
type L int

const (
	L0 L = iota * 3
	_
	L2
	M0 L = 0 + 5
	M1 L = 1
	L6 L = iota * 3
)

func l(v L) {
	switch v {
	case M1:
	}
}

// Q has no iota member at all: under -i it is not enumerated.
type Q int

const (
	Q1 Q = 1
	Q2 Q = 2
)

func q(v Q) {
	switch v {
	case Q1:
	}
}

// F: bit flags; F3 combines two of them.
type F uint

const (
	F1 F = 1 << iota
	F2
	F3 = F1 | F2
	F4 F = 8
)

func fl(v F) {
	switch v {
	case F1:
	}
}

// B: one member per bitwise operator, unary ^ included.
type B int

const (
	B0 B = 100
	B1 B = 6 & 3
	B2 B = 6 | 1
	B3 B = 6 ^ 1
	B4 B = 6 &^ 2
	B5 B = 64 >> 1
	B6 B = ^-50
	B7 B = 1 + 2*3
	B8 B = -(-9)
)

func b(v B) {
	switch v {
	case B0:
	}
}

// Same-package chains, two levels deep, through untyped constants and
// conversions.
const (
	u0 = 2 + 0
	u1 = 2 + iota
	u2 = u1
	v0 = u0 + 10
	v1 = u2 * 4
	w0 = 1 << 5
	w1 = w0 + 1
)

type C int

const (
	C0 C = C(u0)
	C1 C = C(u2) + 30
	C2 C = 0 + C(v1)
	C3 C = C(v0) + 40
	C4 C = C(w1) + 50
	C5 C = C(len("abcdef")) + 60
)

func c(v C) {
	switch v {
	case C0:
	}
}

// X: cross-package constants, answered by dep's facts.
type X int

const (
	X0 X = X(dep.H0)
	X1 X = X(dep.H1) + 10
	X2 X = X(dep.B0) + 20
	X3 X = X(dep.B1) + 30
	X4 X = X(dep.R1) + 40
)

func x(v X) {
	switch v {
	case X0:
	}
}

// Foreign enum types: their members were decided by dep's own run.
func d(v dep.D) {
	switch v {
	case dep.D0:
	}
}

func e(v dep.E) {
	switch v {
	case dep.E1:
	}
}

func ff(v dep.F) {
	switch v {
	case dep.F1:
	}
}

// Function-local enums and a shadowed iota.
func local() {
	type s int
	const (
		s0 s = iota
		s1
		s5 s = 5
		s6 s = 1 << 1
	)
	var v s
	switch v {
	case s0:
	}

	const iota = 9999
	type t int
	const (
		t0 t = iota
		t1 t = iota + 1
	)
	var w t
	switch w {
	case t0:
	}
}

// Map literals see the same membership.
var _ = map[K]int{K0: 1}

func g(v dep.G) {
	switch v {
	case 0:
	}
}
