// Package recursive holds G602 shapes where one walk reaches the same slice and
// capacity more than once. The walk may enter such a pair only once, and every
// finding below it must still be reported.
package recursive

type node struct{ kids []*node }

// Direct recursion from several places: each level re-slices to the same
// (slice, capacity) pair through every call.
func (n *node) unfold(path []int) int {
	if n == nil {
		return path[3]
	}
	switch path[0] {
	case 0:
		return n.kids[0].unfold(path[1:])
	case 1:
		return n.kids[1].unfold(path[1:])
	default:
		return n.kids[2].unfold(path[1:])
	}
}

func useUnfold(n *node) int {
	return n.unfold([]int{1, 2, 3, 4})
}

// Mutual recursion, with an index past the end in each half.
func even(p []int, n int) int {
	if n == 0 {
		return p[4]
	}
	return odd(p[1:], n-1) + odd(p[2:], n-2)
}

func odd(p []int, n int) int {
	if n == 1 {
		return p[5]
	}
	return even(p[1:], n-1)
}

func useEven(n int) int {
	return even([]int{1, 2, 3, 4, 5}, n)
}

// The same slice re-sliced twice to one capacity, and both kinds of finding.
func twice() (int, []int) {
	s := []int{1, 2, 3, 4}
	a := s[1:]
	b := s[1:]
	c := a[1:]
	return a[3] + b[2] + c[2], b[:6]
}

// A callee reached twice with one capacity and once with a smaller one.
func third(p []int) int { return p[2] }

func useThird() int {
	s := []int{1, 2, 3}
	return third(s[:]) + third(s[:]) + third(s[1:])
}

// The guard is found on the second visit as well as on the first.
func guarded(p []int) int {
	if len(p) > 3 {
		return p[3] + guarded(p[1:]) + guarded(p[1:])
	}
	return p[2]
}

func useGuarded() int {
	return guarded([]int{1, 2, 3, 4})
}

// Two entry points, one callee: the second walk starts afresh.
func fourth(p []int) int { return p[3] }

func useFourthA() int {
	s := []int{1, 2}
	return fourth(s[:])
}

func useFourthB() int {
	s := make([]int, 2)
	return fourth(s)
}
