package p

type G[T any] int
type G2[A, B any] struct{}
type C interface{ ~int }
type CM interface {
	comparable
	m()
}
type E interface{ C }
type M interface{ m() }
type NC C
type AC = comparable

var v1 comparable
var v2 C
var v3 CM
var v4 NC
var v5 interface{ ~int | string }
var v6 M
var v7 G
var v8 any
var v9 E
var v10 AC
var v11, v12 C
var v13 interface{ comparable }
var v14 interface{ int }

func f1(a C, b ...C) (r comparable) { return }
func f2[T C](a T) T { return a }
func f3(G) {}

type S struct {
	f C
	g []C
	h *C
	i map[C]int
	j map[int]C
	k chan C
	l [2]C
	n func(C)
	o struct{ x C }
}

type S2 struct {
	C
}

func (r *G) m2() {}

var _ G[C]
var _ G2[int, comparable]
var _ G[G]

func f4() {
	var x any
	_ = x.(C)
	_, _ = x.(comparable)
	switch x.(type) {
	case C, nil:
	case comparable:
	}
	switch y := x.(type) {
	case C:
		_ = y
	}
	_ = []C{}
	_ = [...]C{}
	_ = [...]G{}
	_ = new(C)
	_ = make([]C, 0)
	_ = make(C)
	_ = make(G)
	_ = (*C)(nil)
	_ = C(nil)
	var y C
	_ = y
	var z G
	_ = z
	_ = func(C) {}
	_ = map[string]C{}
	_ = G[comparable](0)
	_ = x.(G)
}

func f5[T any, P C]() {
	var _ T
	var _ P
	var _ *P
	_ = new(P)
}

var v15 (C)
var v16 *(comparable)

type CI[T any] interface{ ~int | ~string }
type I interface{ m(C) comparable }
type T3 G
type A2 = G
type T4[P G] int
type T5 []G

func f6() {
	_ = CI[int](0)
	var _ CI[int]
	var _ *CI[string]
	_ = (*CM)(nil)
	_ = new(*C)
	_ = new(struct{ f C })
	_ = func() C { return 0 }
}

func f7(x any) {
	_ = new(x)
	_ = make(map[comparable]int)
	var a, b C = f8()
	_, _ = a, b
}

func f8() (C, C)
func k() { _ = make((int)); _ = make(*int) }

func f9(x any) {
	switch t := x.(type) {
	case G:
		t.m()
	}
	switch t := x.(type) {
	case comparable:
		t.m()
	}
	switch t := x.(type) {
	case undefinedT:
		t.m()
	}
}

// The type probe of a call's callee or `new`'s argument fails here (an
// undefined type argument), and the value path evaluates it again: the
// constraint-interface error is reported once.
func f10() {
	_ = G2[C, undefinedU](nil)
	_ = new(G2[C, undefinedV])
}
