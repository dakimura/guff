package a

import "sort"

// Shapes the upstream testdata leaves out: multi-line and commented
// arguments (format.Node reprints them without comments), generic
// instantiations, named results, aliases and named types in the fix
// branches, and a parenthesized callee.

func gen[T any]() []T { return nil }

func named() (p *[]string, f func(i, j int) bool) { return nil, nil }

type arrAlias = [3]int
type ptrAlias = *[]int
type namedPtr *[]int
type namedFunc func() []int

func Extra[T ~[]int]() {
	var grid struct{ rows [2][3]int }
	sort.Slice(grid.
		rows[1], lessFn)
	sort.Slice(func() []int {
		return nil
	}, lessFn)
	sort.Slice(func() []int { /* c */ return nil }, lessFn)
	sort.Slice(gen[int], lessFn)
	sort.Slice(named())
	var aa arrAlias
	sort.Slice(aa, lessFn)
	var pa ptrAlias
	sort.Slice(pa, lessFn)
	var np namedPtr
	sort.Slice(np, lessFn)
	var nf namedFunc
	sort.Slice(nf, lessFn)
	var tp *T
	sort.Slice(tp, lessFn)
	var a [2]int
	(sort.Slice)(a, lessFn)
	sort.Slice(a /* after */, lessFn)
}
