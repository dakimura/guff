// Package funcs passes generic functions to generic functions.
package funcs

import "fmt"

func f[P any](p P) P        { return p }
func two[P any](P, P)       {}
func all[P any](...P)       {}
func cmp[P ~func(T) R, T, R any](P) (r R) { return }

func g[Q int](Q)                      {}
func h[Q any](Q)                      {}
func ret[Q int](q Q) []Q              { return nil }
func elems[S []E, E int](S) (e E)     { return }
func part[A any, B int](a A, b B) A   { return a }
func k(int)                           {}

type pair[T any] struct{ a, b T }

func mk[T any](a, b T) pair[T] { return pair[T]{a, b} }

func use() {
	f(g)(1)
	two(g, g)
	two(g, k)
	two(h, k)
	two(k, h)
	two(g, h)
	all(g, k, g, nil)
	f(f(g))(2)
	mk(g, g).a(3)

	fmt.Printf("%s\n", f(ret)(1))
	fmt.Printf("%s\n", f(elems)([]int{1}))
	fmt.Printf("%d\n", f(part[string])("a", 1))
	fmt.Printf("%s\n", cmp(ret))
}

func rec[P any](P) {
	f(g)
	use()
}

var _ = rec[int]
