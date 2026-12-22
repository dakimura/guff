// Package instvalid has recursive generic types that compile: no type parameter
// grows, so their instances repeat, if only after many.
package instvalid

import (
	"errors"
	"fmt"
)

type ignore[P any] = int

// U's instances are written ever longer (`U[ignore[ignore[…]]]`), but ignore
// drops its type parameter: they are all U[int].
type U[P any] struct{ u *U[ignore[P]] }

func (u *U[P]) M() (*U[ignore[P]], error) { return u.u, errors.New("m") }

func F(u *U[string]) {
	x := u.u.u.u.u.u.u.u.u
	x.M()
	fmt.Printf("%d\n", "endless")
}

// node's second type argument is a new `func(K) error` at every step.
type node[K, V any] struct {
	val   V
	stats *node[K, func(K) error]
}

func N(n *node[int, string]) {
	_ = n.stats.stats.stats.stats.stats.stats.val(1)
	fmt.Printf("%d\n", n.val)
}

// big has 5040 instances.
type big[A, B, C, D, E, F, G any] struct {
	l *big[B, C, D, E, F, G, A]
	s *big[B, A, C, D, E, F, G]
	a A
}

func (b big[A, B, C, D, E, F, G]) close() error { return nil }

func G(r big[int, string, bool, uint, byte, int8, int16]) {
	r.l.l.l.l.l.l.l.s.s.close()
	fmt.Printf("%s %d\n", r.l.l.l.l.l.l.l.s.s.a, r.l.s.a)
}

type list[P any] struct{ v []P }

func H(l list[list[list[list[list[list[list[int]]]]]]]) {
	fmt.Printf("%s\n", l.v[0].v[0].v[0].v[0].v[0].v[0].v[0])
}
