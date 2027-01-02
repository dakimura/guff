// Package convert declares types by an instance of a type that is still being
// declared.
package convert

import (
	"fmt"
	"unsafe"
)

type foo[P any] struct {
	x *bar[P]
	z *baz[P]
	p P
}

type bar[Q any] foo[Q]

type baz[Q any] bar[Q]

func (b *bar[R]) toFoo() *foo[R] { return (*foo[R])(b) }
func (f *foo[R]) toBar() *bar[R] { return (*bar[R])(f) }
func (b *bar[R]) value() foo[R]  { return foo[R](*b) }

func use(b *bar[int], z *baz[string]) {
	_ = (*foo[int])(b)
	_ = (*bar[string])(z)
	fmt.Printf("%s\n", b.p)
	fmt.Printf("%s\n", b.x.x.p)
	fmt.Printf("%d\n", z.x.z.p)
	fmt.Printf("%s\n", b.toFoo().toBar().value().p)
}

// The outer type is not generic, or the waiting one is not.
type plain struct {
	g *generic[int]
	p int
}

type generic[T any] plain

type outer[T any] struct {
	w *whole
	p T
}

type whole outer[bool]

// Type arguments that change places.
type swap[A, B any] struct {
	s *swapped[B, A]
	a A
	b B
}

type swapped[A, B any] swap[B, A]

func others(g *generic[string], w *whole, s *swapped[int, string]) {
	_ = (*plain)(g)
	_ = (*outer[bool])(w)
	_ = (*swap[string, int])(s)
	fmt.Printf("%s\n", g.g.p)
	fmt.Printf("%d\n", w.w.p)
	fmt.Printf("%d\n", s.a)
	fmt.Printf("%d\n", s.b)
}

// Not only structs.
type (
	slice[P any]       []slice2[P]
	slice2[Q any]      slice[Q]
	dict[P comparable] map[P]dict2[P]
	dict2[Q comparable] dict[Q]
	fn[P any]          func(fn2[P]) P
	fn2[Q any]         fn[Q]
	iface[P any]       interface{ M(iface2[P]) P }
	iface2[Q any]      iface[Q]
)

func literals(s slice2[int], d dict2[string], f fn2[int], i iface2[int], j iface[int]) {
	_ = slice[int](s)
	for range s[0] {
	}
	_ = d["a"]["b"]
	i, j = j, i
	fmt.Printf("%s %s\n", f(f), i.M(j))
}

// Used by the initializers of constants and variables.
const size = unsafe.Sizeof(bar[int64]{})

type task struct{ run action[int] }

type action[T any] func(t *task, a T) T

var (
	_ [size]byte = [24]byte{}
	b            = bar[int]{p: 1}
	c            = (*foo[int])(&b)
	t            = task{run: func(_ *task, a int) int { return a }}
	_            = fmt.Sprintf("%s %s", c.p, t.run(nil, 1))
)

type getter interface{ value() foo[int] }

var (
	_ getter = (*bar[int])(nil)
	_        = []any{use, others, literals}
)
