// Package shapes holds one function per form copylocks distinguishes.
package shapes

import (
	"sync"
	"unsafe"
)

type S struct {
	n  int
	mu sync.Mutex
}

type holder struct {
	s  S
	ps *S
	f  func(...any)
	m  map[string]func(...any)
}

type logger struct{}

func (l *logger) With(...any) *logger { return l }
func (l *logger) Info(...any)         {}

func gen[T any](T)      {}
func gen2[A, B any](B)  {}
func sink(...any)       {}
func pair() (*S, error) { return nil, nil }

type conv S

func leftSides(a []S, m map[string]S, h *holder, p **S, s S, arr [3]S) {
	a[0] = s
	a[len(a)-1] = s
	m["k"] = s
	h.s = s
	(*h).s = s
	**p = s
	(a[1]) = s
	arr[1+2*0] = s
	_ = s
	_, a[2] = 1, s
	*h.ps = (s)
}

func callees(s S, h *holder, l *logger, fs []func(...any)) {
	l.With(1, "x").Info(s)
	h.f(s)
	h.m["k"](s)
	fs[0](s)
	(sink)(s)
	(l.Info)(s)
	gen[S](s)
	gen2[int, S](s)
	gen(s)
	_ = conv(s)
	_ = (conv)(s)
	_ = interface{ M() }(nil)
	_ = append([]S{}, s)
	_ = any(s)
	func(v ...any) {}(s)
	func(v ...any) {
		// a comment inside the literal
		var x int // trailing
		_ = x

		sink(v)
	}(s)
	go sink(s)
	defer h.f(1, s)
	panic(s)
}

func literals(a []S, m map[string]S, h *holder, p *S, ch chan S, x any) {
	_ = []S{a[0], m["k"], h.s, *p, (*p), <-ch, x.(S), *h.ps}
	_ = map[string]S{"a": a[0], "b": *p}
	_ = holder{s: *p}
	_ = [...]any{2: a[1+1]}
	_ = []*S{p, &a[0]}
}

func builtins(s S, arr [2]S, p *S) {
	_ = len(arr)
	_ = (len)(arr)
	_ = cap(arr)
	_ = unsafe.Sizeof(s)
	_ = (unsafe.Sizeof)(s)
	_ = unsafe.Offsetof(s.mu)
	_ = unsafe.Alignof(*p)
	_ = new(*p)
}

func returns(m map[string]S, ch chan S, x any, p *S) (S, S, S, S, any) {
	return m["a"], <-ch, x.(S), *p, m["b"].mu
}

func skipped() S {
	s := *new(S)
	q := *(new(S))
	sink(&s, &q)
	return S{}
}

func multi() {
	a, err := pair()
	b := *a
	sink(err, &b)
	var c, d = *a, *a
	var (
		e = *a
		_ = *a
	)
	sink(&c, &d, &e)
}
