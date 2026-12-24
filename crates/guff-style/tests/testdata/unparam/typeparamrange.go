// Package typeparamrange holds parameters used only inside a `range` over a
// value of type-parameter type. guff-ssa built no body for such a loop, so
// they looked unused.
package typeparamrange

func use(...any) {}

func anyOf[S ~[]E, E any](s S, match func(E) bool) bool {
	for _, v := range s {
		if match(v) {
			return true
		}
	}
	return false
}

func sum[M ~map[string]int](m M, scale int) int {
	n := 0
	for _, v := range m {
		n += v * scale
	}
	return n
}

func fill[S ~[]int](n int) S {
	return make(S, n)
}

// The early return keeps the function from being a stub that only returns a
// constant once the loop is gone: stubs are exempt.
func sameElems[S ~[]E, E any](a, b S, eq func(E, E) bool) bool {
	if len(a) != len(b) {
		return false
	}
	for _, v := range a {
		found := false
		for _, o := range b {
			if eq(v, o) {
				found = true
				break
			}
		}
		if !found {
			return false
		}
	}
	return true
}

// Not used in the loop either.
func count[S ~[]E, E any](s S, match func(E) bool) int {
	n := 0
	for range s {
		n++
	}
	return n
}

func calls(xs []int, m map[string]int) {
	use(anyOf(xs, func(v int) bool { return v > 1 }))
	use(sameElems(xs, xs, func(v, o int) bool { return v == o }))
	use(sum(m, len(xs)))
	use(fill[[]int](len(xs)))
	use(count(xs, func(v int) bool { return v > 1 }))
}

var _ = calls
