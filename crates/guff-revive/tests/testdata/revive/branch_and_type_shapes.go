// Package shapes2 holds if-else chains whose first `if` has an init statement,
// and parameter types written differently from how gofmt prints them.
package shapes2

func a() {}
func b() {}
func f() int { return 0 }

// InitFirst reports at the first branch without an init: the `else if`.
func InitFirst(y bool) {
	if v := f(); v > 0 {
		a()
	} else if y {
		b()
	} else {
		b()
	}
}

// InitBoth reports at the trailing else block.
func InitBoth(y bool) {
	if v := f(); v > 0 {
		a()
	} else if w := f(); w > 1 {
		b()
	} else if y {
		a()
	} else {
		a()
	}
}

// Spelled repeats types that only gofmt makes equal.
func Spelled(p func(
	x int,
), q func(x int), m map[string] int, n map[string]int) {
	_, _, _, _ = p, q, m, n
}

// Results repeats a named result type across lines.
func Results() (r func(
	x int,
), s func(x int)) {
	return nil, nil
}
