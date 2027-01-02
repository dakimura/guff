package r

import "example.com/dep/a"

// An argument that does not unify with its parameter: the message names both,
// and is dropped when one of them is of the failed import.

func list1[P any](p []P) int { return 0 }

func apply[A, B any](a []A, f func(A) B) []B { return nil }

func three[A comparable, B, C any](a map[A]B, c []C) {}

func spread[P any](p ...P) {}

func prefix[A, B any](a A, b []B) {}

type box[T any] struct{ v T }

func boxed[T any](b box[T], t T) {}

func ident[T any](t T) T { return t }

func mismatched(s string, n int, e error, xs []int, b box[int]) {
	one(n, s)
	one(s, n)
	one(xs, n)
	list1(n)
	list1(s[1:])
	list1(func(i int) string { return "" })
	apply(xs, func(s string) int { return 0 })
	apply(n, n)
	three(n, n)
	three(map[string]int{}, n)
	spread(n, s)
	spread(n, n+1, e)
	spread(s...)
	prefix[int](n, n)
	prefix[string](n, n)
	boxed(b, s)
	boxed(n, s)
	boxed(&b, n)
	var v string = list1(n)
	w := list1(s)
	w.foo()
	_ = apply(xs, ident[string])
	one(n, struct{ X int }{1})
	list1(&xs)
}

func mismatchedFollowOn(xs []int, bad a.T) {
	list1(func(a.T) {})
	one(xs, []a.T{})
	apply(xs, func(string) a.T { return bad })
	apply([]a.T{}, func(string) int { return 1 })
	one(map[string]a.T{}, xs)
}
